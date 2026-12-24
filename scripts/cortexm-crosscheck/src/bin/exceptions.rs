//! Runs random programs that raise exceptions in our Cortex-M3 and in
//! microsim-arm, and compares what they leave behind. See README.md.
use circuitcraft_mcu_vsm::{
    ClockedDevice,
    cortex_m::asm::*,
    pins::DigitalPins,
    stm32f1::{Stm32f103, io},
};
use microsim_arm::{bare::Machine, v7m};
use std::fmt::Write;
struct Rng(u64);
impl Rng {
    fn n(&mut self, m: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % m
    }
}
fn actions(r: &mut Rng, s: &mut String, thread: bool, count: u64) {
    for _ in 0..count {
        let n = r.n(8);
        let w = |s: &mut String, a: &str, v: String, op: &str| {
            writeln!(
                s,
                " ldr r0, ={a}\n ldr r1, ={v}\n {op} r1, [r0]\n dsb\n isb"
            )
            .unwrap();
        };
        match r.n(18) {
            0..=3 => w(s, "NVIC_ISPR0", format!("{:#x}", 1 << n), "str"),
            4 => w(s, "NVIC_ICPR0", format!("{:#x}", 1 << n), "str"),
            5 => w(s, "NVIC_ISER0", format!("{:#x}", r.n(256)), "str"),
            6 => w(s, "NVIC_ICER0", format!("{:#x}", 1 << n), "str"),
            7 | 8 => w(s, &format!("NVIC_IPR0+{n}"), format!("{}", r.n(16) << 4 | r.n(16)), "strb"),
            9 => { let a = [0xE000_ED1Fu32, 0xE000_ED22, 0xE000_ED23][r.n(3) as usize]; w(s, &format!("{a}"), format!("{}", r.n(16) << 4), "strb") }
            10 => w(s, "0xE000ED04", format!("{:#x}", 1u32 << (25 + r.n(4))), "str"),
            11 => writeln!(s, " cpsi{} i\n isb", if r.n(3) == 0 { "d" } else { "e" }).unwrap(),
            12 => writeln!(s, " movs r1, #{}\n msr {}, r1\n isb", r.n(16) << 4, if r.n(2) == 0 { "basepri" } else { "basepri_max" }).unwrap(),
            13 if r.n(3) == 0 => writeln!(s, " cpsi{} f\n isb", if r.n(2) == 0 { "d" } else { "e" }).unwrap(),
            14 => writeln!(s, " svc #{n}").unwrap(),
            15 if r.n(2) == 0 => w(s, "0xE000ED0C", format!("{:#x}", 0x05FA_0000 | r.n(8) << 8), "str"),
            16 => w(s, "0xE000EF00", format!("{n}"), "str"),
            _ => writeln!(s, " ldr r0, =0xE000ED04\n ldr r1, [r0]\n eor r8, r8, r1, ror #3\n ldr r0, =NVIC_IABR0\n ldr r1, [r0]\n eor r8, r8, r1, ror #7\n ldr r0, =NVIC_ISPR0\n ldr r1, [r0]\n add r8, r8, r1, ror #9\n mrs r1, primask\n eor r8, r8, r1, ror #12\n mrs r1, basepri\n eor r8, r8, r1, ror #17\n mrs r1, xpsr\n add r8, r8, r1, ror #5\n ldr r0, =0xE000ED24\n ldr r1, [r0]\n eor r8, r8, r1, ror #21").unwrap(),
        }
        if thread && r.n(6) == 0 {
            writeln!(s, " adds r9, r9, #1\n cmp r9, r8").unwrap();
        }
    }
}
fn main() {
    let rounds: u64 = std::env::args().nth(1).unwrap().parse().unwrap();
    let mut r = Rng(0x9E37_79B9_7F4A_7C15
        ^ std::env::args()
            .nth(2)
            .map_or(0, |s| s.parse::<u64>().unwrap() << 20));
    let t = Target {
        flash: 0x0800_0000,
        flash_bytes: 32768,
        ram: 0x2000_0000,
        ram_bytes: 12288,
        symbol: io::symbol,
    };
    let (mut same, mut faults, mut bad, mut entries, mut steps) = (0, 0, 0, 0u64, 0u64);
    for k in 0..rounds {
        let mut s = String::from(
            ".syntax unified\n.word 0x20002800, start+1, stop+1, stop+1, stop+1, stop+1, stop+1, 0, 0, 0, 0, h0+1, stop+1, 0, h1+1, h2+1\n.word ",
        );
        s += &(0..8)
            .map(|i| format!("h{}+1", i % 5 + 3))
            .collect::<Vec<_>>()
            .join(", ");
        s += "\nlog:\n mrs r2, ipsr\n mov r3, sp\n ldr r0, =0x20000000\n ldr r1, [r0]\n adds r1, #1\n str r1, [r0]\n cmp r1, #150\n beq stop\n add r0, r0, r1, lsl #4\n strd r2, r3, [r0]\n str r8, [r0, #8]\n str r12, [r0, #12]\n bx lr\nstop:\n cpsid i\n cpsid f\n1: b 1b\n.ltorg\nstart:\n mov lr, #1\n";
        if r.n(2) == 0 {
            writeln!(
                s,
                " ldr r0, ={:#x}\n msr psp, r0\n movs r0, #{}\n msr control, r0\n isb",
                0x2000_2000 + 4 * r.n(8),
                2
            )
            .unwrap();
        }
        if r.n(8) == 0 {
            w0(&mut s, 0xE000_ED14, 0);
        }
        if r.n(4) != 0 {
            w0(&mut s, 0xE000_E100, 0xFF);
        }
        let c = 4 + r.n(20);
        actions(&mut r, &mut s, true, c);
        s += " b stop\n.ltorg\n";
        for h in 0..8 {
            let odd = r.n(3) == 0;
            writeln!(
                s,
                "h{h}:\n mov r12, lr\n push {{r4, lr}}\n bl log\n{}",
                if odd { " push {r5}" } else { "" }
            )
            .unwrap();
            let c = r.n(5);
            actions(&mut r, &mut s, false, c);
            writeln!(
                s,
                "{} pop {{r4, pc}}\n.ltorg",
                if odd { " pop {r5}\n" } else { "" }
            )
            .unwrap();
        }
        fn w0(s: &mut String, a: u32, v: u32) {
            writeln!(s, " ldr r0, ={a}\n ldr r1, ={v}\n str r1, [r0]\n dsb\n isb").unwrap();
        }
        let p = match assemble(&s, &t) {
            Ok(p) => p,
            Err(e) => {
                println!("{} {}", e[0], s.lines().nth(e[0].line - 1).unwrap());
                return;
            }
        };
        let mut chip = Stm32f103::new(&p.image).unwrap();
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
            data: p.image.clone(),
        }])
        .unwrap();
        arm.reset().unwrap();
        let stop = p.labels["stop"] + 4;
        let mut ea = None;
        let mut eb = None;
        for _ in 0..200_000 {
            steps += 1;
            if chip.core().pc() == stop {
                break;
            }
            if let Err(e) = chip.step(&mut pins) {
                ea = Some(e.to_string());
                break;
            }
        }
        for _ in 0..200_000 {
            if arm.cpu.pc == stop {
                break;
            }
            if let Err(e) = arm.step() {
                eb = Some(format!("{e:?}"));
                break;
            }
        }
        let m = chip.memory(0x2000_0000, 12288).unwrap();
        let n = u32::from_le_bytes(m[..4].try_into().unwrap());
        entries += u64::from(n);
        let regs = (0..15).all(|k| chip.core().register(k) == arm.cpu.reg(k as usize));
        if arm.mem.ram() == m && regs && ea.is_some() == eb.is_some() {
            same += 1;
            if ea.is_some() {
                faults += 1;
            }
        } else {
            bad += 1;
            if bad <= 3 {
                println!("round {k}: entries {n}; mine {ea:?}; theirs {eb:?}");
                std::fs::write(format!("target/differs{bad}.s"), &s).unwrap();
                let t = arm.mem.ram();
                let at = |m: &[u8], i: usize| u32::from_le_bytes(m[i..i + 4].try_into().unwrap());
                for k in 0..15usize {
                    if chip.core().register(k as u8) != arm.cpu.reg(k) {
                        println!(
                            " r{k} mine {:x} theirs {:x}",
                            chip.core().register(k as u8),
                            arm.cpu.reg(k)
                        );
                    }
                }
                let d: Vec<_> = (0..12288)
                    .step_by(4)
                    .filter(|i| at(m, *i) != at(t, *i))
                    .take(4)
                    .map(|i| format!("{i:x}: {:x} {:x}", at(m, i), at(t, i)))
                    .collect();
                println!(" ram {d:?}");
                for j in 1..=(n as usize + 1).min(150) {
                    let (a, b): (Vec<_>, Vec<_>) = (
                        (0..4).map(|q| at(m, 16 * j + 4 * q)).collect(),
                        (0..4).map(|q| at(t, 16 * j + 4 * q)).collect(),
                    );
                    if a != b {
                        println!(" entry {j}: mine {a:x?} theirs {b:x?}");
                        break;
                    }
                }
            }
        }
    }
    println!(
        "{rounds} programs, {same} the same ({faults} ended in the same kind of fault), {bad} differ; {entries} exceptions, {steps} steps"
    );
}
