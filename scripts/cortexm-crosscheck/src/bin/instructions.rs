//! Runs random instructions in our Cortex-M3 and in microsim-arm, and
//! compares registers, flags and SRAM after each. See README.md.
use circuitcraft_mcu_vsm::cortex_m::instr::*;
use circuitcraft_mcu_vsm::{ClockedDevice, pins::DigitalPins, stm32f1::Stm32f103};
use microsim_arm::{bare::Machine, v7m};
use std::collections::BTreeMap;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn val(&mut self) -> u32 {
        let r = self.next();
        match r & 15 {
            0 => 0,
            1 => 1,
            2 => u32::MAX,
            3 => 1 << 31,
            4 => i32::MAX as u32,
            5 => 1 << (r >> 8 & 31),
            6 => !(1 << (r >> 8 & 31)),
            7 | 8 => (r >> 8 & 255) as u32,
            9 => (r >> 8 & 63) as u32,
            10 => 0u32.wrapping_sub((r >> 8 & 255) as u32),
            _ => (r >> 16) as u32,
        }
    }
}

/// Whether the instruction can stand in the test program; the registers it
/// makes an address of, if any.
fn dest_ok(i: &Instr) -> Option<Option<(u8, Option<u8>)>> {
    let bad = |r: u8| r == SP || r == PC;
    use Instr as I;
    Some(match *i {
        I::Dp { rd, rn, op2, .. } => {
            if bad(rd) || rn == PC || matches!(op2, Op2::Reg(PC, ..)) {
                return None;
            }
            None
        }
        I::Mov { rd, op2, .. } | I::Mvn { rd, op2, .. } => {
            if bad(rd) || matches!(op2, Op2::Reg(PC, ..)) {
                return None;
            }
            None
        }
        I::Cmp { op2, .. } => {
            if matches!(op2, Op2::Reg(PC, ..)) {
                return None;
            }
            None
        }
        I::ShiftReg { rd, .. }
        | I::AddWide { rd, .. }
        | I::MovW { rd, .. }
        | I::MovT {
            rd: rd @ 0..=13, ..
        }
        | I::Bfi { rd, .. }
        | I::Bfx { rd, .. }
        | I::Sat { rd, .. }
        | I::Un { rd, .. }
        | I::Ext { rd, .. }
        | I::Mul { rd, .. }
        | I::Mla { rd, .. }
        | I::Div { rd, .. } => {
            if bad(rd) {
                return None;
            }
            None
        }
        I::Long { lo, hi, .. } => {
            if bad(lo) || bad(hi) {
                return None;
            }
            None
        }
        I::Mem { rt, rn, addr, .. } => {
            if bad(rt) || rn == PC {
                return None;
            }
            match addr {
                Addr::Reg { rm, .. } => {
                    if rm == rn {
                        return None;
                    }
                    Some((rn, Some(rm)))
                }
                _ => Some((rn, None)),
            }
        }
        I::Dual { rt, rt2, rn, .. } => {
            if bad(rt) || bad(rt2) || rn == PC {
                return None;
            }
            Some((rn, None))
        }
        I::Block { rn, list, .. } => {
            if list >> 15 & 1 != 0 || list >> 13 & 1 != 0 {
                return None;
            }
            Some((rn, None))
        }
        I::Preload { .. } | I::Clrex => None,
        I::Hint(Hint::Nop) => None,
        I::B { .. } | I::Cbz { .. } => None,
        I::LoadEx { rn, .. } | I::StoreEx { rn, .. } => Some((rn, None)),
        I::Mrs { sysm: 0, .. } => None,
        _ => return None,
    })
}

fn main() {
    // Panics of the other emulator are counted.
    std::panic::set_hook(Box::new(|_| {}));

    let rounds: u64 = std::env::args().nth(1).unwrap().parse().unwrap();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15
        ^ std::env::args()
            .nth(2)
            .map_or(0, |s| s.parse::<u64>().unwrap() << 20));
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut bad = 0;
    let mut shown: BTreeMap<String, usize> = BTreeMap::new();
    let mut total = 0u64;
    for _ in 0..rounds {
        let mut c: Vec<u16> = vec![0x2800, 0x2000, 9, 0x0800];
        let put = |c: &mut Vec<u16>, i: Instr| {
            c.extend(
                encode(&i, Width::Narrow, false)
                    .or_else(|| encode(&i, Width::Wide, false))
                    .unwrap(),
            )
        };
        let set = |c: &mut Vec<u16>, r0: u8, v: u32| {
            let r = if r0 == LR { 0 } else { r0 };
            put(
                c,
                Instr::MovW {
                    rd: r,
                    imm: v as u16,
                },
            );
            put(
                c,
                Instr::MovT {
                    rd: r,
                    imm: (v >> 16) as u16,
                },
            );
            if r0 == LR {
                put(
                    c,
                    Instr::Mov {
                        s: false,
                        rd: LR,
                        op2: Op2::Reg(0, Shift::Lsl, 0),
                    },
                );
            }
        };
        for r in 0..13 {
            set(&mut c, r, rng.val());
        }
        set(&mut c, LR, 77);
        while c.len() < 3000 {
            let mut n = 0;
            let mut picked: Vec<Op> = Vec::new();
            let want = if rng.next() % 4 == 0 {
                1 + rng.next() % 4
            } else {
                1
            };
            let it = want > 1 || rng.next() % 8 == 0;
            let mut based = false;
            while (picked.len() as u64) < want {
                n += 1;
                assert!(n < 100000);
                let r = rng.next();
                let (a, b) = if r & 1 == 0 {
                    ((r >> 8) as u16 % 0xE800, 0)
                } else {
                    ((r >> 8) as u16 | 0xE800, {
                        let b = (r >> 24) as u16;
                        match r >> 1 & 7 {
                            0 => b | 0xF000,
                            1 => b & 0x7FFF,
                            2 => b | 0xF0F0,
                            3 => b & 0xFF0F | 0xF080,
                            4 => b & 0xF0FF | 0x0F00,
                            5 => b & 0xFF0F,
                            _ => b & 0x7FFF,
                        }
                    })
                };
                let Some(op) = decode(a, b) else { continue };
                let Some(k) = dest_ok(&op.instr) else {
                    continue;
                };
                if matches!(op.instr, Instr::B { .. } | Instr::Cbz { .. }) && (it || want > 1) {
                    continue;
                }
                if it && (!allowed_in_it(&op.instr, false) || r & 1 == 0 && a < 0x40) {
                    continue;
                }
                // An LDREX before most STREX.
                if matches!(op.instr, Instr::StoreEx { .. }) && picked.is_empty() && !it {
                    picked.push(decode(0xE850 | a & 15, b & 0xF000 | 0x0F00).unwrap());
                }
                if k.is_some() {
                    if based || want > 1 {
                        continue;
                    }
                    based = true;
                }
                picked.push(op);
            }
            for _ in 0..2 {
                set(&mut c, (rng.next() % 13) as u8, rng.val());
            }
            let sp = 0x2000_1000 + (rng.next() as u32 & 0x3FC);
            let t = (rng.next() % 13) as u8;
            set(&mut c, t, sp);
            put(
                &mut c,
                Instr::Mov {
                    s: false,
                    rd: SP,
                    op2: Op2::Reg(t, Shift::Lsl, 0),
                },
            );
            let f = (rng.next() % 13) as u8;
            set(&mut c, f, rng.val());
            put(&mut c, Instr::Msr { sysm: 0, rn: f });
            if let Some((rn, rm)) = dest_ok(&picked[0].instr).unwrap() {
                let align = matches!(
                    picked[0].instr,
                    Instr::Dual { .. }
                        | Instr::Block { .. }
                        | Instr::LoadEx { .. }
                        | Instr::StoreEx { .. }
                );
                let v = 0x2000_1000
                    + (rng.next() as u32
                        & if align || rng.next() & 1 == 0 {
                            0x3FC
                        } else {
                            0x3FF
                        });
                if rn != SP {
                    set(&mut c, rn, v);
                }
                if let Some(rm) = rm {
                    if rm == SP || rm == PC {
                        continue;
                    }
                    set(&mut c, rm, rng.next() as u32 & 0x3F);
                }
            }
            if it {
                let cond = (rng.next() % 14) as u8;
                let mask = ((rng.next() as u8 & 15) << (4 - want) | 8 >> (want - 1)) & 15;
                put(&mut c, Instr::It { cond, mask });
            }
            for op in &picked {
                let i = match op.instr {
                    Instr::B { cond, .. } => Instr::B { cond, offset: 2 },
                    Instr::Cbz { nonzero, rn, .. } => Instr::Cbz {
                        nonzero,
                        rn,
                        offset: 2,
                    },
                    i => i,
                };
                c.extend(
                    encode(&i, op.width, false)
                        .or_else(|| encode(&i, Width::Wide, false))
                        .unwrap_or_else(|| panic!("{op:?}")),
                );
                if matches!(i, Instr::B { .. } | Instr::Cbz { .. }) {
                    c.extend([0x3001, 0x3102]);
                }
            }
        }
        put(&mut c, Instr::Bkpt(0));
        let img: Vec<u8> = c.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut chip = Stm32f103::new(&img).unwrap();
        let mut pins = DigitalPins::new(3.3, 100);
        let mut arm = Machine::with_v7m_config(v7m::Config {
            stop_on_hard_fault: true,
            dsp: false,
            fpu: false,
            mpu: false,
            irq_count: 43,
            priority_bits: 4,
            ..v7m::Config::cortex_m4f()
        });
        arm.load(&[microsim_loader::Segment {
            addr: 0x0800_0000,
            data: img.clone(),
        }])
        .unwrap();
        arm.reset().unwrap();
        loop {
            let pc = chip.core().pc();
            let Some(op) = chip.op(pc) else {
                println!("no op at {pc:x}");
                break;
            };
            if matches!(op.instr, Instr::Bkpt(_)) {
                break;
            }
            let kind = format!("{:?}", op.instr)
                .split([' ', '{', '('])
                .next()
                .unwrap()
                .to_string();
            let cond = chip.core().it_condition();
            let before = chip.core().flags();
            let rb: Vec<u32> = (0..15).map(|k| chip.core().register(k)).collect();
            let a = chip.step(&mut pins);
            let b = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| arm.step()));
            let Ok(b) = b else {
                *seen
                    .entry(format!(
                        "their panic {}",
                        text(&op, pc, None).split(' ').next().unwrap()
                    ))
                    .or_default() += 1;
                break;
            };
            total += 1;
            match (a, b) {
                (Ok(_), Ok(_)) => {}
                (Err(_), Err(_)) => {
                    *seen.entry("fault in both".into()).or_default() += 1;
                    break;
                }
                (a, b) => {
                    println!("{pc:x} {}: {a:?} {b:?} {rb:x?}", text(&op, pc, cond));
                    bad += 1;
                    break;
                }
            }
            *seen.entry(kind.clone()).or_default() += 1;
            let p2 = chip.core().pc();
            if arm.cpu.pc != p2
                && matches!(
                    chip.op(p2),
                    Some(Op {
                        instr: Instr::It { .. },
                        ..
                    })
                )
            {
                chip.step(&mut pins).unwrap();
            }
            let mut why = String::new();
            for k in 0..15u8 {
                if k == 14 && rb[14] == u32::MAX {
                    continue;
                }
                if arm.cpu.reg(k as usize) != chip.core().register(k) {
                    why += &format!(
                        " r{k} mine {:x} theirs {:x}",
                        chip.core().register(k),
                        arm.cpu.reg(k as usize)
                    );
                }
            }
            if arm.cpu.pc != chip.core().pc() {
                why += &format!(" pc mine {:x} theirs {:x}", chip.core().pc(), arm.cpu.pc);
            }
            let fl = arm.cpu.xpsr() & 0xF800_0000;
            let mf = chip.core().flags();
            if fl != mf {
                why += &format!(" flags mine {mf:x} theirs {fl:x}");
            }
            if matches!(
                op.instr,
                Instr::Mem { load: false, .. }
                    | Instr::Dual { load: false, .. }
                    | Instr::Block { load: false, .. }
                    | Instr::StoreEx { .. }
            ) {
                let m = chip.memory(0x2000_0000, 12288).unwrap();
                if arm.mem.ram() != m {
                    why += " memory";
                }
            }
            if !why.is_empty() {
                bad += 1;
                let n = shown.entry(kind).or_default();
                *n += 1;
                if *n < 4 {
                    println!(
                        "{pc:x} {} before {before:x} {rb:x?}: {why} next {:?}",
                        text(&op, pc, cond),
                        chip.op(pc + 2)
                    );
                }
                break;
            }
        }
    }
    println!("{total} instructions; {seen:?}\n{bad} differ");
}
