//! Timers, USARTs and ADCs, through programs. Expected times come from the
//! manual's formulas.

use super::*;
use crate::bridge::Thresholds;
use crate::cortex_m::asm::assemble;
use crate::pins::DigitalPins;

/// Assembles a program; `<irq>_handler:` labels go into the vector table.
fn chip(src: &str) -> Stm32f103 {
    let mut table = String::from(".word _estack, main+1");
    for k in 2..16 + io::IRQS.len() {
        let name = k.checked_sub(16).map_or("", |i| io::IRQS[i]).to_lowercase();
        let label = format!("{name}_handler");
        if src.lines().any(|l| l.trim() == format!("{label}:")) {
            table += &format!(", {label}");
        } else {
            table += ", 0";
        }
    }
    let src = format!("{table}\n{src}");
    let p = assemble(&src, &io::TARGET).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
    Stm32f103::new(&p.image).unwrap()
}

/// `REGISTER = value` lines as instructions; others as they are.
fn code(lines: &str) -> String {
    let mut out = String::new();
    for l in lines.lines() {
        match l.split_once(" = ") {
            Some((reg, v)) => out += &format!(" ldr r0, ={reg}\n ldr r1, ={v}\n str r1, [r0]\n"),
            None => out += &format!("{l}\n"),
        }
    }
    out
}

/// Every peripheral clock on, then the lines of [`code`].
fn with_clocks(lines: &str) -> String {
    code(&format!(
        "main:\nRCC_APB2ENR = 0x5E7D\nRCC_APB1ENR = 0x60007\n{lines}"
    ))
}

const FOREVER: &str = "\nforever: wfi\n b forever\n";

fn pins() -> DigitalPins {
    DigitalPins::new(3.3, 100_000).with_thresholds(Thresholds::stm32(3.3))
}

fn step(c: &mut Stm32f103, p: &mut DigitalPins) {
    step_to(c, p, u64::MAX);
}

/// One instruction, or asleep to the next event, but not past `end`.
fn step_to(c: &mut Stm32f103, p: &mut DigitalPins, end: u64) {
    let asleep = c.is_sleeping();
    c.step(p).unwrap_or_else(|e| panic!("{e}"));
    p.commit(c.cycles(), c.time());
    if asleep && c.is_sleeping() {
        c.idle(end.saturating_sub(c.cycles()).min(1 << 40), p);
        p.commit(c.cycles(), c.time());
    }
}

fn run_until(c: &mut Stm32f103, p: &mut DigitalPins, cycle: u64) {
    while c.cycles() < cycle {
        step_to(c, p, cycle);
    }
}

/// Runs to a breakpoint; returns r0 to r7.
fn result(c: &mut Stm32f103, p: &mut DigitalPins) -> [u32; 8] {
    for _ in 0..500_000 {
        step(c, p);
        if c.take_break() {
            return std::array::from_fn(|k| c.core().register(k as u8));
        }
    }
    panic!("no breakpoint, pc {:#010x}", c.core().pc());
}

fn error(src: &str) -> String {
    let (mut c, mut p) = (chip(src), pins());
    for _ in 0..100_000 {
        if let Err(e) = c.step(&mut p) {
            return e.to_string();
        }
        c.idle(1 << 30, &mut p);
    }
    panic!("no error");
}

fn pin(name: &str) -> PinId {
    io::pin_by_name(name).unwrap()
}

/// Cycles at which a pin changed between low and high.
fn edges(p: &DigitalPins, name: &str) -> Vec<(u64, bool)> {
    p.changes()
        .iter()
        .filter(|c| c.pin == pin(name))
        .filter_map(|c| match c.drive {
            PinDrive::High => Some((c.cycle, true)),
            PinDrive::Low => Some((c.cycle, false)),
            _ => None,
        })
        .collect()
}

/// The lengths of the high and low times of a pin, without the first and
/// the last.
fn times(p: &DigitalPins, name: &str, high: bool) -> Vec<u64> {
    let e = edges(p, name);
    e.windows(2)
        .skip(1)
        .filter(|w| w[0].1 == high && w[1].1 != high)
        .map(|w| w[1].0 - w[0].0)
        .collect()
}

#[track_caller]
fn all(times: &[u64], want: u64, at_least: usize) {
    assert!(times.len() >= at_least, "{times:?}");
    assert!(times.iter().all(|t| *t == want), "{want}: {times:?}");
}

const PA6_OUT: &str = "GPIOA_CRL = 0x4B444444\n";

// --- timers ----------------------------------------------------------------

#[test]
fn an_update_interrupts_at_the_right_time() {
    // 8 MHz / 8000 / 500 = 2 Hz.
    let src = with_clocks(
        "GPIOC_CRH = 0x44244444\nTIM2_PSC = 7999\nTIM2_ARR = 499\nTIM2_CR1 = TIM_CR1_URS\n\
         TIM2_EGR = TIM_EGR_UG\nTIM2_DIER = TIM_DIER_UIE\nNVIC_ISER0 = 1 << TIM2_IRQn\n\
         TIM2_CR1 = TIM_CR1_CEN | TIM_CR1_URS",
    ) + FOREVER
        + ".thumb_func\ntim2_handler:\n ldr r0, =TIM2_SR\n movs r1, #0\n str r1, [r0]\n \
           ldr r0, =GPIOC_ODR\n ldr r1, [r0]\n eor r1, #1 << 13\n str r1, [r0]\n bx lr\n";
    let (mut c, mut p) = (chip(&src), pins());
    let mut steps = 0;
    while c.cycles() < 21_000_000 {
        step(&mut c, &mut p);
        steps += 1;
    }
    assert!(steps < 1000, "{steps}");
    let e = edges(&p, "PC13");
    let gaps: Vec<u64> = e.windows(2).skip(1).map(|w| w[1].0 - w[0].0).collect();
    all(&gaps, 4_000_000, 3);
    let t = &c.timers()[1];
    assert_eq!((t.name.as_str(), t.clock_hz), ("TIM2", 8_000_000));
    assert_eq!((t.info.prescaler, t.info.top), (8000, 499));
}

#[test]
fn the_prescaler_waits_for_an_update() {
    // Without UG the first period runs with the old prescaler (1).
    let read = |ug: &str| {
        let src = with_clocks(&format!(
            "TIM2_PSC = 99\nTIM2_ARR = 9\n{ug}TIM2_SR = 0\nTIM2_CR1 = 1"
        ));
        let src = src
            + " ldr r0, =TIM2_SR\n ldr r2, =DWT_CYCCNT\n ldr r3, =DEMCR\n ldr r4, =1 << 24\n \
               str r4, [r3]\n ldr r3, =DWT_CTRL\n movs r4, #1\n str r4, [r3]\n ldr r6, [r2]\n\
               1: ldr r1, [r0]\n tst r1, #1\n beq 1b\n ldr r7, [r2]\n subs r7, r6\n bkpt\n";
        result(&mut chip(&src), &mut pins())[7]
    };
    assert!(read("") < 40);
    assert!((940..1010).contains(&read("TIM2_EGR = 1\n")));
}

#[test]
fn pwm_has_the_set_frequency_and_duty() {
    // Edge-aligned, up: 250 of 1000 clocks high.
    let base = "TIM3_ARR = 999\nTIM3_CCR1 = 250\n";
    let go = |settings: &str| {
        let src = with_clocks(&format!("{PA6_OUT}{base}{settings}")) + FOREVER;
        let (mut c, mut p) = (chip(&src), pins());
        run_until(&mut c, &mut p, 12_000);
        let w = c.waves();
        assert_eq!(w.len(), 1);
        assert_eq!(
            (w[0].signal.as_str(), w[0].pin),
            ("TIM3_CH1", Some(pin("PA6")))
        );
        assert_eq!(w[0].blocked, None);
        let (high, low) = (times(&p, "PA6", true), times(&p, "PA6", false));
        all(&high, high[0], 4);
        all(&low, low[0], 4);
        let period = (high[0] + low[0]) as f64;
        assert!((8e6 / period - w[0].hz).abs() < 1e-6, "{w:?}");
        assert!((high[0] as f64 / period - w[0].duty).abs() < 1e-9, "{w:?}");
        (high[0], low[0])
    };
    assert_eq!(
        go("TIM3_CCMR1 = 0x68\nTIM3_CCER = 1\nTIM3_EGR = 1\nTIM3_CR1 = 1"),
        (250, 750)
    );
    // Mode 2, and inverted: the other way round, and twice that.
    assert_eq!(
        go("TIM3_CCMR1 = 0x70\nTIM3_CCER = 1\nTIM3_CR1 = 1"),
        (750, 250)
    );
    assert_eq!(
        go("TIM3_CCMR1 = 0x70\nTIM3_CCER = 3\nTIM3_CR1 = 1"),
        (250, 750)
    );
    // Down: high while the count is 250 or less.
    assert_eq!(
        go("TIM3_CCMR1 = 0x60\nTIM3_CCER = 1\nTIM3_CR1 = 0x11"),
        (251, 749)
    );
    // Center-aligned: twice the value of 2 x 999.
    assert_eq!(
        go("TIM3_CCMR1 = 0x60\nTIM3_CCER = 1\nTIM3_CR1 = 0x61"),
        (500, 1498)
    );
    // Toggled at each match.
    assert_eq!(
        go("TIM3_CCMR1 = 0x30\nTIM3_CCER = 1\nTIM3_CR1 = 1"),
        (1000, 1000)
    );
}

#[test]
fn a_pwm_at_its_ends_does_not_move() {
    for (ccr, high) in [(0, false), (1000, true), (0xFFFF, true)] {
        for cr1 in ["1", "0x61"] {
            let src = with_clocks(&format!(
                "{PA6_OUT}TIM3_ARR = 999\nTIM3_CCR1 = {ccr}\nTIM3_CCMR1 = 0x68\nTIM3_EGR = 1\n\
                 TIM3_CCER = 1\nTIM3_CR1 = {cr1}"
            )) + FOREVER;
            let (mut c, mut p) = (chip(&src), pins());
            run_until(&mut c, &mut p, 9_000);
            assert_eq!(edges(&p, "PA6").len(), 1, "{ccr} {cr1}");
            assert_eq!(edges(&p, "PA6")[0].1, high);
        }
    }
}

#[test]
fn a_preloaded_duty_changes_with_the_next_period() {
    let go = |ccmr: &str| {
        let src = with_clocks(&format!(
            "{PA6_OUT}TIM3_ARR = 999\nTIM3_CCR1 = 500\nTIM3_CCMR1 = {ccmr}\nTIM3_CCER = 1\n\
             TIM3_EGR = 1\nTIM3_CR1 = 1\n ldr r2, =TIM3_CNT\n1: ldr r3, [r2]\n cmp r3, #100\n \
             blo 1b\nTIM3_CCR1 = 200"
        )) + FOREVER;
        let (mut c, mut p) = (chip(&src), pins());
        run_until(&mut c, &mut p, 5_000);
        let e = edges(&p, "PA6");
        (e[1].0 - e[0].0, times(&p, "PA6", true))
    };
    let (first, rest) = go("0x68");
    // The first rise comes with CCER, before the counter runs.
    assert!((500..520).contains(&first), "{first}");
    all(&rest, 200, 2);
    assert!(go("0x60").0 < 230);
}

#[test]
fn timers_on_a_divided_bus_get_twice_its_clock() {
    let clock = "FLASH_ACR = 0x12\nRCC_CR = 0x10083\n1: ldr r1, [r0]\n tst r1, #1 << 17\n beq 1b\n\
        RCC_CFGR = 0x1D0400\nRCC_CR = 0x1010083\n1: ldr r1, [r0]\n tst r1, #1 << 25\n beq 1b\n\
        RCC_CFGR = 0x1D0402\n1: ldr r1, [r0]\n and r1, #12\n cmp r1, #8\n bne 1b\n";
    let src = with_clocks(&format!(
        "{clock}{PA6_OUT}TIM3_ARR = 71\nTIM3_CCR1 = 36\nTIM3_CCMR1 = 0x60\nTIM3_CCER = 1\n\
         TIM3_CR1 = 1"
    )) + FOREVER;
    let (mut c, mut p) = (chip(&src), pins());
    while c.waves().is_empty() {
        step(&mut c, &mut p);
    }
    let end = c.cycles() + 2_000;
    run_until(&mut c, &mut p, end);
    assert_eq!(c.waves()[0].hz, 1e6);
    all(&times(&p, "PA6", true)[1..], 36, 10);
    all(&times(&p, "PA6", false)[1..], 36, 10);
}

/// TIM1 channel 1 and 1N on PA8 and PB13: 400 of 1000 clocks.
const PAIR: &str = "GPIOA_CRH = 0x4444444B\nGPIOB_CRH = 0x44B44444\nTIM1_ARR = 999\n\
    TIM1_CCR1 = 400\nTIM1_CCMR1 = 0x60\n";

#[test]
fn a_pair_of_outputs_keeps_a_dead_time() {
    let src = with_clocks(&format!(
        "{PAIR}TIM1_CCER = 5\nTIM1_BDTR = TIM_BDTR_MOE | 40\nTIM1_CR1 = 1"
    )) + FOREVER;
    let (mut c, mut p) = (chip(&src), pins());
    run_until(&mut c, &mut p, 6_000);
    all(&times(&p, "PA8", true), 360, 3);
    all(&times(&p, "PB13", true), 560, 3);
    // Neither is on for 40 clocks after each edge of the reference.
    let (a, b) = (edges(&p, "PA8"), edges(&p, "PB13"));
    for (at, rose) in &a[3..] {
        let near = b.iter().filter(|e| e.1 != *rose);
        let gap = near.map(|e| e.0.abs_diff(*at)).min().unwrap();
        assert_eq!(gap, 40, "{a:?} {b:?}");
    }
    let w = c.waves();
    assert_eq!((w[0].duty, w[1].duty), (0.4, 0.6));
    assert_eq!(w[1].signal, "TIM1_CH1N");
    // The longer steps of DTG: (32 + 8) x 8.
    let src = src.replace("| 40", "| 0xC8");
    let (mut c, mut p) = (chip(&src), pins());
    run_until(&mut c, &mut p, 6_000);
    all(&times(&p, "PA8", true), 80, 3);
}

#[test]
fn tim1_drives_nothing_without_its_main_output() {
    let go = |more: &str| {
        let src = with_clocks(&format!("{PAIR}{more}TIM1_CR1 = 1")) + FOREVER;
        let (mut c, mut p) = (chip(&src), pins());
        run_until(&mut c, &mut p, 3_000);
        (c, p)
    };
    let (c, p) = go("TIM1_CCER = 1\n");
    assert_eq!(edges(&p, "PA8").len(), 0);
    assert_eq!(c.waves()[0].blocked, Some(Blocked::MainOutput));
    // OSSI puts the idle levels on the pins.
    let (c, _) = go("TIM1_CR2 = TIM_CR2_OIS1N\nTIM1_BDTR = TIM_BDTR_OSSI\nTIM1_CCER = 5\n");
    assert_eq!(c.drive(pin("PA8")), PinDrive::Low);
    assert_eq!(c.drive(pin("PB13")), PinDrive::High);
    // 1N alone follows the reference as it is.
    let (_, p) = go("TIM1_BDTR = TIM_BDTR_MOE\nTIM1_CCER = 4\n");
    assert_eq!(times(&p, "PB13", true)[0], 400);
    assert_eq!(edges(&p, "PA8").len(), 0);
}

#[test]
fn the_break_input_turns_the_outputs_off() {
    let src = with_clocks(&format!(
        "{PAIR}TIM1_CCER = 1\nTIM1_BDTR = TIM_BDTR_MOE | TIM_BDTR_BKE | TIM_BDTR_BKP | TIM_BDTR_OSSI\n\
         TIM1_DIER = TIM_DIER_BIE\nNVIC_ISER0 = 1 << TIM1_BRK_IRQn\n movs r7, #0\nTIM1_CR1 = 1"
    )) + FOREVER
        + ".thumb_func\ntim1_brk_handler:\n adds r7, #1\n ldr r0, =TIM1_DIER\n movs r1, #0\n \
           str r1, [r0]\n ldr r6, =TIM1_BDTR\n ldr r6, [r6]\n bx lr\n";
    let (mut c, mut p) = (chip(&src), pins());
    p.set_input(pin("PB12"), Logic::Low);
    run_until(&mut c, &mut p, 3_100);
    assert_eq!(c.drive(pin("PA8")), PinDrive::High);
    p.set_input(pin("PB12"), Logic::High);
    run_until(&mut c, &mut p, 3_150);
    assert_eq!(c.drive(pin("PA8")), PinDrive::Low);
    assert_eq!(c.core().register(7), 1);
    assert_eq!(c.core().register(6) >> 15, 0);
}

/// A square wave from outside on a pin.
fn wave(c: &mut Stm32f103, p: &mut DigitalPins, name: &str, high: u64, low: u64, n: usize) {
    for _ in 0..n {
        for (level, len) in [(Logic::High, high), (Logic::Low, low)] {
            p.set_input(pin(name), level);
            let end = c.cycles() + len;
            while c.cycles() < end {
                c.step(p).unwrap();
                let left = end.saturating_sub(c.cycles());
                c.idle(left, p);
            }
        }
    }
}

#[test]
fn pwm_input_measures_period_and_high_time() {
    // TI1 resets the counter; channel 1 takes the period, 2 the high time.
    let src = with_clocks("TIM4_CCMR1 = 0x0201\nTIM4_CCER = 0x31\nTIM4_SMCR = 0x54\nTIM4_CR1 = 1")
        + FOREVER;
    let (mut c, mut p) = (chip(&src), pins());
    p.set_input(pin("PB6"), Logic::Low);
    run_until(&mut c, &mut p, 200);
    wave(&mut c, &mut p, "PB6", 700, 1300, 3);
    let now = c.cycles();
    let mut read = |a: u32| c.chip.register(a, now, &mut p).unwrap();
    assert_eq!(read(0x4000_0834), 2000);
    assert_eq!(read(0x4000_0838), 700);
    // Not read in between: overcapture; reading cleared CC1IF.
    let sr = read(0x4000_0810);
    assert_eq!((sr >> 1 & 3, sr >> 9 & 3), (0, 3), "{sr:#x}");
}

#[test]
fn a_filter_swallows_short_pulses() {
    // IC1F = 3: eight samples at the timer clock.
    let src = with_clocks("TIM4_CCMR1 = 0x31\nTIM4_CCER = 1\nTIM4_CR1 = 1") + FOREVER;
    let (mut c, mut p) = (chip(&src), pins());
    p.set_input(pin("PB6"), Logic::Low);
    run_until(&mut c, &mut p, 200);
    let flags = |c: &mut Stm32f103, p: &mut DigitalPins| {
        let now = c.cycles();
        c.chip.register(0x4000_0810, now, p).unwrap() & 2
    };
    wave(&mut c, &mut p, "PB6", 6, 50, 3);
    assert_eq!(flags(&mut c, &mut p), 0);
    wave(&mut c, &mut p, "PB6", 10, 50, 1);
    assert_eq!(flags(&mut c, &mut p), 2);
}

#[test]
fn an_encoder_counts_both_ways() {
    let src = with_clocks("TIM3_SMCR = 3\nTIM3_ARR = 99\nTIM3_CR1 = 1") + FOREVER;
    let (mut c, mut p) = (chip(&src), pins());
    for name in ["PA6", "PA7"] {
        p.set_input(pin(name), Logic::Low);
    }
    run_until(&mut c, &mut p, 200);
    let mut turn = |quarters: i32| {
        let mut phase = 0i32;
        for _ in 0..quarters.abs() {
            phase += quarters.signum();
            // Channel 1 leads when it turns forward.
            for (name, levels) in [("PA6", [0, 1, 1, 0]), ("PA7", [0, 0, 1, 1])] {
                let on = levels[phase.rem_euclid(4) as usize] == 1;
                p.set_input(pin(name), if on { Logic::High } else { Logic::Low });
            }
            let end = c.cycles() + 100;
            while c.cycles() < end {
                c.step(&mut p).unwrap();
            }
        }
        c.timers()[2].info
    };
    assert_eq!(turn(12).counter, 12);
    let i = turn(-16);
    // Past zero to the auto-reload value.
    assert_eq!((i.counter, i.count), (96, timer::Count::Encoder));
}

#[test]
fn one_timer_clocks_starts_and_gates_another() {
    // TIM2 updates every 100 clocks and clocks TIM3 (ITR1).
    let read = |src: &str, cycle: u64| {
        let (mut c, mut p) = (chip(&(with_clocks(src) + FOREVER)), pins());
        run_until(&mut c, &mut p, cycle);
        c.timers()[2].info
    };
    let master = "TIM2_ARR = 99\nTIM2_CR2 = 0x20\n";
    let i = read(
        &format!("{master}TIM3_SMCR = 0x17\nTIM3_CR1 = 1\nTIM2_CR1 = 1"),
        2_500,
    );
    assert!((23..=24).contains(&i.counter), "{i:?}");
    assert_eq!(i.count, timer::Count::External);
    // Its first update starts TIM3.
    let i = read(&format!("{master}TIM3_SMCR = 0x16\nTIM2_CR1 = 1"), 1_000);
    assert!(i.enabled && (700..900).contains(&i.counter), "{i:?}");
    // TIM3 counts only while channel 1 of TIM2 is on: 30 of 100 clocks.
    let gate = "TIM2_ARR = 99\nTIM2_CCR1 = 30\nTIM2_CCMR1 = 0x60\nTIM2_CR2 = 0x40\n\
                TIM3_SMCR = 0x15\nTIM3_CR1 = 1\nTIM2_CR1 = 1";
    // Channel 1 is on before TIM2 runs, so whole periods are compared.
    let (i, j) = (read(gate, 1_100), read(gate, 11_100));
    assert_eq!(j.counter - i.counter, 3000);
}

#[test]
fn a_trigger_gives_one_pulse() {
    // 100 clocks after a rising edge on PA7, a pulse of 50 on PA6.
    let src = with_clocks(&format!(
        "{PA6_OUT}TIM3_ARR = 149\nTIM3_CCR1 = 100\nTIM3_CCMR1 = 0x0170\nTIM3_CCER = 1\n\
         TIM3_SMCR = 0x66\nTIM3_CR1 = TIM_CR1_OPM"
    )) + FOREVER;
    let (mut c, mut p) = (chip(&src), pins());
    p.set_input(pin("PA7"), Logic::Low);
    run_until(&mut c, &mut p, 1_000);
    assert_eq!(edges(&p, "PA6").len(), 1);
    p.set_input(pin("PA7"), Logic::High);
    let start = c.cycles();
    run_until(&mut c, &mut p, 3_000);
    let e = edges(&p, "PA6");
    assert_eq!(e.len(), 3, "{e:?}");
    assert!((100..104).contains(&(e[1].0 - start)));
    assert_eq!(e[2].0 - e[1].0, 50);
    assert!(!c.timers()[2].info.enabled);
}

#[test]
fn the_repetition_counter_spaces_updates() {
    let src = with_clocks(
        "TIM1_ARR = 99\nTIM1_RCR = 4\nTIM1_EGR = 1\nTIM1_SR = 0\nTIM1_DIER = 1\n\
         NVIC_ISER0 = 1 << TIM1_UP_IRQn\n movs r7, #0\nTIM1_CR1 = 1",
    ) + FOREVER
        + ".thumb_func\ntim1_up_handler:\n ldr r0, =TIM1_SR\n movs r1, #0\n str r1, [r0]\n \
           adds r7, #1\n dsb\n bx lr\n";
    let (mut c, mut p) = (chip(&src), pins());
    run_until(&mut c, &mut p, 5_200);
    assert_eq!(c.core().register(7), 10);
}

#[test]
fn an_output_that_clocks_its_own_timer_ends() {
    // PA0 is channel 1 and ETR of TIM2, and each count moves it.
    let src = with_clocks(
        "GPIOA_CRL = 0x4444444B\nTIM2_ARR = 1\nTIM2_CCR1 = 1\nTIM2_CCMR1 = 0x60\n\
         TIM2_CCER = 1\nTIM2_SMCR = 0x4000\nTIM2_CR1 = 0x61\nTIM2_EGR = 1\nTIM2_CNT = 0",
    ) + FOREVER;
    let (mut c, mut p) = (chip(&src), pins());
    run_until(&mut c, &mut p, 5_000);
}

#[test]
fn a_timer_without_its_clock_stands_still() {
    let src = with_clocks(
        "TIM2_CR1 = 1\nRCC_APB1ENR = 0\n ldr r2, =TIM2_CNT\n ldr r3, [r2]\n movs r5, #200\n\
         1: subs r5, #1\n bne 1b\nRCC_APB1ENR = 1\n ldr r4, [r2]\n bkpt",
    );
    let r = result(&mut chip(&src), &mut pins());
    assert_eq!(r[3], 0);
    assert!(r[4] < 30, "{}", r[4]);
}

// --- serial ports ------------------------------------------------------------

const PA9_OUT: &str = "GPIOA_CRH = 0x444444B4\n";
/// USART1 at 8 MHz / 80 = 100 000 baud.
const SERIAL: &str = "USART1_BRR = 80\nUSART1_CR1 = USART_CR1_UE | USART_CR1_TE | USART_CR1_RE\n";

/// Decodes the frames on a pin: `bits` levels after each start bit.
fn decode(p: &DigitalPins, name: &str, bit: u64, bits: usize) -> Vec<Vec<bool>> {
    let e = edges(p, name);
    let level = |at: u64| e.iter().rev().find(|e| e.0 <= at).is_none_or(|e| e.1);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some((start, _)) = e.iter().find(|e| e.0 >= from && !e.1) {
        out.push(
            (1..=bits as u64)
                .map(|k| level(start + k * bit + bit / 2))
                .collect(),
        );
        from = start + bits as u64 * bit + bit / 2;
    }
    out
}

fn byte(bits: &[bool]) -> u32 {
    bits.iter()
        .enumerate()
        .fold(0, |v, (k, b)| v | u32::from(*b) << k)
}

const SEND_OK: &str = " ldr r4, =USART1_BASE\n movs r1, #79\n str r1, [r4, #USARTx_DR]\n\
    1: ldr r2, [r4, #USARTx_SR]\n tst r2, #USART_SR_TXE\n beq 1b\n movs r1, #75\n \
    str r1, [r4, #USARTx_DR]\n1: ldr r2, [r4, #USARTx_SR]\n tst r2, #USART_SR_TC\n beq 1b\n bkpt";

#[test]
fn frames_leave_bit_by_bit() {
    let src = with_clocks(&format!("{PA9_OUT}{SERIAL}{SEND_OK}"));
    let (mut c, mut p) = (chip(&src), pins());
    let start = c.cycles();
    result(&mut c, &mut p);
    assert_eq!(c.serial_sent(0), b"OK");
    // An idle frame, then two frames of ten bits.
    let took = c.cycles() - start;
    assert!((2400..2500).contains(&took), "{took}");
    let frames = decode(&p, "PA9", 80, 9);
    assert_eq!(frames.len(), 2);
    assert_eq!(byte(&frames[0]), 0x100 | u32::from(b'O'));
    assert_eq!(byte(&frames[1]), 0x100 | u32::from(b'K'));
    let port = &c.serial_ports()[0];
    assert_eq!((port.baud, port.sent), (100_000.0, 2));
    assert!(port.transmits && port.receives);
    assert_eq!(c.notes().len(), 0, "{:?}", c.notes());
}

#[test]
fn parity_and_nine_bits() {
    for (cr1, bits, first) in [
        // 7 bits and even parity: 0x4F has five ones.
        ("0x240C", 9, 0x1CFu32),
        // Odd parity.
        ("0x260C", 9, 0x14F),
        // 8 bits and even parity.
        ("0x340C", 10, 0x34F),
    ] {
        let src = with_clocks(&format!(
            "{PA9_OUT}USART1_BRR = 80\nUSART1_CR1 = {cr1}\n{SEND_OK}"
        ));
        let (mut c, mut p) = (chip(&src), pins());
        result(&mut c, &mut p);
        assert_eq!(c.serial_sent(0), b"OK");
        assert_eq!(byte(&decode(&p, "PA9", 80, bits)[0]), first, "{cr1}");
    }
}

/// Answers each byte with the next letter.
const ECHO: &str = "USART1_CR1 = 0x202C\nNVIC_ISER1 = 1 << (USART1_IRQn - 32)\nforever: wfi\n \
    b forever\n.thumb_func\nusart1_handler:\n ldr r0, =USART1_DR\n ldr r1, [r0]\n adds r1, #1\n \
    str r1, [r0]\n bx lr\n";

#[test]
fn a_terminal_talks_to_the_program() {
    for (setup, baud) in [("USART1_CR2 = 0", 80), ("USART1_CR2 = 0x2000", 160)] {
        let src = with_clocks(&format!("{PA9_OUT}{setup}\nUSART1_BRR = {baud}\n{ECHO}"));
        let (mut c, mut p) = (chip(&src), pins());
        // Before the program has turned the port on.
        c.serial_receive(b"HAL").unwrap();
        assert_eq!(c.serial_ports()[0].waiting, 3);
        run_until(&mut c, &mut p, 100 * baud);
        assert_eq!(c.serial_sent(0), b"IBM");
        assert_eq!(c.serial_ports()[0].waiting, 0);
        c.serial_receive(b"9").unwrap();
        run_until(&mut c, &mut p, 150 * baud);
        assert_eq!(c.serial_sent(0), b"IBM:");
    }
    let (mut c, _) = (chip("main: b main"), ());
    assert!(c.serial_receive(&vec![0; usart::MAX_INCOMING + 1]).is_err());
}

/// Puts a frame on PA10: the bits after the start bit, 80 cycles each.
fn put_frame(c: &mut Stm32f103, p: &mut DigitalPins, bits: &[u8]) {
    for b in [0].iter().chain(bits).chain(&[1]) {
        p.set_input(pin("PA10"), if *b == 1 { Logic::High } else { Logic::Low });
        let end = c.cycles() + 80;
        while c.cycles() < end {
            c.step(p).unwrap();
        }
    }
}

#[test]
fn the_receiver_reads_the_pin() {
    let src = with_clocks(&format!("{SERIAL}\n1: b 1b"));
    let (mut c, mut p) = (chip(&src), pins());
    p.set_input(pin("PA10"), Logic::High);
    run_until(&mut c, &mut p, 300);
    let read = |c: &mut Stm32f103, p: &mut DigitalPins| {
        let now = c.cycles();
        let sr = c.chip.register(0x4001_3800, now, p).unwrap();
        (sr & 0x3F, c.chip.register(0x4001_3804, now, p).unwrap())
    };
    // 0x5A, lowest bit first, and the stop bit.
    put_frame(&mut c, &mut p, &[0, 1, 0, 1, 1, 0, 1, 0, 1]);
    assert_eq!(read(&mut c, &mut p), (0x20, 0x5A));
    // A missing stop bit is a framing error.
    put_frame(&mut c, &mut p, &[0, 1, 0, 1, 1, 0, 1, 0, 0]);
    assert_eq!(read(&mut c, &mut p), (0x22, 0x5A));
    // Two bytes without a read: overrun, and the first one stays.
    put_frame(&mut c, &mut p, &[1, 0, 0, 0, 0, 0, 0, 0, 1]);
    put_frame(&mut c, &mut p, &[0, 1, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(read(&mut c, &mut p), (0x28, 1));
    // A whole frame of silence is an idle line.
    assert_eq!(read(&mut c, &mut p).0, 0);
    let end = c.cycles() + 900;
    run_until(&mut c, &mut p, end);
    assert_eq!(read(&mut c, &mut p).0, 0x10);
    assert_eq!(read(&mut c, &mut p).0, 0);
}

#[test]
fn slips_with_a_serial_port_are_told() {
    let note = |src: &str| {
        let mut c = chip(&with_clocks(src));
        result(&mut c, &mut pins());
        (c.notes().join("\n"), c.serial_sent(0).len())
    };
    // PA9 left as it is after a reset.
    let (n, sent) = note(&format!("{SERIAL}{SEND_OK}"));
    assert!(n.contains("PA9") && n.contains("GPIOA_CRH"), "{n}");
    assert_eq!(sent, 0);
    let (n, _) = note("USART1_DR = 65\nbkpt");
    assert!(n.contains("USART_CR1_TE"), "{n}");
    let e = error(&with_clocks("USART1_CR1 = 0x2008\nUSART1_DR = 65"));
    assert!(e.contains("no baud rate"), "{e}");
    for (line, want) in [
        ("USART2_CR3 = USART_CR3_DMAT", "DMA"),
        ("USART3_CR2 = USART_CR2_LINEN", "LIN"),
        ("TIM2_DIER = TIM_DIER_UDE", "DMA requests of TIM2"),
        ("TIM1_BDTR = 0x100", "locking"),
        ("ADC1_CR2 = ADC_CR2_DMA | 1", "DMA requests of ADC1"),
        ("ADC1_CR1 = 0x60000", "dual"),
    ] {
        let e = error(&with_clocks(line));
        assert!(
            e.starts_with("not yet supported") && e.contains(want),
            "{line}: {e}"
        );
    }
}

#[test]
fn a_remapped_port_uses_other_pins() {
    let src = with_clocks(&format!(
        "GPIOB_CRL = 0x4B444444\nAFIO_MAPR = AFIO_MAPR_USART1_REMAP\n{SERIAL}{SEND_OK}"
    ));
    let (mut c, mut p) = (chip(&src), pins());
    result(&mut c, &mut p);
    assert_eq!(decode(&p, "PB6", 80, 8).len(), 2);
    assert_eq!(c.serial_ports()[0].pins, Some((pin("PB6"), pin("PB7"))));
}

// --- converters ----------------------------------------------------------------

/// ADC1 on and calibrated; its clock is 8 MHz / 2.
const ADC_ON: &str = "ADC1_CR2 = 1\nADC1_CR2 = 9\n1: ldr r1, [r0]\n tst r1, #8\n bne 1b\n\
    ADC1_CR2 = 5\n1: ldr r1, [r0]\n tst r1, #4\n bne 1b\n";
const START: &str = "ADC1_CR2 = 0x5E0001\n";
const WAIT: &str = " ldr r4, =ADC1_BASE\n1: ldr r2, [r4, #ADCx_SR]\n tst r2, #2\n beq 1b\n";

#[test]
fn a_conversion_gives_the_voltage() {
    let src = with_clocks(&format!(
        "GPIOA_CRL = 0x44444404\n{ADC_ON}ADC1_SQR3 = 1\n{START}{WAIT} ldr r3, [r4, #ADCx_DR]\n \
         ldr r5, [r4, #ADCx_SR]\n bkpt"
    ));
    for (v, want) in [
        (0.0, 0),
        (1.0, 1241),
        (1.65, 2048),
        (3.3, 4095),
        (5.0, 4095),
    ] {
        let (mut c, mut p) = (chip(&src), pins());
        p.set_voltage(pin("PA1"), v);
        let r = result(&mut c, &mut p);
        assert_eq!((r[3], r[2] & 2, r[5] & 2), (want, 2, 0), "{v} V");
        assert_eq!(c.notes().len(), 0, "{:?}", c.notes());
        let a = &c.converters()[0];
        assert!(a.enabled && a.calibrated && !a.converting);
        assert_eq!(a.last, Some((1, want as u16)));
    }
}

#[test]
fn a_conversion_takes_its_time() {
    // 12.5 clocks and the sampling time, at two cycles a clock.
    for (smp, half_clocks) in [(0, 28), (1, 40), (5, 136), (7, 504)] {
        let src = with_clocks(&format!("{ADC_ON}ADC1_SMPR2 = {smp}\n{START}1: b 1b"));
        let (mut c, mut p) = (chip(&src), pins());
        let mut started = 0;
        while c.converters()[0].last.is_none() {
            if c.converters()[0].converting && started == 0 {
                started = c.cycles();
            }
            step(&mut c, &mut p);
        }
        let took = c.cycles() - started;
        assert!(
            (half_clocks..half_clocks + 6).contains(&took),
            "{smp}: {took}"
        );
    }
}

#[test]
fn a_calibration_takes_83_clocks() {
    let src =
        with_clocks("ADC1_CR2 = 1\n nop\n nop\n nop\n nop\n nop\n nop\nADC1_CR2 = 5\n1: b 1b");
    let (mut c, mut p) = (chip(&src), pins());
    let mut at = 0;
    while !c.converters()[0].calibrated {
        let now = c.cycles();
        if c.chip.register(0x4001_2408, now, &mut p).unwrap() & 4 != 0 && at == 0 {
            at = now;
        }
        step(&mut c, &mut p);
    }
    assert!(
        (160..=170).contains(&(c.cycles() - at)),
        "{}",
        c.cycles() - at
    );
}

#[test]
fn an_injected_group_scans_with_offsets() {
    // Channels 0, 1 and 9; the last two places of three in JSQR.
    let src = with_clocks(&format!(
        "GPIOA_CRL = 0x44444400\nGPIOB_CRL = 0x44444404\n{ADC_ON}ADC1_CR1 = ADC_CR1_SCAN\n\
         ADC1_JSQR = 2 << 20 | 0 << 5 | 1 << 10 | 9 << 15\nADC1_JOFR2 = 2000\n\
         ADC1_CR2 = 0x20F001\n ldr r4, =ADC1_BASE\n1: ldr r2, [r4, #ADCx_SR]\n tst r2, #4\n \
         beq 1b\n ldr r5, [r4, #ADCx_JDR1]\n ldr r6, [r4, #ADCx_JDR2]\n \
         ldr r7, [r4, #ADCx_JDR3]\n bkpt"
    ));
    let (mut c, mut p) = (chip(&src), pins());
    p.set_voltage(pin("PA0"), 0.5);
    p.set_voltage(pin("PA1"), 1.0);
    p.set_voltage(pin("PB1"), 3.0);
    let r = result(&mut c, &mut p);
    assert_eq!(r[5..8], [620, (1241i32 - 2000) as u32 & 0xFFFF, 3723]);
}

#[test]
fn a_timer_starts_conversions() {
    // TIM3 updates every 1000 clocks: TRGO, EXTSEL = 4.
    let src = with_clocks(&format!(
        "GPIOA_CRL = 0x44444440\n{ADC_ON}ADC1_CR1 = ADC_CR1_EOCIE\nADC1_CR2 = 0x180001\n\
         NVIC_ISER0 = 1 << ADC1_2_IRQn\n movs r7, #0\nTIM3_ARR = 999\nTIM3_CR2 = 0x20\n\
         TIM3_CR1 = 1"
    )) + FOREVER
        + ".thumb_func\nadc1_2_handler:\n ldr r0, =ADC1_DR\n ldr r6, [r0]\n adds r7, #1\n bx lr\n";
    let (mut c, mut p) = (chip(&src), pins());
    p.set_voltage(pin("PA0"), 2.0);
    run_until(&mut c, &mut p, 10_600);
    assert_eq!(c.core().register(6), 2482);
    assert!((9..=10).contains(&c.core().register(7)));
}

#[test]
fn a_continuous_conversion_watches_its_limits() {
    let src = with_clocks(&format!(
        "GPIOA_CRL = 0x44444440\n{ADC_ON}ADC1_HTR = 3000\nADC1_CR1 = ADC_CR1_AWDEN\n\
         ADC1_CR2 = 0x5E0003\n1: b 1b"
    ));
    let (mut c, mut p) = (chip(&src), pins());
    let sr = |c: &mut Stm32f103, p: &mut DigitalPins| {
        let now = c.cycles();
        c.chip.register(0x4001_2400, now, p).unwrap()
    };
    p.set_voltage(pin("PA0"), 2.0);
    run_until(&mut c, &mut p, 2_000);
    assert_eq!(sr(&mut c, &mut p) & 3, 2);
    p.set_voltage(pin("PA0"), 2.6);
    run_until(&mut c, &mut p, 2_100);
    assert_eq!(sr(&mut c, &mut p) & 3, 3);
}

#[test]
fn inside_voltages_and_slips_of_a_converter() {
    let one = |ch: u32, cr2: &str| {
        with_clocks(&format!(
            "{ADC_ON}ADC1_SQR3 = {ch}\nADC1_CR2 = {cr2}\nADC1_CR2 = 0x5E0001 | {cr2}\n{WAIT} \
             ldr r3, [r4, #ADCx_DR]\n bkpt"
        ))
    };
    let r = result(&mut chip(&one(16, "0x800001")), &mut pins());
    assert_eq!(r[3], (1.43 / 3.3 * 4096.0) as u32);
    let r = result(&mut chip(&one(17, "0x800001")), &mut pins());
    assert_eq!(r[3], (1.2 / 3.3 * 4096.0) as u32);
    for (src, want) in [
        (one(16, "1"), "TSVREFE"),
        (one(12, "1"), "PC2"),
        (one(20, "1"), "no channel 20"),
        (
            // 72 MHz / 4 = 18 MHz, from the crystal.
            with_clocks(&format!(
                "{ADC_ON}FLASH_ACR = 0x12\nRCC_CFGR = 0x1D0000\nRCC_CR = 0x10083\n\
                 1: ldr r1, [r0]\n tst r1, #1 << 17\n beq 1b\nRCC_CR = 0x1010083\n\
                 1: ldr r1, [r0]\n tst r1, #1 << 25\n beq 1b\nRCC_CFGR = 0x1D4402\n\
                 1: ldr r1, [r0]\n tst r1, #8\n beq 1b\n{START}1: b 1b"
            )),
            "14 MHz",
        ),
    ] {
        let e = error(&src);
        assert!(e.contains("wrong setting") && e.contains(want), "{e}");
    }
    // Starting with a trigger that is not chosen, and without a
    // calibration, on a pin that is an output.
    let mut c = chip(&with_clocks(&format!(
        "GPIOA_CRL = 0x44444443\nADC1_CR2 = 1\nADC1_CR2 = 0x400001\n{START}{WAIT} bkpt"
    )));
    result(&mut c, &mut pins());
    let n = c.notes().join("\n");
    for want in ["SWSTART", "not calibrated", "PA0"] {
        assert!(n.contains(want), "{n}");
    }
}

// --- all together ----------------------------------------------------------------

#[test]
fn sleeping_and_waiting_see_the_same_times() {
    // The same peripherals under a program that sleeps and one that does
    // not: the pins move in the same cycles.
    let src = |end: &str| {
        with_clocks(&format!(
            "{PA6_OUT}{PA9_OUT}TIM3_ARR = 610\nTIM3_CCR1 = 77\nTIM3_CCMR1 = 0x68\nTIM3_CCER = 1\n\
             TIM3_EGR = 1\n{SERIAL}USART1_DR = 0x55\nTIM3_CR1 = 1\n{end}"
        ))
    };
    let run = |end: &str| {
        let (mut c, mut p) = (chip(&src(end)), pins());
        run_until(&mut c, &mut p, 20_000);
        (edges(&p, "PA6"), edges(&p, "PA9"))
    };
    let asleep = run("1: wfi\n b 1b");
    let awake = run("1: nop\n nop\n nop\n nop\n nop\n nop\n nop\n nop\n b 1b");
    for (a, b) in [(asleep.0, awake.0), (asleep.1, awake.1)] {
        assert!(a.len() > 5);
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(&b) {
            // An edge is told at the end of the instruction it falls in.
            assert!(a.1 == b.1 && a.0 <= b.0 && b.0 - a.0 < 3, "{a:?} {b:?}");
        }
    }
}

#[test]
fn hostile_settings_never_crash() {
    let mut x = 0x1234_5678_9ABC_DEF1u64;
    let mut random = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let bases: Vec<u32> = io::FAMILIES
        .iter()
        .flat_map(|f| f.2.iter().map(|b| b.1))
        .chain([io::AFIO, io::EXTI, io::GPIOA, io::GPIOA + 0x400, io::RCC])
        .collect();
    let mut accepted = 0;
    for _ in 0..150 {
        let (mut c, mut p) = (chip(&with_clocks("1: b 1b")), pins());
        run_until(&mut c, &mut p, 60);
        for _ in 0..300 {
            let r = random();
            let base = bases[(r >> 8) as usize % bases.len()];
            let address = base + (r >> 16) as u32 % 20 * 4;
            // Mostly few bits, so that settings make sense now and then.
            let v = (random() & random()) as u32 & if r & 1 == 0 { 0xFFFF } else { 0x7F_FFFF };
            let now = c.cycles();
            // Clocks stay on.
            if base != io::RCC || address & 0xFF == 4 {
                let ok = c.chip.write(address, Size::Word, v, now, &mut p).is_ok();
                accepted += usize::from(ok);
            }
            let _ = c.chip.read(address, Size::Word, now, &mut p);
            let level = if r >> 40 & 1 == 0 {
                Logic::Low
            } else {
                Logic::High
            };
            p.set_input(PinId((r >> 41) as u16 % 32), level);
            let _ = c.serial_receive(&[r as u8]);
            for _ in 0..(r >> 50) % 40 {
                if c.step(&mut p).is_err() {
                    break;
                }
            }
            let (_, _) = (c.waves(), c.timers());
        }
    }
    assert!(accepted > 20_000, "{accepted}");
}
