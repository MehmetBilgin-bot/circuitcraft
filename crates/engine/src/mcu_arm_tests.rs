//! The STM32F103C8 through the `mcu.*` commands. The numbers of guide
//! exercise 38 are pinned here.

use crate::{
    BLINK_ASM, Registry, STM32_ADC_ASM, STM32_BLINK_ASM, STM32_BUTTON_ASM, STM32_CLOCK_ASM,
    STM32_SERIAL_ASM, STM32_TIMER_ASM, Session,
};
use serde_json::{Value, json};

const CHIP: &str = "stm32f103c8";

fn call(s: &mut Session, id: &str, p: Value) -> Value {
    Registry::builtin()
        .call(s, id, &p)
        .unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn error(s: &mut Session, id: &str, p: Value) -> String {
    match Registry::builtin().call(s, id, &p) {
        Ok(v) => panic!("{id} gives {v}"),
        Err(e) => e.to_string(),
    }
}

/// Times (µs) at which a pin changed, with its drive.
fn edges(v: &Value, pin: &str) -> Vec<(f64, String)> {
    v["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["pin"] == pin)
        .map(|c| {
            (
                c["t_us"].as_f64().unwrap(),
                c["drive"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn exercise_38_blinks_the_blue_pill() {
    let mut s = Session::new();
    let p = json!({ "chip": CHIP, "source": STM32_BLINK_ASM, "max_cycles": 10_000_000 });
    let v = call(&mut s, "mcu.run", p);
    assert_eq!(v["stop"], "limit");
    assert_eq!(v["clock_hz"], 8_000_000);
    assert_eq!(v["pins"]["PC13"], "low");
    let e = edges(&v, "PC13");
    // Output (low at once), then a toggle every 3 000 006 cycles.
    assert_eq!(e.len(), 5, "{e:?}");
    for w in e.windows(2).skip(1) {
        assert!((w[1].0 - w[0].0 - 375_000.75).abs() < 1e-3, "{e:?}");
    }
    assert_eq!(v["notes"], json!([]));
}

#[test]
fn exercise_38_runs_at_72_mhz() {
    let mut s = Session::new();
    let p = json!({ "chip": CHIP, "source": STM32_CLOCK_ASM, "max_cycles": 72_000_000 });
    let v = call(&mut s, "mcu.run", p);
    assert_eq!(
        v["clocks"],
        json!({ "source": "PLL", "sysclk": 72_000_000, "hclk": 72_000_000, "pclk1": 36_000_000,
                "pclk2": 72_000_000, "wait_states": 2 })
    );
    let e = edges(&v, "PC13");
    assert_eq!(e.len(), 5, "{e:?}");
    for w in e.windows(2).skip(1) {
        assert!((w[1].0 - w[0].0 - 200_000.0).abs() < 1e-3, "{e:?}");
    }
    assert_eq!(v["sleeping"], true);
    assert_eq!(v["interrupts"]["enabled"], json!([]));
    assert_eq!(v["systick"]["reload"], 14_399_999);
    // Without the wait states the chip could not follow.
    let src = STM32_CLOCK_ASM.replace("movs r1, #0x12", "movs r1, #0x10");
    let v = call(&mut s, "mcu.run", json!({ "chip": CHIP, "source": src }));
    assert_eq!(v["stop"], "fault");
    assert!(v["fault"].as_str().unwrap().contains("wait states"), "{v}");
}

#[test]
fn exercise_38_counts_button_presses() {
    let mut s = Session::new();
    let mut inputs = Vec::new();
    for k in 0..5 {
        inputs.push(json!({ "pin": "PA0", "at_us": 1000 * (2 * k + 1), "level": "low" }));
        inputs.push(json!({ "pin": "PA0", "at_us": 1000 * (2 * k + 2), "level": "float" }));
    }
    let v = call(
        &mut s,
        "mcu.run",
        json!({
            "chip": CHIP, "source": STM32_BUTTON_ASM, "inputs": inputs,
            "memory": { "from": 0x2000_0000, "count": 4 }
        }),
    );
    assert_eq!(v["memory"]["bytes"], json!([5, 0, 0, 0]));
    assert_eq!(v["ports"]["A"]["odr"], 5 << 1 | 1);
    assert_eq!(v["pins"]["PA0"], "pullup");
    assert_eq!(v["pins"]["PA1"], "high");
    assert_eq!(v["interrupts"]["enabled"], json!(["EXTI0 (IRQ 6)"]));
    // PA1 follows the lowest bit, right after each press.
    let e = edges(&v, "PA1");
    assert_eq!(e.len(), 6);
    assert!((1000.0..1010.0).contains(&e[1].0), "{e:?}");
}

#[test]
fn the_session_chip_steps_and_resets() {
    let mut s = Session::new();
    let v = call(
        &mut s,
        "mcu.load",
        json!({ "chip": CHIP, "source": STM32_BLINK_ASM }),
    );
    assert_eq!((&v["ok"], &v["chip"]), (&json!(true), &json!(CHIP)));
    assert_eq!(v["line"], 7);
    assert_eq!(v["pc"], 0x0800_0008);
    assert_eq!(v["registers"].as_array().unwrap().len(), 16);
    assert_eq!(v["registers"][13], 0x2000_5000);
    let v = call(&mut s, "mcu.step", json!({ "instructions": 4 }));
    assert_eq!(v["line"], 11);
    assert_eq!(v["registers"][1], 0x10);
    let v = call(
        &mut s,
        "mcu.set_input",
        json!({ "pin": "PA3", "volts": 3.0 }),
    );
    assert_eq!(v["level"], "high");
    let v = call(
        &mut s,
        "mcu.state",
        json!({ "memory": { "from": 0x0800_0000, "count": 4 } }),
    );
    assert_eq!(v["memory"]["bytes"], json!([0, 0x50, 0, 0x20]));
    let v = call(&mut s, "mcu.reset", json!({}));
    assert_eq!(
        (&v["cycles"], &v["inputs"]["PA3"]),
        (&json!(0), &json!(3.0))
    );
    // Nothing of the AVR is here.
    let e = error(
        &mut s,
        "mcu.set_input",
        json!({ "pin": "PD0", "level": "low" }),
    );
    assert!(e.contains("PC13..PC15"), "{e}");
    let e = error(
        &mut s,
        "mcu.state",
        json!({ "eeprom": { "from": 0, "count": 1 } }),
    );
    assert!(e.contains("no EEPROM"), "{e}");
    for (from, count) in [(0x2000_4FFFu32, 2), (0xFFFF_FFFF, 4), (0x4000_0000, 1)] {
        let p = json!({ "memory": { "from": from, "count": count } });
        assert!(error(&mut s, "mcu.state", p).contains("SRAM"));
    }
    // The other chip takes its place, as before.
    let v = call(&mut s, "mcu.load", json!({ "source": BLINK_ASM }));
    assert_eq!(
        (&v["chip"], &v["clock_hz"]),
        (&json!("atmega328p"), &json!(16_000_000))
    );
}

#[test]
fn programs_travel_as_hex() {
    let mut s = Session::new();
    let v = call(
        &mut s,
        "mcu.assemble",
        json!({ "chip": CHIP, "source": STM32_CLOCK_ASM }),
    );
    assert_eq!(v["labels"]["main"], 0x0800_0040);
    let hex = v["hex"].as_str().unwrap();
    assert!(hex.starts_with(":020000040800F2\n"));
    let from = |s: &mut Session, p: Value| call(s, "mcu.disassemble", p)["lines"].clone();
    let a = from(&mut s, json!({ "chip": CHIP, "hex": hex }));
    assert_eq!(
        a,
        from(&mut s, json!({ "chip": CHIP, "source": STM32_CLOCK_ASM }))
    );
    assert_eq!(a[0]["text"], ".word 0x20005000");
    assert_eq!(
        a[16],
        json!({ "address": 0x0800_0040, "text": "ldr r0, 0x080000a8" })
    );
    let v = call(
        &mut s,
        "mcu.run",
        json!({ "chip": CHIP, "hex": hex, "max_cycles": 100_000 }),
    );
    assert_eq!(
        (&v["stop"], &v["clocks"]["source"]),
        (&json!("limit"), &json!("PLL"))
    );
    // An Arduino Uno program has no vector table for this chip.
    let uno = call(&mut s, "mcu.assemble", json!({ "source": BLINK_ASM }))["hex"].clone();
    let v = call(&mut s, "mcu.run", json!({ "chip": CHIP, "hex": uno }));
    assert_eq!(v["stop"], "fault");
}

#[test]
fn wrong_programs_and_parameters_are_refused() {
    let mut s = Session::new();
    let p = json!({ "chip": CHIP, "source": "nop\nldr r0, [r1, #9999]\nfrob" });
    let v = call(&mut s, "mcu.load", p.clone());
    assert_eq!(v["ok"], false);
    assert_eq!(v["errors"][0]["line"], 3);
    assert!(s.mcu.is_none());
    assert!(error(&mut s, "mcu.run", p).contains("frob"));
    let p = json!({ "chip": "z80", "source": "nop" });
    assert!(error(&mut s, "mcu.run", p).contains("chip"));
    let p = json!({ "chip": CHIP, "source": "nop", "clock_hz": 8_000_000 });
    assert!(error(&mut s, "mcu.run", p).contains("sets its clock"));
    let p = json!({ "chip": CHIP, "hex": ":0100000000FF\n" });
    assert!(error(&mut s, "mcu.load", p).contains("end-of-file"));
    let source = ".word _estack, main+1\nmain: nop\nbkpt";
    let run = |input: Value| json!({ "chip": CHIP, "source": source, "inputs": [input] });
    let p = run(json!({ "at_us": 0, "serial": "x", "port": 4 }));
    assert!(error(&mut s, "mcu.run", p).contains("port"));
    let p = run(json!({ "at_us": 0, "pin": "PA0", "level": "low", "port": 1 }));
    assert!(error(&mut s, "mcu.run", p).contains("`port`"));
    let p = json!({ "source": "break", "inputs": [{ "at_us": 0, "serial": "x", "port": 1 }] });
    assert!(error(&mut s, "mcu.run", p).contains("one serial port"));
}

#[test]
fn exercise_39_blinks_and_dims_with_timers() {
    let mut s = Session::new();
    let p = json!({ "chip": CHIP, "source": STM32_TIMER_ASM });
    call(&mut s, "mcu.load", p);
    // In steps: one answer holds 1000 changes, and the wave makes many.
    let (mut e, mut v) = (Vec::new(), Value::Null);
    for _ in 0..13 {
        v = call(&mut s, "mcu.step", json!({ "cycles": 1_000_000 }));
        assert_eq!(v["changes_dropped"], 0);
        e.extend(edges(&v, "PC13"));
    }
    // An output, low at once; then a toggle every 4 000 000 cycles.
    assert_eq!(e.len(), 4, "{e:?}");
    for w in e.windows(2).skip(1) {
        assert!((w[1].0 - w[0].0 - 500_000.0).abs() < 1e-3, "{e:?}");
    }
    assert_eq!(v["sleeping"], true);
    assert_eq!(
        v["pwm"],
        json!([{ "pin": "PA6", "signal": "TIM3_CH1", "hz": 1000.0, "duty": 0.3, "blocked": null }])
    );
    // PA6 is high for 300 of every 1000 microseconds.
    let e = edges(&v, "PA6");
    let [.., a, b, c] = e.as_slice() else {
        panic!("{e:?}")
    };
    let high = if a.1 == "high" { b.0 - a.0 } else { c.0 - b.0 };
    assert!(
        (c.0 - a.0 - 1000.0).abs() < 0.3 && (high - 300.0).abs() < 0.3,
        "{e:?}"
    );
    let t = &v["timers"];
    assert_eq!(t[0]["name"], "TIM2");
    assert_eq!(
        (&t[0]["prescaler"], &t[0]["top"]),
        (&json!(8000), &json!(499))
    );
    assert_eq!(t[1]["mode"], "up");
    assert_eq!(v["interrupts"]["enabled"], json!(["TIM2 (IRQ 28)"]));
    assert_eq!(v["notes"], json!([]));
    // With PA6 left as it was, the wave stays inside.
    let src = STM32_TIMER_ASM.replace("0x4B444444", "0x44444444");
    let p = json!({ "chip": CHIP, "source": src, "max_cycles": 13_000_000 });
    let v = call(&mut s, "mcu.run", p);
    assert_eq!(v["pwm"][0]["blocked"], "pin_mode");
}

#[test]
fn exercise_39_prints_the_potentiometer() {
    let mut s = Session::new();
    let p = json!({
        "chip": CHIP, "source": STM32_ADC_ASM, "max_cycles": 2_600_000,
        "inputs": [{ "pin": "PA0", "at_us": 0, "volts": 1.65 },
                   { "pin": "PA0", "at_us": 150_000, "volts": 2.5 }]
    });
    let v = call(&mut s, "mcu.run", p);
    assert_eq!(
        v["serial"],
        "2048 1650\r\n2048 1650\r\n3103 2499\r\n3103 2499\r\n"
    );
    assert_eq!(v["serials"], json!({ "USART1": v["serial"] }));
    assert_eq!(
        (&v["usart"]["name"], &v["usart"]["tx_pin"]),
        (&json!("USART1"), &json!("PA9"))
    );
    assert!((v["usart"]["baud"].as_f64().unwrap() - 9603.8).abs() < 0.1);
    assert!((v["pwm"][0]["duty"].as_f64().unwrap() - 3103.0 / 4096.0).abs() < 1e-9);
    assert_eq!(v["adcs"][0]["value"], 3103);
    assert_eq!(v["adcs"][0]["calibrated"], true);
    assert_eq!(v["notes"], json!([]));
}

#[test]
fn exercise_39_dims_from_the_terminal() {
    let mut s = Session::new();
    let v = call(
        &mut s,
        "mcu.load",
        json!({ "chip": CHIP, "source": STM32_SERIAL_ASM }),
    );
    assert_eq!(v["usarts"], json!([]));
    let v = call(&mut s, "mcu.step", json!({ "cycles": 80_000 }));
    assert_eq!(v["serial"], "Brightness 0-9?\r\n");
    assert_eq!(v["pwm"][0]["duty"], 0.0);
    let v = call(&mut s, "mcu.serial_send", json!({ "text": "x3" }));
    assert_eq!(v["waiting"], 2);
    let v = call(&mut s, "mcu.step", json!({ "cycles": 80_000 }));
    assert_eq!(v["serial"], "x3");
    assert!((v["pwm"][0]["duty"].as_f64().unwrap() - 1.0 / 3.0).abs() < 1e-9);
    // Another port, which this program does not use.
    let p = json!({ "text": "9", "port": 2 });
    assert_eq!(call(&mut s, "mcu.serial_send", p)["waiting"], 1);
    let v = call(&mut s, "mcu.step", json!({ "cycles": 80_000 }));
    assert_eq!((&v["serial"], &v["serials"]), (&json!(""), &json!({})));
}
