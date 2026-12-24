use super::asm::{assemble, disassemble};
use super::*;
use crate::pins::DigitalPins;
use crate::scheduler::CoSimScheduler;
use crate::{Logic, PinDrive, PinId, SimTime};

struct NoPins;
impl PinBus for NoPins {
    fn read(&self, _: PinId) -> Logic {
        Logic::Unknown
    }
    fn drive(&mut self, _: PinId, _: PinDrive) {}
    fn voltage(&self, _: PinId) -> f64 {
        0.0
    }
}

fn cpu(src: &str) -> Atmega328p {
    let p = assemble(src).unwrap_or_else(|e| panic!("{e:?}"));
    Atmega328p::from_words(&p.words, 16_000_000).unwrap()
}

/// Runs to a BREAK (at most `limit` instructions).
fn run(c: &mut Atmega328p, pins: &mut DigitalPins, limit: usize) {
    for _ in 0..limit {
        c.step(pins).unwrap();
        pins.commit(c.cycles(), c.time());
        if c.take_stop().is_some() {
            return;
        }
    }
    panic!("no break after {limit} instructions, pc {:#x}", c.pc());
}

/// Runs until an error containing `text`.
fn run_err(c: &mut Atmega328p, pins: &mut DigitalPins, text: &str) {
    for _ in 0..100 {
        if let Err(e) = c.step(pins) {
            let e = e.to_string();
            assert!(
                e.starts_with("not yet supported: ") && e.contains(text),
                "{e}"
            );
            return;
        }
    }
    panic!("no error after 100 instructions");
}

fn pins() -> DigitalPins {
    DigitalPins::new(5.0, 10_000)
}

#[test]
fn runs_nop_rjmp_loop_deterministically() {
    // nop; rjmp .-4 (back to nop)
    let image = [0x00, 0x00, 0xFE, 0xCF];
    let mut sched = CoSimScheduler::new();
    sched.add(Box::new(Atmega328p::new(&image, 16_000_000).unwrap()));
    sched
        .run_until(SimTime::from_seconds(1e-6).unwrap(), &mut NoPins)
        .unwrap();
    assert_eq!(sched.now(), SimTime(1_000_000));
}

#[test]
fn erased_flash_and_size_limits_are_errors() {
    let mut c = Atmega328p::new(&[], 16_000_000).unwrap();
    let err = c.step(&mut NoPins).unwrap_err().to_string();
    assert!(
        err.starts_with("not yet supported: the program ran into empty flash"),
        "{err}"
    );
    assert!(Atmega328p::new(&vec![0; FLASH_BYTES + 1], 1).is_err());
}

#[test]
fn flags_match_wide_arithmetic() {
    for d in 0..=255u8 {
        for r in 0..=255u8 {
            for carry in [false, true] {
                let c = u16::from(carry);
                let (res, f) = add8(d, r, carry);
                let wide = u16::from(d) + u16::from(r) + c;
                let signed = i16::from(d as i8) + i16::from(r as i8) + c as i16;
                assert_eq!(res, wide as u8);
                assert_eq!(f & 1 != 0, wide > 255, "C {d}+{r}");
                assert_eq!(
                    f >> V & 1 != 0,
                    !(-128..=127).contains(&signed),
                    "V {d}+{r}"
                );
                assert_eq!(f >> H & 1 != 0, (d & 15) + (r & 15) + c as u8 > 15, "H");
                assert_eq!(f >> Z & 1 != 0, res == 0);
                assert_eq!(f >> N & 1 != 0, res >= 128);
                assert_eq!(f >> S & 1 != 0, signed < 0, "S {d}+{r}");

                let (res, f) = sub8(d, r, carry, None);
                let signed = i16::from(d as i8) - i16::from(r as i8) - c as i16;
                assert_eq!(res, d.wrapping_sub(r).wrapping_sub(c as u8));
                assert_eq!(f & 1 != 0, u16::from(d) < u16::from(r) + c, "C {d}-{r}");
                assert_eq!(
                    f >> V & 1 != 0,
                    !(-128..=127).contains(&signed),
                    "V {d}-{r}"
                );
                assert_eq!(f >> H & 1 != 0, (d & 15) < (r & 15) + c as u8, "H {d}-{r}");
                assert_eq!(f >> S & 1 != 0, signed < 0, "S {d}-{r}");
                let (_, f) = sub8(d, r, carry, Some(false));
                assert_eq!(f >> Z & 1, 0);
            }
        }
    }
}

#[test]
fn every_instruction_reassembles_from_its_text() {
    let mut checked = 0;
    for w in 0..=u16::MAX {
        let Some(i) = Instr::decode(w, 0x0123) else {
            continue;
        };
        if let Instr::Jmp { k } | Instr::Call { k } = i
            && k as usize >= FLASH_WORDS
        {
            continue;
        }
        let text = format!(".org 0x100\n{i}");
        let p = assemble(&text).unwrap_or_else(|e| panic!("{i}: {e:?}"));
        let got: Vec<u16> = p.words.iter().skip(0x100).copied().collect();
        assert_eq!(got, i.encode(), "{w:#06x} `{i}`");
        checked += 1;
    }
    assert!(checked > 60_000);
}

#[test]
fn delay_loop_takes_the_manual_cycle_counts() {
    let mut c = cpu("
        ldi r16, 200   ; 1 cycle
    loop:
        dec r16        ; 1 cycle
        brne loop      ; 2 cycles taken, 1 not
        break
    ");
    run(&mut c, &mut pins(), 1000);
    assert_eq!(c.cycles(), 1 + 200 + 199 * 2 + 1 + 1);
    assert_eq!(c.instructions(), 1 + 200 * 2 + 1);
}

#[test]
fn arithmetic_memory_and_calls() {
    // Fibonacci numbers into SRAM, a 16x16 multiply, a table read by LPM,
    // a subroutine with the stack.
    let mut c = cpu("
        .equ COUNT = 12
        .def n = r20
        ldi XL, lo8(0x0100)
        ldi XH, hi8(0x0100)
        ldi r16, 1
        ldi r17, 1
        ldi n, COUNT
    fib:
        st X+, r16
        mov r18, r16
        add r16, r17
        mov r17, r18
        dec n
        brne fib
        ; 1234 * 567 = 699678 = 0x000AAD1E with mul
        ldi r22, lo8(1234)
        ldi r23, hi8(1234)
        ldi r24, lo8(567)
        ldi r25, hi8(567)
        rcall mul16
        sts 0x0200, r18
        sts 0x0201, r19
        sts 0x0202, r20
        sts 0x0203, r21
        ; sum the table
        ldi ZL, lo8(table*2)
        ldi ZH, hi8(table*2)
        clr r2
        ldi r16, 5
    sum:
        lpm r0, Z+
        add r2, r0
        dec r16
        brne sum
        break
    mul16:              ; r21:r20:r19:r18 = r23:r22 * r25:r24
        push r16
        clr r16
        mul r22, r24
        movw r18, r0
        mul r23, r25
        movw r20, r0
        mul r23, r24
        add r19, r0
        adc r20, r1
        adc r21, r16
        mul r22, r25
        add r19, r0
        adc r20, r1
        adc r21, r16
        pop r16
        ret
    table:
        .db 10, 20, 30, 40, 50
    ");
    let mut p = pins();
    run(&mut c, &mut p, 10_000);
    let fib: Vec<u8> = (0..12).map(|k| c.peek(0x100 + k)).collect();
    assert_eq!(fib, [1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233]);
    let product = u32::from_le_bytes([c.peek(0x200), c.peek(0x201), c.peek(0x202), c.peek(0x203)]);
    assert_eq!(product, 1234 * 567);
    assert_eq!(c.reg(2), 150);
    assert_eq!(c.sp(), io::RAMEND);
    assert_eq!(c.reg(16), 0);
}

#[test]
fn blink_toggles_pb5_with_the_computed_period() {
    // Toggle PB5 (the Uno's LED) every 3 + 4*250 + ... cycles.
    let mut c = cpu("
        sbi DDRB, DDB5
    again:
        sbi PINB, PINB5    ; toggle (2 cycles)
        ldi r16, 250       ; 1
    wait:
        nop                ; 1
        dec r16            ; 1
        brne wait          ; 2 / 1
        rjmp again         ; 2
    ");
    let mut p = pins();
    for _ in 0..5000 {
        c.step(&mut p).unwrap();
        p.commit(c.cycles(), c.time());
    }
    let led = pin_by_name("PB5").unwrap();
    let t: Vec<u64> = p
        .changes()
        .iter()
        .filter(|ch| ch.pin == led)
        .map(|ch| ch.cycle)
        .collect();
    // DDR set: low; then each toggle.
    assert_eq!(
        p.changes().first().map(|ch| (ch.pin, ch.drive)),
        Some((led, PinDrive::Low))
    );
    let period = 2 + 1 + 250 * 4 - 1 + 2;
    assert!(t.len() > 4);
    for pair in t.windows(2).skip(1) {
        assert_eq!(pair[1] - pair[0], period);
    }
    assert_eq!(pin_name(led), "PB5");
    assert_eq!(pin_by_name("pd2"), Some(PinId(18)));
    assert_eq!(pin_by_name("PB6"), None);
}

#[test]
fn int0_wakes_the_cpu_from_sleep_on_a_falling_edge() {
    let mut c = cpu("
        jmp main
        .org INT0addr
        jmp on_button
        .org 0x40
    main:
        sbi PORTD, PD2          ; pull-up on INT0
        ldi r16, (1 << ISC01)   ; falling edge
        sts EICRA, r16
        sbi EIMSK, INT0
        ldi r16, (1 << SE)
        out SMCR, r16
        sei
    idle:
        sleep
        cpi r20, 2
        brne idle
        break
    on_button:
        inc r20
        reti
    ");
    let mut p = pins();
    let button = pin_by_name("PD2").unwrap();
    let mut presses = 0;
    for k in 0..400 {
        if k == 100 || k == 300 {
            p.set_input(button, Logic::Low);
            presses += 1;
        }
        if k == 200 {
            p.set_input(button, Logic::Unknown);
        }
        c.step(&mut p).unwrap();
        p.commit(c.cycles(), c.time());
        if c.take_stop().is_some() {
            break;
        }
    }
    assert_eq!(presses, 2);
    assert_eq!(c.reg(20), 2);
    assert!(!c.is_sleeping());
    assert_eq!(c.peek(io::EIFR), 0);
    assert_eq!(c.sp(), io::RAMEND);
}

#[test]
fn pin_change_interrupt_on_port_b() {
    let mut c = cpu("
        rjmp main
        .org PCI0addr
        rjmp changed
    main:
        ldi r16, 1 << PCINT0
        sts PCMSK0, r16
        ldi r16, 1 << PCIE0
        sts PCICR, r16
        sei
    wait:
        cpi r21, 2
        brne wait
        break
    changed:
        inc r21
        reti
    ");
    let mut p = pins();
    let b0 = pin_by_name("PB0").unwrap();
    for k in 0..300 {
        if k == 50 {
            p.set_input(b0, Logic::High);
        }
        if k == 150 {
            p.set_input(b0, Logic::Low);
        }
        c.step(&mut p).unwrap();
        if c.take_stop().is_some() {
            break;
        }
    }
    assert_eq!(c.reg(21), 2);
}

#[test]
fn faults_and_unmodelled_peripherals_are_errors() {
    let mut c = cpu("ldi r16, 0x50\nout SPCR, r16\n");
    let mut p = pins();
    c.step(&mut p).unwrap();
    let e = c.step(&mut p).unwrap_err().to_string();
    assert!(e.starts_with("not yet supported: SPCR = 0x50"), "{e}");

    let mut c = cpu("ldi r16, 0\nout SPCR, r16\nldi r16, 0xFF\nout TIFR0, r16\nbreak");
    run(&mut c, &mut p, 10);

    // Reserved modes are refused.
    let mut c = cpu("ldi r16, 0x02\nout TCCR0A, r16\nldi r16, 0x09\nout TCCR0B, r16\n");
    run_err(&mut c, &mut p, "waveform generation mode 6 is reserved");
    let mut c = cpu("ldi r16, 0xC6\nsts UCSR0C, r16\n");
    run_err(&mut c, &mut p, "synchronous USART");
    let mut c = cpu("ldi r16, 0x05\nsts ADMUX, r16\nldi r16, 0xC7\nsts ADCSRA, r16\n");
    run_err(&mut c, &mut p, "AREF");
    let mut c = cpu("ldi r16, 0x47\nsts ADMUX, r16\n");
    run_err(&mut c, &mut p, "ADC6 and ADC7");
    let mut c = cpu("ldi r16, 0x09\nout SMCR, r16\nsleep\n");
    run_err(&mut c, &mut p, "SMCR.SM = 4");

    let mut c = cpu("ldi ZL, 0\nldi ZH, 0x09\nld r0, Z\n");
    c.step(&mut p).unwrap();
    c.step(&mut p).unwrap();
    let e = c.step(&mut p).unwrap_err().to_string();
    assert!(e.contains("outside data memory"), "{e}");

    let mut c = cpu("ret\n");
    let e = c.step(&mut p).unwrap_err().to_string();
    assert!(e.contains("stack underflow"), "{e}");

    let mut c = cpu("loop: rcall loop\n");
    let mut err = None;
    for _ in 0..2000 {
        if let Err(e) = c.step(&mut p) {
            err = Some(e.to_string());
            break;
        }
    }
    assert!(err.unwrap().contains("stack overflow"));
}

#[test]
fn assembler_reports_errors_with_lines() {
    let errs =
        assemble("ldi r5, 1\nfoo r1\nbrne nowhere\nadiw r23, 1\nx: nop\nx: nop\n").unwrap_err();
    let text: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
    assert_eq!(
        text,
        [
            "line 2: unknown instruction `foo`",
            "line 6: label `x` is defined twice"
        ]
    );
    let errs = assemble("ldi r5, 1\nbrne nowhere\nadiw r23, 1\nldi r16, 300\n").unwrap_err();
    let text: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
    assert_eq!(
        text,
        [
            "line 1: this instruction takes r16..r31, not r5",
            "line 2: unknown symbol `nowhere`",
            "line 3: this instruction takes the pair starting at r24, r26, r28, r30, not r23",
            "line 4: constant 300 is out of range (-128..255)",
        ]
    );
    let e = assemble("brne far\n.org 100\nfar: nop\n").unwrap_err();
    assert!(e[0].message.contains("99 words away"), "{e:?}");
}

#[test]
fn disassembly_lists_instructions() {
    let p = assemble("ldi r16, 0x2A\nlds r0, 0x0100\nrjmp PC\n").unwrap();
    let text: Vec<String> = disassemble(&p.words)
        .into_iter()
        .map(|(a, t)| format!("{a}: {t}"))
        .collect();
    assert_eq!(
        text,
        ["0: ldi r16, 0x2a", "1: lds r0, 0x0100", "3: rjmp PC"]
    );
    assert_eq!(p.listing.len(), 3);
}

#[test]
fn same_program_same_state() {
    let src = "ldi r16, 7\nloop: lsl r16\nrol r17\nsbiw r24, 1\nbrne loop\nbreak\n";
    let mut a = cpu(src);
    let mut b = cpu(src);
    let (mut pa, mut pb) = (pins(), pins());
    run(&mut a, &mut pa, 1_000_000);
    run(&mut b, &mut pb, 1_000_000);
    assert_eq!(a.cycles(), b.cycles());
    assert_eq!(
        (0..32).map(|r| a.reg(r)).collect::<Vec<_>>(),
        (0..32).map(|r| b.reg(r)).collect::<Vec<_>>()
    );
    assert_eq!(a.cycles(), 1 + 65536 * (1 + 1 + 2 + 2) - 1 + 1);
}

#[test]
fn deeply_nested_expressions_are_an_error() {
    // The reader calls itself; this used to overflow the stack.
    for src in [
        format!(".dw {}1{}", "(".repeat(100_000), ")".repeat(100_000)),
        format!(".dw {}1", "-".repeat(100_000)),
        format!(".dw {}1{}", "low(".repeat(50_000), ")".repeat(50_000)),
    ] {
        assert!(assemble(&src).is_err());
    }
    assert_eq!(assemble(".dw ((((1 + 2)) * 3))").unwrap().words, [9]);
}
