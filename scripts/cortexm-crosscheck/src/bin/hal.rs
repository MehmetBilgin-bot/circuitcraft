//! Runs the firmware of `hal/` in our STM32F103C8, with signals on its
//! pins, and compares what it measures with what was put there. See
//! README.md.
use circuitcraft_mcu_vsm::bridge::Thresholds;
use circuitcraft_mcu_vsm::stm32f1::{Stm32f103, io};
use circuitcraft_mcu_vsm::{ClockedDevice, Logic, PinDrive, Processor, hex, pins::DigitalPins};
use std::process::exit;

fn seconds(chip: &Stm32f103) -> f64 {
    chip.time().0 as f64 / 1e12
}

fn main() {
    let path = std::env::args().nth(1).expect("the HEX file");
    let text = std::fs::read_to_string(path).unwrap();
    let mut chip =
        Stm32f103::new(&hex::parse_intel_hex_at(&text, io::FLASH_BASE).unwrap()).unwrap();
    let mut pins = DigitalPins::new(3.3, 1 << 20).with_thresholds(Thresholds::stm32(3.3));
    let pin = |name: &str| io::pin_by_name(name).unwrap();
    pins.set_voltage(pin("PB0"), 1.234);
    // 2.5 kHz with 30 % on PA6; from 10 ms on an encoder that turns a
    // quarter every 100 us, forward for 60 steps and back for 25.
    let (mut lines, mut next, mut quarters) = (0, 0.0, 0i32);
    while seconds(&chip) < 0.05 {
        let t = seconds(&chip);
        if t >= next {
            let k = (t * 1e5).round() as i64;
            let level = |on: bool| if on { Logic::High } else { Logic::Low };
            pins.set_input(pin("PA6"), level(k % 40 < 12));
            if k % 10 == 0 && (100..185).contains(&(k / 10)) {
                quarters += if k / 10 < 160 { 1 } else { -1 };
                let phase = quarters.rem_euclid(4);
                pins.set_input(pin("PB6"), level(phase == 1 || phase == 2));
                pins.set_input(pin("PB7"), level(phase >= 2));
            }
            next += 1e-5;
        }
        chip.step(&mut pins).unwrap_or_else(|e| panic!("{e}"));
        pins.commit(chip.cycles(), chip.time());
        // A byte at 20 ms and one at 40 ms.
        if t >= 0.02 * f64::from(lines + 1) && lines < 2 {
            chip.serial_receive(&[b'a' + lines as u8]).unwrap();
            lines += 1;
        }
    }
    let text = String::from_utf8_lossy(chip.serial_sent(0)).into_owned();
    print!("{text}");
    for note in chip.notes() {
        println!("note: {note}");
    }

    let mut bad = 0;
    let mut check = |what: &str, got: f64, want: f64, by: f64| {
        let ok = (got - want).abs() <= by;
        println!(
            "{} {what}: {got} (wanted {want} within {by})",
            if ok { "ok " } else { "BAD" }
        );
        bad += usize::from(!ok);
    };
    let value_in = |line: usize, name: &str| -> f64 {
        text.lines()
            .nth(line)
            .and_then(|l| {
                l.split(' ')
                    .find_map(|w| w.strip_prefix(name)?.strip_prefix('=')?.parse().ok())
            })
            .unwrap_or(f64::NAN)
    };
    let value = |name: &str| value_in(2, name);
    check("lines", text.lines().count() as f64, 3.0, 0.0);
    check(
        "interrupts of TIM1 in 20 ms",
        value("ticks") - value_in(1, "ticks"),
        200.0,
        1.0,
    );
    check(
        "volts on PB0",
        value("adc"),
        (1.234f64 / 3.3 * 4096.0).floor(),
        1.0,
    );
    check("temperature", value("temp"), 25.0, 1.0);
    check("reference", value("vref"), 1.2 / 3.3 * 4096.0, 2.0);
    check("frequency on PA6", value("hz"), 2500.0, 10.0);
    check("duty on PA6 in thousandths", value("duty"), 300.0, 3.0);
    check("encoder", value("qei"), 35.0, 0.0);
    for (name, duty) in [("PA0", 0.25), ("PA1", 0.9)] {
        let edges: Vec<(f64, bool)> = pins
            .changes()
            .iter()
            .filter(|c| c.pin == pin(name))
            .map(|c| (c.cycle as f64, c.drive == PinDrive::High))
            .collect();
        let Some([a, b, c]) = edges.last_chunk() else {
            check(name, 0.0, duty, 0.0);
            continue;
        };
        let high = if a.1 { b.0 - a.0 } else { c.0 - b.0 };
        // An edge is stamped at the end of the instruction it falls in.
        check(
            &format!("cycles of a period on {name}"),
            c.0 - a.0,
            3600.0,
            2.0,
        );
        check(&format!("duty on {name}"), high / (c.0 - a.0), duty, 0.001);
    }
    check("baud rate", chip.serial_ports()[0].baud, 115_200.0, 100.0);
    exit(i32::from(bad > 0));
}
