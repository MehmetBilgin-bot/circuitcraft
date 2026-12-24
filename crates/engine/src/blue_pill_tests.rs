//! The Blue Pill (STM32F103C8) on the schematic. The numbers of guide
//! exercise 40 are pinned here.

use crate::{
    ADC_SERIAL_ASM, BLINK_ASM, Registry, STM32_ADC_ASM, STM32_CLOCK_ASM, STM32_PANEL_ASM, Session,
};
use serde_json::{Value, json};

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

/// A Blue Pill `U1`, then `parts` as (kind, ref, value) and `wires` as
/// (pin, pin, net); `GND1` grounds the board.
fn circuit(parts: &[(&str, &str, Option<&str>)], wires: &[(&str, &str, &str)]) -> Session {
    let mut s = Session::new();
    let own = [("blue_pill", "U1", None), ("ground", "GND1", None)];
    for (kind, r, value) in own.iter().chain(parts) {
        let mut p = json!({ "kind": kind, "ref": r });
        if let Some(v) = value {
            p["value"] = json!(v);
        }
        call(&mut s, "schematic.add_component", p);
    }
    for (a, b, net) in [("U1.GND", "GND1.1", "")].iter().chain(wires) {
        let mut p = json!({ "a": a, "b": b });
        if !net.is_empty() {
            p["net"] = json!(net);
        }
        call(&mut s, "schematic.connect", p);
    }
    s
}

fn flash(s: &mut Session, r: &str, source: &str) -> Value {
    call(s, "mcu.flash", json!({ "ref": r, "source": source }))
}

/// A program for a chip that starts at once: the vector table, then
/// `lines` with the port clocks on and r4 = GPIOA, r5 = GPIOB, r6 = GPIOC.
fn program(lines: &str) -> String {
    format!(
        " .syntax unified\n .word _estack, main\n .thumb_func\nmain:\n ldr r0, =RCC_APB2ENR\n \
         movs r1, #0x1D\n str r1, [r0]\n ldr r4, =GPIOA_BASE\n ldr r5, =GPIOB_BASE\n \
         ldr r6, =GPIOC_BASE\n{lines}\nstop: b stop\n"
    )
}

fn sample(s: &Session, signal: &str, t: f64) -> f64 {
    s.last_tran.as_ref().unwrap().sample(signal, t).unwrap()
}

/// Times (s) at which a signal passes `level`, with its direction.
fn edges(s: &Session, signal: &str, level: f64) -> Vec<(f64, bool)> {
    let tran = s.last_tran.as_ref().unwrap();
    let v = &tran.signals[signal];
    tran.time
        .windows(2)
        .zip(v.windows(2))
        .filter(|(_, v)| (v[0] > level) != (v[1] > level))
        .map(|(t, v)| (t[0], v[1] > level))
        .collect()
}

fn indicator<'a>(out: &'a Value, r: &str) -> &'a Value {
    let all = out["indicators"].as_array().unwrap();
    all.iter().find(|i| i["ref"] == r).unwrap()
}

/// The pins change in the circuit when the same program changes them on
/// the microcontroller tab, through a change of the clock from 8 to 72 MHz.
#[test]
fn a_program_keeps_its_time_through_a_clock_change() {
    let mut s = circuit(
        &[("resistor", "R1", Some("10k"))],
        &[("U1.PC13", "R1.1", "led"), ("R1.2", "GND1.1", "")],
    );
    flash(&mut s, "U1", STM32_CLOCK_ASM);
    let out = call(&mut s, "sim.run_tran", json!({ "tstop": 0.7 }));
    let alone = call(
        &mut Session::new(),
        "mcu.run",
        json!({ "chip": "stm32f103c8", "source": STM32_CLOCK_ASM, "max_cycles": 51_000_000 }),
    );
    let want: Vec<(f64, bool)> = alone["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["pin"] == "PC13")
        .map(|c| (c["t_us"].as_f64().unwrap() * 1e-6, c["drive"] == "high"))
        .collect();
    let got = edges(&s, "v(led)", 1.65);
    // The first change, low, does not move the pulled-down node.
    let want = &want[1..];
    assert_eq!(got.len(), 3, "{got:?}");
    for ((t, up), (t0, up0)) in got.iter().zip(want) {
        assert_eq!(up, up0);
        assert!((t - t0).abs() < 2e-8, "{t} {t0}");
    }
    let board = &out["mcu"]["U1"];
    assert_eq!(board["clock_hz"], 72_000_000);
    assert_eq!(board["sleeping"], true);
    // Lit (PC13 low) up to 0.2 s and from 0.4 to 0.6 s.
    let level = board["level"].as_f64().unwrap();
    assert!((level - 0.4 / 0.7).abs() < 0.01, "{level}");
}

#[test]
fn pins_have_the_resistances_of_the_datasheet() {
    // PA1 high and PA2 low into 330 Ω, PA3 pulled up and PA4 pulled down
    // against 40 kΩ.
    let mut s = circuit(
        &[
            ("resistor", "R1", Some("330")),
            ("resistor", "R2", Some("330")),
            ("resistor", "R3", Some("40k")),
            ("resistor", "R4", Some("40k")),
        ],
        &[
            ("U1.PA1", "R1.1", "high"),
            ("R1.2", "GND1.1", ""),
            ("U1.3V3", "R2.1", "vdd"),
            ("U1.PA2", "R2.2", "low"),
            ("U1.PA3", "R3.1", "up"),
            ("R3.2", "GND1.1", ""),
            ("U1.PA4", "R4.1", "down"),
            ("R4.2", "U1.3V3", ""),
        ],
    );
    flash(
        &mut s,
        "U1",
        &program(
            " ldr r1, =0x44488224\n str r1, [r4, #GPIOx_CRL]\n movs r1, #0b01010\n str r1, [r4, #GPIOx_ODR]",
        ),
    );
    call(&mut s, "sim.run_tran", json!({ "tstop": 1e-3 }));
    let v = |n: &str| sample(&s, n, 0.9e-3);
    let vdd = v("v(vdd)");
    assert!((3.28..3.30).contains(&vdd), "{vdd}");
    for (got, want) in [
        (v("v(high)"), vdd * 330.0 / 380.0),
        (v("v(low)"), vdd * 50.0 / 380.0),
        (v("v(up)"), vdd / 2.0),
    ] {
        assert!((got - want).abs() < 2e-3, "{got} {want}");
    }
    let i = v("i(u1.pa1)");
    assert!((i - vdd / 380.0).abs() < 1e-5, "{i}");
    assert!((v("i(u1.pa2)") + vdd / 380.0).abs() < 1e-5);
}

/// The converter reads a divider and the PWM is filtered back to it.
#[test]
fn a_blue_pill_reads_a_divider_prints_it_and_dims_by_pwm() {
    let mut s = circuit(
        &[
            ("resistor", "R1", Some("30k")),
            ("resistor", "R2", Some("10k")),
            ("resistor", "R3", Some("10k")),
            ("capacitor", "C1", Some("1u")),
        ],
        &[
            ("U1.3V3", "R1.1", "vdd"),
            ("R1.2", "R2.1", "a0"),
            ("R2.1", "U1.PA0", ""),
            ("R2.2", "GND1.1", ""),
            ("U1.PA6", "R3.1", "pwm"),
            ("R3.2", "C1.1", "smooth"),
            ("C1.2", "GND1.1", ""),
        ],
    );
    flash(&mut s, "U1", STM32_ADC_ASM);
    let out = call(&mut s, "sim.run_tran", json!({ "tstop": 0.15 }));
    // 0.825 V of 3.3 V: 4096 / 4 = 1024, less what the board takes.
    let board = &out["mcu"]["U1"];
    let text = board["serial"].as_str().unwrap();
    let value: f64 = text.split(' ').next().unwrap().parse().unwrap();
    assert!((1022.0..=1024.0).contains(&value), "{text:?}");
    assert_eq!(board["serials"]["USART1"], text);
    let mean = sample(&s, "v(smooth)", 0.15);
    assert!(
        (mean - 0.825 * (1.0 - (-0.05f64 / 0.01).exp())).abs() < 0.03,
        "{mean}"
    );
}

/// Boards talk over wires: an Arduino Uno's serial output (5 V) goes into
/// PA10 of the Blue Pill, which takes 5 V, and comes back bit by bit out
/// of PA9; a second Blue Pill listens there on its USART2.
#[test]
fn boards_talk_over_a_serial_wire() {
    let mut s = circuit(
        &[
            ("arduino_uno", "U2", None),
            ("blue_pill", "U3", None),
            ("voltage_source", "V1", Some("2.5")),
        ],
        &[
            ("U2.GND", "GND1.1", ""),
            ("U3.GND", "GND1.1", ""),
            ("V1.2", "GND1.1", ""),
            ("V1.1", "U2.A0", ""),
            ("U2.D1", "U1.PA10", "wire"),
            ("U1.PA9", "U3.PA3", "back"),
        ],
    );
    let echo = program(
        " ldr r1, =0x444444B4\n str r1, [r4, #GPIOx_CRH]\n ldr r0, =RCC_APB2ENR\n \
         ldr r1, =RCC_APB2ENR_IOPAEN | RCC_APB2ENR_USART1EN\n str r1, [r0]\n \
         ldr r7, =USART1_BASE\n ldr r1, =833\n str r1, [r7, #USARTx_BRR]\n \
         ldr r1, =USART_CR1_UE | USART_CR1_TE | USART_CR1_RE\n str r1, [r7, #USARTx_CR1]\n\
         1: ldr r1, [r7, #USARTx_SR]\n tst r1, #USART_SR_RXNE\n beq 1b\n \
         ldr r1, [r7, #USARTx_DR]\n str r1, [r7, #USARTx_DR]\n b 1b",
    );
    // Prints on USART1 what comes in on USART2.
    let listen = echo
        .replace(
            "ldr r1, =833",
            "ldr r1, =833\n ldr r8, =USART2_BASE\n str r1, [r8, #USARTx_BRR]",
        )
        .replace(
            " str r1, [r7, #USARTx_CR1]\n",
            " str r1, [r7, #USARTx_CR1]\n str r1, [r8, #USARTx_CR1]\n",
        )
        .replace("ldr r1, [r7, #USARTx_SR]", "ldr r1, [r8, #USARTx_SR]")
        .replace("ldr r1, [r7, #USARTx_DR]", "ldr r1, [r8, #USARTx_DR]")
        .replace(
            " ldr r7, =USART1_BASE",
            " ldr r0, =RCC_APB1ENR\n ldr r1, =RCC_APB1ENR_USART2EN\n str r1, [r0]\n \
             ldr r7, =USART1_BASE",
        );
    call(
        &mut s,
        "mcu.flash",
        json!({ "ref": "U2", "source": ADC_SERIAL_ASM }),
    );
    flash(&mut s, "U1", &echo);
    flash(&mut s, "U3", &listen);
    let out = call(&mut s, "sim.run_tran", json!({ "tstop": 0.012 }));
    let mcu = &out["mcu"];
    assert_eq!(mcu["U2"]["serial"], "512\r\n");
    assert_eq!(mcu["U1"]["serial"], "512\r\n", "{mcu}");
    assert_eq!(mcu["U3"]["serial"], "512\r\n", "{mcu}");
    // The Uno drives 5 V into a pin that takes it.
    assert!(sample(&s, "v(wire)", 0.011) > 4.9);
    assert_eq!(mcu["U1"]["beyond"], json!([]));
}

#[test]
fn a_voltage_a_pin_does_not_take_is_told() {
    let mut s = circuit(
        &[
            ("resistor", "R1", Some("10k")),
            ("resistor", "R2", Some("10k")),
            ("voltage_source", "V1", Some("-1")),
        ],
        &[
            ("U1.5V", "R1.1", "five"),
            ("R1.2", "U1.PA0", ""),
            ("R1.1", "R2.1", ""),
            ("R2.2", "U1.PB12", ""),
            ("V1.1", "U1.PB5", ""),
            ("V1.2", "GND1.1", ""),
        ],
    );
    flash(&mut s, "U1", &program(""));
    let out = call(&mut s, "sim.run_tran", json!({ "tstop": 1e-3 }));
    let beyond = out["mcu"]["U1"]["beyond"].as_array().unwrap();
    // PB12 takes 5 V.
    assert_eq!(beyond.len(), 2, "{beyond:?}");
    let near = |v: &Value, want: f64| (v.as_f64().unwrap() - want).abs() < 0.01;
    assert_eq!(beyond[0]["pin"], "PA0");
    assert!(near(&beyond[0]["volts"], 5.0) && near(&beyond[0]["limit"], 3.6));
    assert_eq!(beyond[1]["pin"], "PB5");
    assert!(near(&beyond[1]["volts"], -1.0) && near(&beyond[1]["limit"], -0.3));
    // The slip of a forgotten peripheral clock comes with the report.
    flash(
        &mut s,
        "U1",
        " .word _estack, main\n .thumb_func\nmain: ldr r0, =GPIOC_ODR\n str r0, [r0]\ns: b s",
    );
    let out = call(&mut s, "sim.run_tran", json!({ "tstop": 1e-4 }));
    let notes = out["mcu"]["U1"]["notes"].to_string();
    assert!(notes.contains("RCC_APB2ENR_IOPCEN"), "{notes}");
}

#[test]
fn programs_belong_to_their_chip() {
    let mut s = circuit(&[("arduino_uno", "U2", None)], &[("U2.GND", "GND1.1", "")]);
    let read = |s: &mut Session, r: &str| call(s, "mcu.read_program", json!({ "ref": r }));
    let v = read(&mut s, "U1");
    assert_eq!(
        (&v["chip"], &v["format"]),
        (&json!("stm32f103c8"), &json!("none"))
    );
    assert_eq!(read(&mut s, "U2")["chip"], "atmega328p");
    // Assembly of the other chip is refused with its lines.
    let e = error(
        &mut s,
        "mcu.flash",
        json!({ "ref": "U1", "source": BLINK_ASM }),
    );
    assert!(e.contains("line"), "{e}");
    let e = error(
        &mut s,
        "mcu.flash",
        json!({ "ref": "U2", "source": STM32_PANEL_ASM }),
    );
    assert!(e.contains("line"), "{e}");
    assert_eq!(read(&mut s, "U1")["format"], "none");
    // A HEX file works as well, and is part of the document and its undo.
    let hex = call(
        &mut s,
        "mcu.assemble",
        json!({ "chip": "stm32f103c8", "source": STM32_PANEL_ASM }),
    );
    let v = call(
        &mut s,
        "mcu.flash",
        json!({ "ref": "U1", "hex": hex["hex"] }),
    );
    assert_eq!(v["bytes"], hex["bytes"]);
    assert_eq!(v.get("words"), None);
    let text = s.doc.to_json().unwrap();
    assert_eq!(cc_doc::Document::from_json(&text).unwrap(), s.doc);
    let moved = text.replace("\"blue_pill\"", "\"opamp\"");
    assert!(cc_doc::Document::from_json(&moved).is_err());
    call(&mut s, "edit.undo", Value::Null);
    assert_eq!(read(&mut s, "U1")["format"], "none");
    call(&mut s, "edit.redo", Value::Null);
    assert_eq!(read(&mut s, "U1")["format"], "hex");
    let v = call(&mut s, "mcu.flash", json!({ "ref": "U1", "erase": true }));
    assert_eq!(v["bytes"], 0);
    assert_eq!(read(&mut s, "U1")["format"], "none");
    // The Uno's HEX has no vector table for this chip.
    let uno = call(&mut s, "mcu.assemble", json!({ "source": BLINK_ASM }));
    call(
        &mut s,
        "mcu.flash",
        json!({ "ref": "U1", "hex": uno["hex"] }),
    );
    let e = error(&mut s, "sim.run_tran", json!({ "tstop": 1e-3 }));
    assert!(e.starts_with("U1: "), "{e}");
}

#[test]
fn what_cannot_be_simulated_is_refused() {
    let mut s = circuit(&[], &[]);
    flash(&mut s, "U1", STM32_PANEL_ASM);
    let e = error(
        &mut s,
        "sim.run_tran",
        json!({ "tstop": 21.0, "tstep": 1e-2 }),
    );
    assert!(
        e.starts_with("not yet supported") && e.contains("Blue Pill"),
        "{e}"
    );
    let e = error(&mut s, "document.export_spice", json!({}));
    assert!(
        e.starts_with("not yet supported") && e.contains("U1 (Blue Pill)"),
        "{e}"
    );
    // At the operating point the chip is in reset; its insides stay hidden.
    let op = call(&mut s, "sim.run_op", Value::Null);
    for map in ["node_voltages", "branch_currents"] {
        for name in op[map].as_object().unwrap().keys() {
            assert!(!name.contains(".src") && !name.contains(".h"), "{name}");
        }
    }
    // Runs into the erased flash.
    flash(
        &mut s,
        "U1",
        " .word _estack, main\n .thumb_func\nmain: nop",
    );
    let e = error(&mut s, "sim.run_tran", json!({ "tstop": 1e-3 }));
    assert!(e.starts_with("U1: ") && e.contains("erased flash"), "{e}");
}

/// A Blue Pill on a sheet used twice: each place may run a program of its
/// own.
#[test]
fn boards_on_a_sheet_run_a_program_in_each_place() {
    let mut s = Session::new();
    call(
        &mut s,
        "schematic.add_sheet",
        json!({ "name": "node", "left": ["G"], "right": ["OUT"] }),
    );
    call(
        &mut s,
        "schematic.add_component",
        json!({ "kind": "blue_pill", "ref": "U1", "sheet": "node" }),
    );
    for (a, b) in [("U1.GND", "PORT1.1"), ("U1.PC13", "PORT2.1")] {
        call(
            &mut s,
            "schematic.connect",
            json!({ "a": a, "b": b, "sheet": "node" }),
        );
    }
    for (kind, r, value) in [
        ("sheet", "SH1", "node"),
        ("sheet", "SH2", "node"),
        ("resistor", "R1", "10k"),
        ("resistor", "R2", "10k"),
        ("ground", "GND1", ""),
    ] {
        let mut p = json!({ "kind": kind, "ref": r });
        if !value.is_empty() {
            p["value"] = json!(value);
        }
        call(&mut s, "schematic.add_component", p);
    }
    for (a, b, net) in [
        ("SH1.G", "GND1.1", "0"),
        ("SH2.G", "GND1.1", "0"),
        ("SH1.OUT", "R1.1", "one"),
        ("SH2.OUT", "R2.1", "two"),
        ("R1.2", "GND1.1", "0"),
        ("R2.2", "GND1.1", "0"),
    ] {
        call(
            &mut s,
            "schematic.connect",
            json!({ "a": a, "b": b, "net": net }),
        );
    }
    let set = |odr: &str| {
        program(&format!(
            " ldr r1, =0x44244444\n str r1, [r6, #GPIOx_CRH]\n ldr r1, ={odr}\n \
             str r1, [r6, #GPIOx_ODR]"
        ))
    };
    flash(&mut s, "SH1.U1", &set("0"));
    flash(&mut s, "SH2.U1", &set("1 << 13"));
    let out = call(&mut s, "sim.run_tran", json!({ "tstop": 1e-3 }));
    assert!(sample(&s, "v(one)", 0.9e-3).abs() < 0.01);
    assert!(sample(&s, "v(two)", 0.9e-3) > 3.2);
    let level = |r: &str| out["mcu"][r]["level"].as_f64().unwrap();
    assert!(
        level("SH1.U1") > 0.98 && level("SH2.U1") < 0.02,
        "{}",
        out["mcu"]
    );
}

/// Exercise 40 of the guide: the `blue_pill_panel` example.
#[test]
fn exercise_40_matches_the_guide() {
    let mut s = Session::new();
    call(
        &mut s,
        "document.load_example",
        json!({ "name": "blue_pill_panel" }),
    );
    let v = call(
        &mut s,
        "sim.run_tran",
        json!({ "tstop": 0.01, "tstep": 1e-5, "max_points": 100_000 }),
    );
    assert_eq!(v["mcu"]["U1"]["level"].as_f64().map(f64::round), Some(1.0));
    // PWM: 8 MHz / 4096 = 1953 Hz, half the time high, 3.1 V into the LED.
    let pwm = edges(&s, "v(pwm)", 1.5);
    let rises: Vec<f64> = pwm.iter().filter(|e| e.1).map(|e| e.0).collect();
    let falls: Vec<f64> = pwm.iter().filter(|e| !e.1).map(|e| e.0).collect();
    let period = rises[4] - rises[3];
    assert!((1.0 / period - 1953.1).abs() < 1.0, "{period}");
    let fall = falls.iter().find(|t| **t > rises[3]).unwrap();
    let duty = (fall - rises[3]) / period;
    assert!((duty - 0.5).abs() < 2e-3, "{duty}");
    let mid = rises[3] + period / 4.0;
    let (volts, amps) = (sample(&s, "v(pwm)", mid), sample(&s, "i(led2)", mid));
    assert!((volts - 3.11).abs() < 0.01, "{volts}");
    assert!((amps - 3.8e-3).abs() < 0.1e-3, "{amps}");

    call(&mut s, "sim.live_start", json!({}));
    let mut text = String::new();
    let mut advance = |s: &mut Session, n: usize| {
        let mut last = Value::Null;
        for _ in 0..n {
            last = call(s, "sim.live_advance", json!({ "dt": 0.05 }));
            text.push_str(indicator(&last, "U1")["serial"].as_str().unwrap());
        }
        last
    };
    let level = |v: &Value, r: &str| indicator(v, r)["level"].as_f64().unwrap();
    // PC13 is low from the start: the board's LED is lit up to 0.5 s.
    let at = advance(&mut s, 5);
    assert!(level(&at, "U1") > 0.999 && level(&at, "LED1") < 1e-3);
    call(
        &mut s,
        "schematic.toggle",
        json!({ "ref": "S1", "state": 1 }),
    );
    let at = advance(&mut s, 7);
    assert!(level(&at, "U1") < 1e-3, "{at}");
    assert!((0.18..0.20).contains(&level(&at, "LED1")), "{at}");
    call(
        &mut s,
        "schematic.toggle",
        json!({ "ref": "S1", "state": 0 }),
    );
    // At 1 s the sine on PA0 peaks at 3.2 V.
    let at = advance(&mut s, 9);
    assert!(
        level(&at, "LED1") < 1e-3 && level(&at, "U1") > 0.999,
        "{at}"
    );
    assert!((0.18..0.19).contains(&level(&at, "LED2")), "{at}");
    assert_eq!(
        text.lines().collect::<Vec<_>>(),
        [
            "2048 1650",
            "2642 2128",
            "3179 2561",
            "3604 2903",
            "3877 3123",
            "3971 3199"
        ]
    );
    // Another program starts the run again.
    flash(&mut s, "U1", STM32_CLOCK_ASM);
    let at = call(&mut s, "sim.live_advance", json!({ "dt": 0.05 }));
    assert_eq!(at["restarted"], true);
}

/// Text typed in the live run reaches the port the program uses, and a
/// long run does not fill the record of what it sent.
#[test]
fn a_live_blue_pill_answers_serial_text() {
    let mut s = circuit(&[], &[]);
    flash(&mut s, "U1", crate::STM32_SERIAL_ASM);
    let send = json!({ "ref": "U1", "text": "7x" });
    error(&mut s, "mcu.serial_send", send.clone());
    call(&mut s, "sim.live_start", Value::Null);
    call(&mut s, "sim.live_advance", json!({ "dt": 5e-3 }));
    call(&mut s, "mcu.serial_send", send);
    let v = call(
        &mut s,
        "mcu.serial_send",
        json!({ "ref": "U1", "port": 1, "text": "y" }),
    );
    assert!(v["waiting"].as_u64().unwrap() >= 2, "{v}");
    error(
        &mut s,
        "mcu.serial_send",
        json!({ "ref": "GND1", "text": "y" }),
    );
    let v = call(&mut s, "sim.live_advance", json!({ "dt": 1e-3 }));
    assert_eq!(indicator(&v, "U1")["serial"], "7xy");
    assert_eq!(indicator(&v, "U1")["serials"]["USART1"], "7xy");
    let v = call(&mut s, "sim.live_advance", json!({ "dt": 1e-3 }));
    assert_eq!(indicator(&v, "U1")["serial"], "");
}

/// The board goes onto a printed board with its two pin rows.
#[test]
fn a_blue_pill_has_a_footprint_with_its_pins() {
    let mut s = Session::new();
    call(
        &mut s,
        "document.load_example",
        json!({ "name": "blue_pill_panel" }),
    );
    call(&mut s, "pcb.update_from_schematic", json!({}));
    let c = &s.doc.schematic.components["U1"];
    let fp = cc_pcb_geom::footprint::by_name("BLUE-PILL").unwrap();
    let map = crate::pcb::pad_map(&s.doc.schematic, c, &fp).unwrap();
    assert_eq!(map.len(), c.kind.pins().len());
    assert!(map.iter().all(|(pin, pad)| pin == pad), "{map:?}");
}
