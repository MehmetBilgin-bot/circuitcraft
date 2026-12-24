//! Timer, USART, ADC, EEPROM, watchdog and sleep tests. Every expected
//! time comes from the datasheet's formulas.

use super::asm::assemble;
use super::*;
use crate::pins::DigitalPins;
use crate::{Logic, PinDrive, PinId};

const VECTORS: &str = ".org 0\n    rjmp main\n";

fn cpu(src: &str) -> Atmega328p {
    let p = assemble(src).unwrap_or_else(|e| panic!("{e:?}"));
    Atmega328p::from_words(&p.words, 16_000_000).unwrap()
}

fn pins() -> DigitalPins {
    DigitalPins::new(5.0, 100_000)
}

/// Steps until `cycles` have passed (sleeping CPUs idle to the next
/// event), or a BREAK.
fn run_for(c: &mut Atmega328p, p: &mut DigitalPins, cycles: u64) -> bool {
    let end = c.cycles() + cycles;
    while c.cycles() < end {
        let was = c.is_sleeping();
        c.step(p).unwrap();
        p.commit(c.cycles(), c.time());
        if c.take_stop().is_some() {
            return true;
        }
        if was && c.is_sleeping() {
            c.idle(end - c.cycles().min(end), p);
            p.commit(c.cycles(), c.time());
        }
    }
    false
}

/// Cycles of the changes recorded for a pin, with the level.
fn edges(p: &DigitalPins, pin: u16) -> Vec<(u64, PinDrive)> {
    p.changes()
        .iter()
        .filter(|c| c.pin == PinId(pin))
        .map(|c| (c.cycle, c.drive))
        .collect()
}

fn intervals(e: &[(u64, PinDrive)]) -> Vec<u64> {
    e.windows(2).map(|w| w[1].0 - w[0].0).collect()
}

#[test]
fn timer0_overflow_interrupt_every_16384_cycles() {
    // Fast PWM, clk/64: an overflow every 256 · 64 cycles (1.024 ms).
    let src = format!(
        "{VECTORS}.org OVF0addr\n    sbi PINB, PINB5\n    reti\n.org 0x34\nmain:\n    sbi DDRB, DDB5\n    ldi r16, (1<<WGM01)|(1<<WGM00)\n    out TCCR0A, r16\n    ldi r16, (1<<CS01)|(1<<CS00)\n    out TCCR0B, r16\n    ldi r16, 1<<TOIE0\n    sts TIMSK0, r16\n    sei\nloop:\n    rjmp loop\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    run_for(&mut c, &mut p, 200_000);
    let e = edges(&p, 5);
    assert!(e.len() >= 12, "{e:?}");
    // The first change is DDRB (low), then one per overflow.
    let iv = intervals(&e[1..]);
    assert!(iv.iter().all(|d| *d == 16_384), "{iv:?}");
    let info = c.timer_info();
    assert_eq!(info[0].wave, timer::Wave::Fast);
    assert_eq!(info[0].divisor, 64);
}

#[test]
fn timer1_ctc_toggles_oc1a_at_1_khz() {
    // CTC, OCR1A = 999, clk/8: a toggle every 8000 cycles (1 kHz wave).
    let src = format!(
        "{VECTORS}.org 0x34\nmain:\n    sbi DDRB, DDB1\n    ldi r16, high(999)\n    sts OCR1AH, r16\n    ldi r16, low(999)\n    sts OCR1AL, r16\n    ldi r16, 1<<COM1A0\n    sts TCCR1A, r16\n    ldi r16, (1<<WGM12)|(1<<CS11)\n    sts TCCR1B, r16\nloop:\n    rjmp loop\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    run_for(&mut c, &mut p, 100_000);
    let e = edges(&p, 1);
    let iv = intervals(&e[1..]);
    assert!(iv.len() >= 10 && iv.iter().all(|d| *d == 8000), "{iv:?}");
    let pwm = c.pwm_outputs();
    assert_eq!(pwm.len(), 1);
    assert_eq!(pwm[0].pin, PinId(1));
    assert!((pwm[0].hz - 1000.0).abs() < 1e-9);
    // 16-bit read through TEMP gives the compare value back.
    assert_eq!(c.peek(0x88), 0xE7);
    assert_eq!(c.peek(0x89), 0x03);
}

#[test]
fn fast_pwm_on_oc0a_has_the_datasheet_duty() {
    // Fast PWM, clk/8, OCR0A = 63: high for 64 of 256 timer clocks.
    let src = format!(
        "{VECTORS}.org 0x34\nmain:\n    sbi DDRD, DDD6\n    ldi r16, 63\n    out OCR0A, r16\n    ldi r16, (1<<COM0A1)|(1<<WGM01)|(1<<WGM00)\n    out TCCR0A, r16\n    ldi r16, 1<<CS01\n    out TCCR0B, r16\nloop:\n    rjmp loop\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    run_for(&mut c, &mut p, 30_000);
    let e = edges(&p, 22);
    // Skip the start (DDR, then the first period); then 512 high,
    // 1536 low.
    let tail: Vec<_> = e.iter().skip(3).copied().collect();
    for w in tail.windows(2) {
        let d = w[1].0 - w[0].0;
        match w[0].1 {
            PinDrive::High => assert_eq!(d, 512, "{e:?}"),
            _ => assert_eq!(d, 1536, "{e:?}"),
        }
    }
    let pwm = c.pwm_outputs();
    assert!((pwm[0].hz - 16e6 / 2048.0).abs() < 1e-9);
    assert!((pwm[0].duty - 0.25).abs() < 1e-12);
}

#[test]
fn phase_correct_pwm_on_oc1b() {
    // Phase correct 8-bit (mode 1), clk/1, OCR1B = 64: period 2 · 255
    // cycles, high for 2 · 64.
    let src = format!(
        "{VECTORS}.org 0x34\nmain:\n    sbi DDRB, DDB2\n    ldi r16, 0\n    sts OCR1BH, r16\n    ldi r16, 64\n    sts OCR1BL, r16\n    ldi r16, (1<<COM1B1)|(1<<WGM10)\n    sts TCCR1A, r16\n    ldi r16, 1<<CS10\n    sts TCCR1B, r16\nloop:\n    rjmp loop\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    run_for(&mut c, &mut p, 6000);
    let e = edges(&p, 2);
    assert!(e.len() > 10);
    for w in e.iter().skip(3).collect::<Vec<_>>().windows(2) {
        let d = w[1].0 - w[0].0;
        let expect = if w[0].1 == PinDrive::High { 128 } else { 382 };
        // Changes land at instruction ends (rjmp takes 2 cycles).
        assert!(d.abs_diff(expect) <= 2, "{d} vs {expect}: {e:?}");
    }
    let pwm = c.pwm_outputs();
    assert!((pwm[0].duty - 64.0 / 255.0).abs() < 1e-12);
    assert!((pwm[0].hz - 16e6 / 510.0).abs() < 1e-6);
}

#[test]
fn timer2_compare_interrupt_with_its_own_prescaler() {
    // CTC, OCR2A = 249, clk/32 (a Timer2-only division): every 8000
    // cycles.
    let src = format!(
        "{VECTORS}.org OC2Aaddr\n    sbi PINB, PINB0\n    reti\n.org 0x34\nmain:\n    sbi DDRB, DDB0\n    ldi r16, 249\n    sts OCR2A, r16\n    ldi r16, 1<<WGM21\n    sts TCCR2A, r16\n    ldi r16, (1<<CS21)|(1<<CS20)\n    sts TCCR2B, r16\n    ldi r16, 1<<OCIE2A\n    sts TIMSK2, r16\n    sei\nloop:\n    rjmp loop\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    run_for(&mut c, &mut p, 100_000);
    let iv = intervals(&edges(&p, 0)[1..]);
    assert!(iv.len() >= 10 && iv.iter().all(|d| *d == 8000), "{iv:?}");
}

#[test]
fn input_capture_and_16_bit_access() {
    // Timer1 at clk/1; TCNT1 written through TEMP; a rising edge on ICP1
    // copies TCNT1 into ICR1.
    let src = format!(
        "{VECTORS}.org 0x34\nmain:\n    ldi r16, 0x12\n    sts TCNT1H, r16\n    ldi r16, 0x34\n    sts TCNT1L, r16\n    ldi r16, (1<<ICES1)|(1<<CS10)\n    sts TCCR1B, r16\nwait:\n    sbis TIFR1, ICF1\n    rjmp wait\n    lds r24, ICR1L\n    lds r25, ICR1H\n    break\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    p.set_input(PinId(0), Logic::Low);
    // Run 1000 cycles, then raise PB0.
    run_for(&mut c, &mut p, 1000);
    // After RJMP main, the STS to TCCR1B starts at cycle 9; the timer
    // counts from there.
    let started = 9;
    let edge_at = c.cycles();
    p.set_input(PinId(0), Logic::High);
    assert!(run_for(&mut c, &mut p, 1000));
    let icr = u16::from(c.reg(24)) | u16::from(c.reg(25)) << 8;
    assert_eq!(u64::from(icr), 0x1234 + edge_at - started, "{edge_at}");
}

#[test]
fn usart_sends_at_the_baud_rate_bit_by_bit() {
    // UBRR0 = 103: 16 · 104 = 1664 cycles per bit (9615 baud); 8N1 frames
    // of 10 bits.
    let src = format!(
        "{VECTORS}.org 0x34\nmain:\n    ldi r16, 103\n    sts UBRR0L, r16\n    ldi r16, 1<<TXEN0\n    sts UCSR0B, r16\n    ldi ZL, lo8(text*2)\n    ldi ZH, hi8(text*2)\nnext:\n    lpm r17, Z+\n    tst r17\n    breq done\nwait:\n    lds r16, UCSR0A\n    sbrs r16, UDRE0\n    rjmp wait\n    sts UDR0, r17\n    rjmp next\ndone:\n    lds r16, UCSR0A\n    sbrs r16, TXC0\n    rjmp done\n    break\ntext:\n    .db \"Hi\", 0\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    assert!(run_for(&mut c, &mut p, 100_000));
    let sent = c.serial_sent();
    assert_eq!(
        sent.iter().map(|(_, b)| *b).collect::<Vec<_>>(),
        b"Hi".to_vec()
    );
    // Back to back: the second frame ends one frame after the first.
    assert_eq!(sent[1].0 - sent[0].0, 16_640);
    assert!((c.serial_baud() - 16e6 / 1664.0).abs() < 1e-9);
    // TXD: idle high, then 'H' = 0x48 LSB first: start 0, 0 0 0 1 0 0 1
    // 0, stop 1.
    let e = edges(&p, 17);
    assert_eq!(e[0].1, PinDrive::High);
    let start = e[1].0;
    assert_eq!(e[1].1, PinDrive::Low);
    let b = 1664;
    let expect = [
        (0, PinDrive::Low),
        (4 * b, PinDrive::High),
        (5 * b, PinDrive::Low),
        (7 * b, PinDrive::High),
        (8 * b, PinDrive::Low),
        (9 * b, PinDrive::High),
    ];
    for ((t, d), (et, ed)) in e[1..7].iter().zip(expect) {
        // Pin changes land at the end of an instruction.
        assert!((t - start).abs_diff(et) <= 3 && *d == ed, "{e:?}");
    }
}

#[test]
fn usart_receives_with_an_interrupt_and_echoes() {
    // Double speed, UBRR0 = 16: 8 · 17 = 136 cycles per bit (≈ 115200
    // baud). Each byte received comes back plus one.
    let src = format!(
        "{VECTORS}.org URXCaddr\n    lds r16, UDR0\n    inc r16\n    sts UDR0, r16\n    reti\n.org 0x34\nmain:\n    ldi r16, 1<<U2X0\n    sts UCSR0A, r16\n    ldi r16, 16\n    sts UBRR0L, r16\n    ldi r16, (1<<RXCIE0)|(1<<RXEN0)|(1<<TXEN0)\n    sts UCSR0B, r16\n    sei\nloop:\n    sleep\n    rjmp loop\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    c.serial_receive(b"HAL").unwrap();
    run_for(&mut c, &mut p, 20_000);
    let sent: Vec<u8> = c.serial_sent().iter().map(|(_, b)| *b).collect();
    assert_eq!(sent, b"IBM".to_vec());
    assert_eq!(c.serial_waiting(), 0);
    // The first byte arrives one frame (1360 cycles) after the receiver
    // is enabled, and is echoed one frame later.
    let first = c.serial_sent()[0].0;
    assert!((2720..2720 + 40).contains(&first), "{first}");
}

#[test]
fn adc_converts_with_the_datasheet_formula_and_timing() {
    // AVCC reference, ADC0, clk/128: the first conversion takes 25 ADC
    // clocks (3200 cycles) after the next ADC clock edge.
    let src = format!(
        "{VECTORS}.org 0x34\nmain:\n    ldi r16, 1<<REFS0\n    sts ADMUX, r16\n    ldi r16, (1<<ADEN)|(1<<ADSC)|(1<<ADPS2)|(1<<ADPS1)|(1<<ADPS0)\n    sts ADCSRA, r16\nwait:\n    lds r16, ADCSRA\n    sbrc r16, ADSC\n    rjmp wait\n    lds r24, ADCL\n    lds r25, ADCH\n    ldi r16, (1<<REFS1)|(1<<REFS0)|(1<<ADLAR)|1\n    sts ADMUX, r16\n    ldi r16, (1<<ADEN)|(1<<ADSC)|(1<<ADPS2)|(1<<ADPS1)|(1<<ADPS0)\n    sts ADCSRA, r16\nwait2:\n    lds r16, ADCSRA\n    sbrc r16, ADSC\n    rjmp wait2\n    lds r22, ADCL\n    lds r23, ADCH\n    break\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    p.set_voltage(PinId(8), 2.5);
    p.set_voltage(PinId(9), 0.5);
    assert!(run_for(&mut c, &mut p, 100_000));
    // 2.5 V of 5 V: 512.
    assert_eq!(u16::from(c.reg(24)) | u16::from(c.reg(25)) << 8, 512);
    // 0.5 V of 1.1 V, left adjusted: floor(0.5 · 1024 / 1.1) = 465.
    let left = u16::from(c.reg(22)) | u16::from(c.reg(23)) << 8;
    assert_eq!(left >> 6, 465);
    // Two conversions of 13 ADC clocks after the 25-clock first one.
    assert!(
        (3200 + 13 * 128..3200 + 13 * 128 + 2 * 128 + 40).contains(&c.cycles()),
        "{}",
        c.cycles()
    );
}

#[test]
fn adc_free_running_and_timer_triggered() {
    // Free running at clk/2: a conversion every 13 · 2 cycles; the ISR
    // counts them.
    let src = format!(
        "{VECTORS}.org ADCCaddr\n    inc r20\n    reti\n.org 0x34\nmain:\n    ldi r16, (1<<REFS0)|0x0E\n    sts ADMUX, r16\n    ldi r16, (1<<ADEN)|(1<<ADSC)|(1<<ADATE)|(1<<ADIE)\n    sts ADCSRA, r16\n    sei\nloop:\n    rjmp loop\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    run_for(&mut c, &mut p, 50 + 25 * 2 + 13 * 2 * 10);
    assert!((10..=13).contains(&c.reg(20)), "{}", c.reg(20));
    // The bandgap channel: 1.1 V of 5 V.
    assert_eq!(c.adc_result(), (1.1 * 1024.0 / 5.0) as u16);

    // Timer0 overflow triggers: one conversion per overflow.
    let src = format!(
        "{VECTORS}.org ADCCaddr\n    inc r20\n    reti\n.org OVF0addr\n    reti\n.org 0x34\nmain:\n    ldi r16, 1<<REFS0\n    sts ADMUX, r16\n    ldi r16, 4\n    sts ADCSRB, r16\n    ldi r16, (1<<ADEN)|(1<<ADATE)|(1<<ADIE)|(1<<ADPS2)\n    sts ADCSRA, r16\n    ldi r16, 1<<TOIE0\n    sts TIMSK0, r16\n    ldi r16, 1<<CS00\n    out TCCR0B, r16\n    sei\nloop:\n    rjmp loop\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    p.set_voltage(PinId(8), 5.0);
    run_for(&mut c, &mut p, 256 * 11 + 100);
    // Ten overflows; the first conversion after enabling takes 25 ADC
    // clocks (400 cycles), so the second overflow comes during it and is
    // ignored.
    assert_eq!(c.reg(20), 9);
    assert_eq!(c.adc_result(), 1023);
}

#[test]
fn eeprom_write_sequence_timing_and_persistence() {
    let src = format!(
        "{VECTORS}.org 0x34\nmain:\n    ldi r16, 0x10\n    out EEARL, r16\n    ldi r16, 0x5A\n    out EEDR, r16\n    sbi EECR, EEPE\n    sbi EECR, EEMPE\n    sbi EECR, EEPE\nbusy:\n    sbic EECR, EEPE\n    rjmp busy\n    ldi r16, 0x11\n    out EEARL, r16\n    sbi EECR, EERE\n    in r21, EEDR\n    ldi r16, 0x10\n    out EEARL, r16\n    sbi EECR, EERE\n    in r20, EEDR\n    break\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    assert!(run_for(&mut c, &mut p, 100_000));
    assert_eq!(c.reg(20), 0x5A);
    assert_eq!(c.reg(21), 0xFF);
    assert_eq!(c.eeprom()[0x10], 0x5A);
    // 3.4 ms of programming at 16 MHz.
    assert!(c.cycles() > 54_400 && c.cycles() < 54_500, "{}", c.cycles());
    c.reset();
    assert_eq!(c.eeprom()[0x10], 0x5A);
}

#[test]
fn watchdog_interrupt_wakes_from_power_down() {
    // Interrupt mode, 16 ms (2048 cycles of 128 kHz = 256 000 CPU
    // cycles); the CPU sleeps in power-down, where Timer0 stops.
    let src = format!(
        "{VECTORS}.org WDTaddr\n    inc r20\n    reti\n.org 0x34\nmain:\n    ldi r16, (1<<WDCE)|(1<<WDE)\n    sts WDTCSR, r16\n    ldi r16, 1<<WDIE\n    sts WDTCSR, r16\n    ldi r16, 1<<CS00\n    out TCCR0B, r16\n    ldi r16, (1<<SM1)|(1<<SE)\n    out SMCR, r16\n    sei\nloop:\n    sleep\n    rjmp loop\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    run_for(&mut c, &mut p, 3 * 256_000 + 50_000);
    assert_eq!(c.reg(20), 3);
    assert_eq!(c.sleep_mode(), 2);
    assert_eq!(c.resets(), 0);
}

#[test]
fn watchdog_reset_restarts_the_program_with_wdrf() {
    let src = format!(
        "{VECTORS}.org 0x34\nmain:\n    in r17, MCUSR\n    sbrc r17, WDRF\n    rjmp again\n    ldi r16, 1<<WDE\n    sts WDTCSR, r16\nloop:\n    rjmp loop\nagain:\n    break\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    assert!(run_for(&mut c, &mut p, 300_000));
    assert_eq!(c.resets(), 1);
    assert!((256_000..256_100).contains(&c.cycles()), "{}", c.cycles());

    // WDR keeps it from resetting.
    let src = format!(
        "{VECTORS}.org 0x34\nmain:\n    ldi r16, 1<<WDE\n    sts WDTCSR, r16\nloop:\n    wdr\n    rjmp loop\n"
    );
    let mut c = cpu(&src);
    run_for(&mut c, &mut p, 1_000_000);
    assert_eq!(c.resets(), 0);
}

#[test]
fn power_down_level_interrupt_and_frozen_timers() {
    // Power-down with Timer0 running: nothing wakes the CPU but INT0's
    // low level, after the 16K-cycle start-up.
    let src = format!(
        "{VECTORS}.org INT0addr\n    inc r20\n    cbi EIMSK, INT0\n    reti\n.org OVF0addr\n    reti\n.org 0x34\nmain:\n    sbi PORTD, PD2\n    sbi EIMSK, INT0\n    ldi r16, 1<<TOIE0\n    sts TIMSK0, r16\n    ldi r16, 1<<CS00\n    out TCCR0B, r16\n    ldi r16, (1<<SM1)|(1<<SE)\n    out SMCR, r16\n    sei\n    sleep\n    break\n"
    );
    let mut c = cpu(&src);
    let mut p = pins();
    run_for(&mut c, &mut p, 1000);
    let tcnt = c.peek(0x46);
    let slept = c.cycles();
    // Sleeping 10 M cycles does nothing.
    let n = c.idle(10_000_000, &mut p);
    assert_eq!(n, 10_000_000);
    assert_eq!(c.peek(0x46), tcnt);
    assert!(c.is_sleeping());
    p.set_input(PinId(18), Logic::Low);
    assert!(run_for(&mut c, &mut p, 20_000));
    assert_eq!(c.reg(20), 1);
    assert!(c.cycles() >= slept + 10_000_000 + 16_384);
}

/// Uses every peripheral at once and stores what it reads in SRAM.
const BUSY: &str = "
        .org 0
        rjmp main
        .org INT0addr
        rjmp ext
        .org WDTaddr
        rjmp dog
        .org OC2Aaddr
        rjmp t2
        .org OC1Aaddr
        rjmp t1
        .org OVF0addr
        rjmp t0
        .org ADCCaddr
        rjmp conv
        .org 0x34
main:   ldi r16, 0xff
        out DDRB, r16
        ldi r16, 0x60
        out DDRD, r16
        ldi r16, 0x04
        out PORTD, r16
        ldi r16, 1
        sts EICRA, r16
        out EIMSK, r16
        ldi r16, 40
        out OCR0A, r16
        ldi r16, 200
        out OCR0B, r16
        ldi r16, (1<<COM0A1)|(1<<COM0B1)|(1<<WGM01)|(1<<WGM00)
        out TCCR0A, r16
        ldi r16, 1<<CS00
        out TCCR0B, r16
        ldi r16, 1<<TOIE0
        sts TIMSK0, r16
        ldi r16, 2
        sts OCR1AH, r16
        ldi r16, 77
        sts OCR1AL, r16
        ldi r16, (1<<COM1A0)
        sts TCCR1A, r16
        ldi r16, (1<<WGM12)|(1<<CS11)
        sts TCCR1B, r16
        ldi r16, 1<<OCIE1A
        sts TIMSK1, r16
        ldi r16, 99
        sts OCR2A, r16
        ldi r16, (1<<COM2A1)|(1<<WGM20)
        sts TCCR2A, r16
        ldi r16, 1<<CS21
        sts TCCR2B, r16
        ldi r16, 1<<OCIE2A
        sts TIMSK2, r16
        ldi r16, 3
        sts UBRR0L, r16
        ldi r16, (1<<TXEN0)|(1<<RXEN0)
        sts UCSR0B, r16
        ldi r16, 1<<REFS0
        sts ADMUX, r16
        ldi r16, 4
        sts ADCSRB, r16
        ldi r16, (1<<ADEN)|(1<<ADATE)|(1<<ADIE)|(1<<ADPS2)
        sts ADCSRA, r16
        wdr
        ldi r16, (1<<WDCE)|(1<<WDE)
        ldi r17, 1<<WDIE
        sts WDTCSR, r16
        sts WDTCSR, r17
        ldi r26, 0
        ldi r27, 2
        ldi r28, 0
        sei
loop:   in r16, TCNT0
        rcall keep
        lds r16, TCNT1L
        rcall keep
        lds r16, TCNT1H
        rcall keep
        lds r16, TCNT2
        rcall keep
        in r16, TIFR0
        rcall keep
        lds r16, UCSR0A
        rcall keep
        sbrc r16, UDRE0
        sts UDR0, r28
        sbrs r16, RXC0
        rjmp ee
        lds r16, UDR0
        rcall keep
ee:     in r16, EECR
        rcall keep
        sbrc r16, EEPE
        rjmp loop
        inc r28
        out EEARL, r28
        out EEDR, r28
        cli
        sbi EECR, EEMPE
        sbi EECR, EEPE
        sei
        in r16, EECR
        rcall keep
        ldi r16, 1<<SE
        out SMCR, r16
        sleep
        rjmp loop
keep:   st X+, r16
        cpi r27, 6
        brlo k1
        ldi r27, 2
k1:     ret
ext:    push r16
        in r16, SREG
        inc r10
        out SREG, r16
        pop r16
        reti
dog:    inc r11
        reti
t0:     inc r12
        reti
t1:     inc r13
        reti
t2:     inc r14
        reti
conv:   lds r9, ADCL
        lds r8, ADCH
        reti
";

#[test]
fn lazy_steps_behave_like_full_steps() {
    let words = super::asm::assemble(BUSY).unwrap().words;
    let run = |lazy: bool| {
        let mut cpu = Atmega328p::from_words(&words, 16_000_000).unwrap();
        let mut pins = DigitalPins::new(5.0, 1_000_000);
        let mut trace = Vec::new();
        cpu.serial_receive(b"hello").unwrap();
        let mut k = 0u64;
        while cpu.cycles() < 1_200_000 {
            // A button that bounces between the instructions, and a
            // slowly rising voltage.
            k += 1;
            if k.is_multiple_of(3571) {
                let level = if k.is_multiple_of(2) {
                    Logic::Low
                } else {
                    Logic::High
                };
                pins.set_input(PinId(18), level);
                pins.set_voltage(PinId(8), k as f64 * 1e-5);
            }
            if lazy {
                cpu.step_lazy(&mut pins).unwrap();
            } else {
                cpu.step(&mut pins).unwrap();
            }
            pins.commit(cpu.cycles(), cpu.time());
            if k.is_multiple_of(997) {
                trace.push((cpu.cycles(), cpu.pc(), cpu.sreg(), cpu.sp()));
            }
        }
        cpu.settle(&mut pins);
        let data: Vec<u8> = (0..DATA_BYTES as u16).map(|a| cpu.peek(a)).collect();
        let sent = cpu.serial_sent().to_vec();
        (trace, data, sent, pins.changes().to_vec())
    };
    let (full, lazy) = (run(false), run(true));
    // Every interrupt ran.
    for (r, count) in full.1.iter().enumerate().take(15).skip(10) {
        assert!(*count > 0, "r{r}");
    }
    assert!(full.2.len() > 100 && full.3.len() > 1000);
    assert_eq!(full.0, lazy.0);
    assert_eq!(full.1, lazy.1);
    assert_eq!(full.2, lazy.2);
    assert!(full.3 == lazy.3);
}
