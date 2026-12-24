//! Compares our tables of the STM32F103C8 (addresses, fields, interrupt
//! numbers, peripheral pins) with the chip description in stm32-metapac.
//! See README.md.
use circuitcraft_mcu_vsm::stm32f1::io::{self, Register};
use std::collections::BTreeSet;
use stm32_metapac::metadata::ir::{Array, BitOffset, BlockItemInner, IR};
use stm32_metapac::metadata::{METADATA, Peripheral};

/// (bit, width) of every field.
type Fields = BTreeSet<(u32, u32)>;

fn offsets(array: &Option<Array>) -> Vec<u32> {
    match array {
        None => vec![0],
        Some(Array::Regular(a)) => (0..a.len).map(|k| k * a.stride).collect(),
        Some(Array::Cursed(a)) => a.offsets.to_vec(),
    }
}

fn fields(ir: &IR, set: &str) -> Fields {
    let mut out = Fields::new();
    let mut next = Some(set);
    while let Some(set) = next {
        let set = ir
            .fieldsets
            .iter()
            .find(|f| {
                f.name
                    .replace('_', "")
                    .eq_ignore_ascii_case(&set.replace('_', ""))
            })
            .unwrap();
        for f in set.fields {
            for off in offsets(&f.array) {
                match &f.bit_offset {
                    BitOffset::Regular(r) => {
                        out.insert((r.offset + off, f.bit_size));
                    }
                    BitOffset::Cursed(c) => {
                        for r in c.ranges {
                            out.insert((r.start() + off, r.end() - r.start() + 1));
                        }
                    }
                }
            }
        }
        next = set.extends;
    }
    out
}

/// Offset, name and fields of every register of a block.
fn registers(ir: &IR, block: &str) -> Vec<(u32, String, Fields)> {
    let mut out: Vec<(u32, String, Fields)> = Vec::new();
    let mut next = Some(block);
    while let Some(name) = next {
        let block = ir
            .blocks
            .iter()
            .find(|b| {
                b.name
                    .replace('_', "")
                    .eq_ignore_ascii_case(&name.replace('_', ""))
            })
            .unwrap_or_else(|| panic!("no block {name}"));
        for item in block.items {
            let BlockItemInner::Register(r) = &item.inner else {
                println!("  {}: a block inside, not compared", item.name);
                continue;
            };
            let set = r.fieldset.map(|f| fields(ir, f)).unwrap_or_default();
            for off in offsets(&item.array) {
                let at = item.byte_offset + off;
                match out.iter_mut().find(|r| r.0 == at) {
                    // One register under two names, as CCMR1 is.
                    Some(r) => r.2.extend(&set),
                    None => out.push((at, item.name.to_owned(), set.clone())),
                }
            }
        }
        next = block.extends;
    }
    out
}

/// Bits of the timers, clocks and remappings that larger or later chips
/// have; the manual of this one has them reserved.
fn of_other_chips(peripheral: &str) -> bool {
    ["TIM", "RCC", "AFIO"]
        .iter()
        .any(|p| peripheral.starts_with(p))
}

/// Compares the registers of one peripheral; the number of fields and of
/// differences.
fn compare(p: &Peripheral, base: u32, ours: &[Register]) -> (usize, usize) {
    assert_eq!(p.address, u64::from(base), "{}", p.name);
    let r = p.registers.as_ref().unwrap();
    let theirs = registers(r.ir, r.block);
    let small_timer = p.name.starts_with("TIM") && p.name != "TIM1";
    let (mut n, mut different) = (0, 0);
    let mut tell = |line: String| {
        println!("{line}");
        different += 1;
    };
    for (name, off, _, list) in ours {
        let Some((_, _, set)) = theirs.iter().find(|t| t.0 == *off) else {
            // Ours has one table for the four timers.
            if !small_timer {
                tell(format!("{}_{name}: only ours", p.name));
            }
            continue;
        };
        let mut known = Fields::new();
        for f in list.split(' ').filter(|f| !f.is_empty()) {
            let mut f = f.split(':').skip(1).map(|v| v.parse::<u32>().unwrap());
            let (bit, width) = (f.next().unwrap(), f.next().unwrap_or(1));
            known.insert((bit, width));
            // One value of a wide field, such as RCC_CFGR_SW_PLL, or the
            // only field of a register.
            let inside = set
                .iter()
                .any(|(b, w)| *b <= bit && bit + width <= b + w && *w > 1);
            n += 1;
            if !(inside || set.contains(&(bit, width)) || set.is_empty() || small_timer) {
                tell(format!(
                    "{}_{name}: bit {bit}, width {width} is only ours",
                    p.name
                ));
            }
        }
        for (bit, width) in set.difference(&known) {
            if !of_other_chips(p.name) {
                tell(format!(
                    "{}_{name}: bit {bit}, width {width} is only there",
                    p.name
                ));
            }
        }
    }
    for t in &theirs {
        if !ours.iter().any(|o| o.1 == t.0) && !of_other_chips(p.name) {
            tell(format!("{}: {} at {:#x} is only there", p.name, t.1, t.0));
        }
    }
    (n, different)
}

fn main() {
    let peripheral = |name: &str| METADATA.peripherals.iter().find(|p| p.name == name);
    let mut found = Vec::new();
    for (family, set, blocks) in io::FAMILIES {
        for (k, base) in blocks {
            let name = format!("{family}{k}");
            found.push(compare(peripheral(&name).unwrap(), *base, set));
        }
    }
    found.push(compare(
        peripheral("RCC").unwrap(),
        io::RCC,
        &io::RCC_REGISTERS,
    ));
    found.push(compare(
        peripheral("AFIO").unwrap(),
        io::AFIO,
        &io::AFIO_REGISTERS,
    ));
    println!(
        "{} fields compared, {} differences",
        found.iter().map(|f| f.0).sum::<usize>(),
        found.iter().map(|f| f.1).sum::<usize>()
    );

    let mut irqs = 0;
    for i in METADATA.interrupts {
        match io::IRQS.get(i.number as usize) {
            Some(ours) if ours.eq_ignore_ascii_case(i.name) => irqs += 1,
            ours => println!("interrupt {}: {} there, {ours:?} here", i.number, i.name),
        }
    }
    println!("{irqs} interrupts compared");

    // Every pin a peripheral can be on, over all remappings.
    let ours_of = |name: &str| -> BTreeSet<(String, String)> {
        let mut out = BTreeSet::new();
        let k: usize = name[name.len() - 1..].parse::<usize>().unwrap() - 1;
        for mapr in 0..1 << 13 {
            if name.starts_with("TIM") {
                let lines = [
                    "CH1", "CH2", "CH3", "CH4", "CH1N", "CH2N", "CH3N", "ETR", "BKIN",
                ];
                for (line, signal) in lines.iter().enumerate() {
                    if let Some(pin) = io::timer_pin(k, line, mapr) {
                        out.insert((io::pin_name(pin), (*signal).to_owned()));
                    }
                }
            } else if let Some((tx, rx)) = io::usart_pins(k, mapr) {
                out.insert((io::pin_name(tx), "TX".to_owned()));
                out.insert((io::pin_name(rx), "RX".to_owned()));
            }
        }
        out
    };
    for name in ["TIM1", "TIM2", "TIM3", "TIM4", "USART1", "USART2", "USART3"] {
        let ours = ours_of(name);
        let unmodelled = ["CK", "CTS", "RTS"];
        let theirs: BTreeSet<_> = peripheral(name)
            .unwrap()
            .pins
            .iter()
            .filter(|p| !unmodelled.contains(&p.signal))
            .map(|p| (p.pin.to_owned(), p.signal.to_owned()))
            .collect();
        println!(
            "{name}: {} pins agree; only ours {:?}; only there {:?}",
            ours.intersection(&theirs).count(),
            ours.difference(&theirs).collect::<Vec<_>>(),
            theirs.difference(&ours).collect::<Vec<_>>()
        );
    }
}
