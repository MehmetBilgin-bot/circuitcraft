//! The whole chip: programs from the assembler and one from a compiler.
//! Expected times come from the manuals' formulas.

use super::*;
use crate::bridge::Thresholds;
use crate::cortex_m::asm::assemble;
use crate::hex::{parse_intel_hex_at, write_intel_hex_at};
use crate::pins::DigitalPins;

/// A program with a vector table of the core's exceptions and the first
/// ten interrupts; handlers that `src` does not define stop the program.
fn program(src: &str) -> Vec<u8> {
    let mut table = String::from(".word _estack, main+1");
    let names = [
        "nmi", "hard", "mem", "bus", "usage", "", "", "", "", "svc", "debug", "", "pendsv",
        "systick", "wwdg", "pvd", "tamper", "rtc", "flash", "rcc", "exti0", "exti1", "exti2",
        "exti3",
    ];
    for n in names {
        let defined = src
            .lines()
            .any(|l| !n.is_empty() && l.trim() == format!("{n}_handler:"));
        table += &if defined {
            format!(", {n}_handler")
        } else {
            ", 0".into()
        };
    }
    let p = assemble(&format!("{table}\n{src}"), &io::TARGET).unwrap_or_else(|e| panic!("{e:?}"));
    p.image
}

fn chip(src: &str) -> Stm32f103 {
    Stm32f103::new(&program(src)).unwrap()
}

fn pins() -> DigitalPins {
    DigitalPins::new(3.3, 10_000).with_thresholds(Thresholds::stm32(3.3))
}

/// Runs to a breakpoint.
fn run(c: &mut Stm32f103, p: &mut DigitalPins) {
    for _ in 0..200_000 {
        c.step(p).unwrap_or_else(|e| panic!("{e}"));
        p.commit(c.cycles(), c.time());
        if c.take_break() {
            return;
        }
    }
    panic!("no breakpoint, pc {:#010x}", c.core().pc());
}

/// Registers after a program that ends with a breakpoint.
fn result(src: &str) -> Stm32f103 {
    let mut c = chip(src);
    run(&mut c, &mut pins());
    c
}

fn regs<const N: usize>(c: &Stm32f103) -> [u32; N] {
    std::array::from_fn(|k| c.core().register(k as u8))
}

/// The error a program ends with.
fn error(src: &str) -> String {
    let (mut c, mut p) = (chip(src), pins());
    for _ in 0..100_000 {
        if let Err(e) = c.step(&mut p) {
            // It stays where it stopped.
            assert_eq!(c.step(&mut p).unwrap_err().to_string(), e.to_string());
            return e.to_string();
        }
    }
    panic!("no error, pc {:#010x}", c.core().pc());
}

fn pin(name: &str) -> PinId {
    io::pin_by_name(name).unwrap()
}

/// Times (in ps) at which the program changed a pin, with what to.
fn edges(p: &DigitalPins, name: &str) -> Vec<(u64, PinDrive)> {
    p.changes()
        .iter()
        .filter(|c| c.pin == pin(name))
        .map(|c| (c.time.0, c.drive))
        .collect()
}

mod work {
    include!("../../../../scripts/cortexm-crosscheck/firmware/work.rs");
}

#[test]
fn a_compiled_program_computes_what_the_host_does() {
    // firmware/main.rs, compiled by rustc for the Cortex-M3.
    let hex = include_str!("testdata/work.hex");
    let image = parse_intel_hex_at(hex, io::FLASH_BASE).unwrap();
    let mut c = Stm32f103::new(&image).unwrap();
    let mut p = pins();
    let mut n = 0u32;
    while !c.take_break() {
        c.step(&mut p).unwrap();
        n += 1;
        assert!(n < 5_000_000);
    }
    let mut want = [0u32; work::WORDS];
    work::work(&mut want);
    let got = c.memory(io::SRAM_BASE, 4 * work::WORDS).unwrap();
    for (k, w) in want.iter().enumerate() {
        assert_eq!(little_endian(&got[4 * k..4 * k + 4]), *w, "word {k}");
    }
    assert_eq!(want[0], 0xCBF4_3926);
    assert!(n > 100_000);
    assert_eq!(
        parse_intel_hex_at(&write_intel_hex_at(&image, io::FLASH_BASE), io::FLASH_BASE).unwrap(),
        image
    );
}

#[test]
fn starts_from_the_vector_table() {
    let c = result(
        "main: mov r0, sp\n ldr r1, =0x08000000\n ldr r2, [r1]\n movs r3, #0\n ldr r3, [r3, #4]\n bkpt",
    );
    let [sp, _, r2, r3] = regs(&c);
    assert_eq!((sp, r2), (0x2000_5000, 0x2000_5000));
    // The flash shows at address 0 as well.
    assert_eq!(r3 & 1, 1);
    // 8 MHz after a reset.
    assert_eq!(c.clock_hz(), 8_000_000);
    for (words, want) in [
        (vec![0x2000_5000, 0x0800_0008, 0], "Thumb bit"),
        (vec![0x2000_5000, 0xFFFF_FFFF, 0], "no program"),
        (vec![], "no program"),
    ] {
        let image: Vec<u8> = words.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
        let e = Stm32f103::new(&image).unwrap().step(&mut pins());
        let e = e.unwrap_err().to_string();
        assert!(e.contains(want), "{e}");
    }
    assert!(Stm32f103::new(&vec![0; 64 * 1024 + 1]).is_err());
}

#[test]
fn flags_and_conditions() {
    // 0x7FFFFFFF + 1 overflows to negative without a carry.
    let c = result(
        "main: mvn r0, #0x80000000\n adds r0, #1\n ite vs\n movvs r1, #1\n movvc r1, #2\n bkpt",
    );
    assert_eq!(regs::<2>(&c), [0x8000_0000, 1]);
    assert_eq!(c.core().flags() >> 28, 0b1001);
    // The carry of a comparison means "no borrow".
    let c = result(
        "main: movs r0, #5\n cmp r0, #5\n ittt hs\n movhs r1, #1\n movls r2, #1\n movgt r3, #1\n bkpt"
            .replace("ittt hs\n movhs r1, #1\n movls r2, #1\n movgt r3, #1", "it hs\n movhs r1, #1\n it ls\n movls r2, #1\n it gt\n movgt r3, #1")
            .as_str(),
    );
    assert_eq!(regs::<4>(&c), [5, 1, 1, 0]);
    // Saturation sticks in Q.
    let c = result("main: movs r0, #200\n ssat r1, #8, r0\n usat r2, #4, r0\n mrs r3, apsr\n bkpt");
    assert_eq!(regs::<4>(&c), [200, 127, 15, 1 << 27]);
}

#[test]
fn division_by_zero_gives_zero_unless_trapped() {
    let c = result(
        "main: movs r0, #7\n movs r1, #0\n udiv r2, r0, r1\n mov r3, #0x80000000\n mov r4, #-1\n sdiv r3, r3, r4\n bkpt",
    );
    assert_eq!(regs::<4>(&c), [7, 0, 0, 0x8000_0000]);
    let e = error(
        "main: ldr r0, =SCB_CCR\n ldr r1, [r0]\n orr r1, #SCB_CCR_DIV_0_TRP\n str r1, [r0]\n movs r1, #0\n udiv r2, r0, r1",
    );
    assert!(e.contains("division by zero"), "{e}");
}

#[test]
fn cycle_counts_follow_the_technical_manual() {
    // Straight code, one cycle each; a store and a load two; a taken
    // branch 1 + refill; a divide by its result's length.
    for (code, cycles) in [
        ("nop", 1),
        ("movs r0, #1", 1),
        ("mul r0, r0, r0", 1),
        ("mla r0, r0, r0, r0", 2),
        ("ldr r1, [sp, #-8]", 2),
        ("push {r0-r3}", 5),
        ("b 1f\n1:", 2),
        ("beq 1f\n1:", 2),
        ("bne 1f\n1:", 1),
        ("movs r1, #100\n movs r2, #100\n udiv r0, r1, r2", 2 + 2),
        ("dsb", 1),
    ] {
        let src = |code: &str| {
            format!(
                "main: ldr r7, =0xE000EDFC\n ldr r6, =0x01000000\n str r6, [r7]\n \
                 ldr r7, =DWT_CTRL\n movs r6, #1\n str r6, [r7]\n ldr r7, =DWT_CYCCNT\n nop\n \
                 cmp r7, r7\n ldr r5, [r7]\n nop\n .align 2\n {code}\n .align 2\n nop\n ldr r6, [r7]\n \
                 subs r0, r6, r5\n bkpt"
            )
        };
        let pad = |code: &str| (code.lines().count() % 2) as u32;
        let base = result(&src("")).core().register(0);
        let got = result(&src(code)).core().register(0) - base;
        assert!(
            (cycles..=cycles + 1 + pad(code)).contains(&got),
            "{code}: {got} cycles, not {cycles}"
        );
    }
}

/// Turns port C's clock on and sets a pin of it to an output.
const LED: &str = " ldr r0, =RCC_APB2ENR\n movs r1, #RCC_APB2ENR_IOPCEN\n str r1, [r0]\n \
                   ldr r0, =GPIOC_CRH\n ldr r1, =0x44244444\n str r1, [r0]\n \
                   ldr r4, =GPIOC_BASE\n";

#[test]
fn drives_pins_through_every_register() {
    let mut c = chip(&format!(
        "main:\n{LED} mov r1, #1 << 13\n str r1, [r4, #GPIOx_BSRR]\n str r1, [r4, #GPIOx_BRR]\n \
         str r1, [r4, #GPIOx_ODR]\n lsl r1, #16\n str r1, [r4, #GPIOx_BSRR]\n \
         ldr r0, =0x42220000 + (0x1100C - 0) * 32 + 13 * 4\n ldr r2, [r4, #GPIOx_IDR]\n bkpt"
    ));
    let mut p = pins();
    run(&mut c, &mut p);
    let levels: Vec<PinDrive> = edges(&p, "PC13").iter().map(|e| e.1).collect();
    use PinDrive::{High, Low};
    assert_eq!(levels, [Low, High, Low, High, Low]);
    assert_eq!(c.drive(pin("PC13")), Low);
    assert_eq!(c.core().register(2), 0);
    assert_eq!(c.port(2), (0x4444_4444, 0x4424_4444, 0));
}

#[test]
fn bit_band_words_change_one_bit() {
    // 0x42000000 + 32 * (0x4001100C - 0x40000000) + 4 * 13
    let c = result(&format!(
        "main:\n{LED} ldr r0, =0x42000000 + 32 * (GPIOC_ODR - 0x40000000) + 4 * 13\n movs r1, #1\n \
         str r1, [r0]\n ldr r2, [r0]\n ldr r3, [r4, #GPIOx_ODR]\n \
         ldr r0, =0x22000000 + 32 * 5 + 4 * 2\n str r1, [r0]\n ldr r0, =0x20000004\n ldr r0, [r0]\n bkpt"
    ));
    assert_eq!(regs::<4>(&c), [1 << 10, 1, 1, 1 << 13]);
}

#[test]
fn inputs_read_what_is_outside() {
    // PA0 pull-up, PA1 pull-down, PA2 floating, PA3 analog.
    let src = "main: ldr r0, =RCC_APB2ENR\n movs r1, #RCC_APB2ENR_IOPAEN\n str r1, [r0]\n \
               ldr r4, =GPIOA_BASE\n ldr r1, =0x44440488\n str r1, [r4]\n movs r1, #1\n \
               str r1, [r4, #GPIOx_ODR]\n nop\n ldr r5, [r4, #GPIOx_IDR]\n bkpt\n \
               ldr r6, [r4, #GPIOx_IDR]\n bkpt";
    let mut c = chip(src);
    let mut p = pins();
    run(&mut c, &mut p);
    assert_eq!(c.core().register(5) & 0xF, 1);
    assert_eq!(c.drive(pin("PA0")), PinDrive::PullUp);
    assert_eq!(c.drive(pin("PA1")), PinDrive::PullDown);
    p.set_input(pin("PA0"), Logic::Low);
    p.set_voltage(pin("PA1"), 3.0);
    p.set_input(pin("PA2"), Logic::High);
    p.set_input(pin("PA3"), Logic::High);
    c.step(&mut p).unwrap();
    run(&mut c, &mut p);
    // The analog pin reads 0.
    assert_eq!(c.core().register(6) & 0xF, 0b0110);
}

#[test]
fn notes_tell_common_slips() {
    // Port C without its clock: writes go nowhere.
    let c = result(
        "main: ldr r4, =GPIOC_BASE\n ldr r1, =0x44244444\n str r1, [r4, #GPIOx_CRH]\n ldr r2, [r4, #GPIOx_CRH]\n bkpt",
    );
    assert_eq!(c.core().register(2), 0);
    assert_eq!(c.notes().len(), 1, "{:?}", c.notes());
    assert!(
        c.notes()[0].contains("RCC_APB2ENR_IOPCEN"),
        "{}",
        c.notes()[0]
    );
    // PB3 belongs to the debug port until AFIO_MAPR frees it.
    let c = result(
        "main: ldr r0, =RCC_APB2ENR\n movs r1, #RCC_APB2ENR_IOPBEN\n str r1, [r0]\n \
         ldr r4, =GPIOB_BASE\n ldr r1, =0x44442444\n str r1, [r4]\n bkpt",
    );
    assert!(c.notes()[0].contains("PB3"), "{:?}", c.notes());
    assert_eq!(c.drive(pin("PB3")), PinDrive::HighZ);
}

#[test]
fn systick_blinks_at_the_right_time() {
    // 8 MHz / 8 000 000: one interrupt a second, asleep in between.
    let src = format!(
        "main:\n{LED} ldr r0, =STK_LOAD\n ldr r1, =8000000 - 1\n str r1, [r0]\n ldr r0, =STK_VAL\n \
         str r1, [r0]\n ldr r0, =STK_CTRL\n movs r1, #7\n str r1, [r0]\n\
         1: wfi\n b 1b\n.thumb_func\nsystick_handler:\n ldr r0, =GPIOC_ODR\n ldr r1, [r0]\n \
         eor r1, #1 << 13\n str r1, [r0]\n bx lr"
    );
    let (mut c, mut p) = (chip(&src), pins());
    let mut steps = 0;
    while c.time() < SimTime(5_500_000_000_000) {
        let asleep = c.is_sleeping();
        c.step(&mut p).unwrap();
        if asleep && c.is_sleeping() {
            assert!(c.can_wake());
            c.idle(u64::MAX / 4, &mut p);
        }
        p.commit(c.cycles(), c.time());
        steps += 1;
    }
    assert!(steps < 500, "{steps} steps");
    let e = edges(&p, "PC13");
    assert_eq!(e.len(), 6, "{e:?}");
    for w in e.windows(2).skip(1) {
        assert_eq!(w[1].0 - w[0].0, 1_000_000_000_000);
    }
}

/// Crystal, PLL x9, 72 MHz.
const CLOCK_72: &str = " ldr r0, =FLASH_ACR\n movs r1, #0x12\n str r1, [r0]\n ldr r4, =RCC_BASE\n \
    ldr r1, [r4]\n orr r1, #RCC_CR_HSEON\n str r1, [r4]\n1: ldr r1, [r4]\n tst r1, #RCC_CR_HSERDY\n \
    beq 1b\n ldr r1, =0x001D0400\n str r1, [r4, #4]\n ldr r1, [r4]\n orr r1, #RCC_CR_PLLON\n \
    str r1, [r4]\n1: ldr r1, [r4]\n tst r1, #RCC_CR_PLLRDY\n beq 1b\n ldr r1, [r4, #4]\n \
    orr r1, #2\n str r1, [r4, #4]\n1: ldr r1, [r4, #4]\n and r1, #0xC\n cmp r1, #8\n bne 1b\n";

#[test]
fn the_clock_goes_to_72_mhz() {
    let c = result(&format!("main:\n{CLOCK_72} nop\n bkpt"));
    assert_eq!(c.clock_hz(), 72_000_000);
    assert_eq!(c.clocks().pclk(), (36_000_000, 72_000_000));
    // The crystal takes 2 ms to start.
    let ms = c.time().0 / 1_000_000_000;
    assert!((2..3).contains(&ms), "{ms} ms");
    for (from, to, want) in [
        ("movs r1, #0x12", "movs r1, #0x10", "flash wait states"),
        ("0x001D0400", "0x001D0000", "36 MHz at most"),
        ("0x001D0400", "0x00390400", "16 MHz to 72 MHz"),
    ] {
        let src = CLOCK_72.replace(from, to);
        let e = error(&format!("main:\n{src} bkpt"));
        assert!(e.contains(want), "{to}: {e}");
    }
}

/// Waits for an interrupt on PA0, and counts it.
const BUTTON: &str = "main: ldr r0, =RCC_APB2ENR\n movs r1, #RCC_APB2ENR_IOPAEN | RCC_APB2ENR_AFIOEN\n \
    str r1, [r0]\n ldr r0, =EXTI_FTSR\n movs r1, #1\n str r1, [r0]\n ldr r0, =EXTI_IMR\n str r1, [r0]\n \
    ldr r0, =NVIC_ISER0\n mov r1, #1 << EXTI0_IRQn\n str r1, [r0]\n movs r7, #0\n1: wfi\n b 1b\n\
    .thumb_func\nexti0_handler:\n ldr r0, =EXTI_PR\n movs r1, #1\n str r1, [r0]\n adds r7, #1\n dsb\n bx lr\n";

#[test]
fn a_falling_edge_interrupts() {
    let (mut c, mut p) = (chip(BUTTON), pins());
    p.set_input(pin("PA0"), Logic::High);
    let settle = |c: &mut Stm32f103, p: &mut DigitalPins| {
        for _ in 0..100 {
            c.step(p).unwrap();
        }
        assert!(c.is_sleeping());
        c.core().register(7)
    };
    assert_eq!(settle(&mut c, &mut p), 0);
    for n in 1..4 {
        p.set_input(pin("PA0"), Logic::Low);
        assert_eq!(settle(&mut c, &mut p), n);
        p.set_input(pin("PA0"), Logic::High);
        assert_eq!(settle(&mut c, &mut p), n);
    }
}

#[test]
fn urgent_exceptions_go_first_and_nest() {
    // SVC (priority 2) pends PendSV (priority 15) and EXTI0 (priority 0);
    // each appends its number to r7.
    let src = "main: ldr r0, =0xE000ED1F\n movs r1, #0x20\n strb r1, [r0]\n ldr r0, =0xE000ED22\n \
        movs r1, #0xF0\n strb r1, [r0]\n ldr r0, =NVIC_ISER0\n movs r1, #1 << EXTI0_IRQn\n \
        str r1, [r0]\n movs r7, #0\n svc #42\n bkpt\n\
        .thumb_func\nsvc_handler:\n ldr r2, [sp, #24]\n ldrb r2, [r2, #-2]\n mov r8, r2\n \
        ldr r0, =SCB_ICSR\n ldr r1, =SCB_ICSR_PENDSVSET\n str r1, [r0]\n ldr r0, =NVIC_ISPR0\n \
        movs r1, #1 << EXTI0_IRQn\n str r1, [r0]\n dsb\n isb\n lsls r7, #4\n adds r7, #1\n bx lr\n\
        .thumb_func\npendsv_handler:\n lsls r7, #4\n adds r7, #2\n bx lr\n\
        .thumb_func\nexti0_handler:\n lsls r7, #4\n adds r7, #3\n bx lr\n";
    let c = result(src);
    assert_eq!(c.core().register(7), 0x312);
    assert_eq!(c.core().register(8), 42);
    assert_eq!(c.core().register(13), 0x2000_5000);
    assert_eq!(c.core().exception(), 0);
}

#[test]
fn faults_say_what_went_wrong_and_where() {
    for (src, want) in [
        (
            "main: movs r0, #1\n ldr r1, =0x30000000\n str r0, [r1]",
            ["BusFault", "0x30000000"],
        ),
        (
            "main: ldr r1, =FLASH_BASE\n str r0, [r1]",
            ["BusFault", "flash"],
        ),
        (
            "main: ldr r1, =0x20000001\n ldrd r2, r3, [r1]",
            ["UsageFault", "multiple of 4"],
        ),
        ("main: ldr r0, =main\n bx r0", ["UsageFault", "Thumb bit"]),
        (
            "main: udf #3",
            ["UsageFault", "undefined instruction udf #3"],
        ),
        ("main: .hword 0xEE00, 0x0A10", ["UsageFault", "coprocessor"]),
        ("main: cpsid i\n svc #0", ["HardFault", "SVC"]),
        ("main: svc #0", ["", "SVCall"]),
        (
            "main: ldr r0, =0x40000000\n movs r1, #1\n str r1, [r0]",
            ["not yet supported", "TIM2"],
        ),
        (
            "main: ldr r0, =0x40013800\n ldr r1, [r0]",
            ["not yet supported", "USART1"],
        ),
        ("main: push {r0}\n b main", ["BusFault", "stack"]),
        (
            "main: ldr r0, =0x20000000\n mov pc, r0",
            ["BusFault", "0x20005000"],
        ),
    ] {
        let e = error(src);
        for w in want {
            assert!(e.contains(w), "{src:?}: {e}");
        }
    }
}

#[test]
fn a_software_reset_starts_over() {
    // The SRAM survives, so the second time round the program stops.
    let src = "main: ldr r0, =0x20000100\n ldr r1, [r0]\n cmp r1, #7\n beq 1f\n movs r1, #7\n \
        str r1, [r0]\n ldr r0, =SCB_AIRCR\n ldr r1, =0x05FA0004\n str r1, [r0]\n dsb\n b .\n\
        1: ldr r0, =RCC_CSR\n ldr r2, [r0]\n bkpt";
    let mut c = result(src);
    // SFTRSTF, and the pin and power flags of a power-on.
    assert!(c.core().register(2) >> 28 & 1 == 1);
    c.reset();
    assert_eq!(c.cycles(), 0);
    assert_eq!(c.memory(0x2000_0100, 4), Some(&[0u8; 4][..]));
}

#[test]
fn hostile_images_never_crash() {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for round in 0..300 {
        let mut image = vec![0, 0x50, 0, 0x20, 9, 0, 0, 8];
        for _ in 0..400 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            image.extend(&x.to_le_bytes()[..if round % 2 == 0 { 4 } else { 8 }]);
        }
        let (mut c, mut p) = (Stm32f103::new(&image).unwrap(), pins());
        for _ in 0..500 {
            if c.step(&mut p).is_err() {
                break;
            }
            c.idle(1000, &mut p);
        }
    }
}

#[test]
fn the_same_program_gives_the_same_run() {
    let once = || {
        let (mut c, mut p) = (chip(BUTTON), pins());
        for k in 0..2000 {
            p.set_input(
                pin("PA0"),
                if k / 37 % 2 == 0 {
                    Logic::High
                } else {
                    Logic::Low
                },
            );
            c.step(&mut p).unwrap();
            p.commit(c.cycles(), c.time());
        }
        (c.cycles(), c.instructions(), c.core().register(7), c.time())
    };
    assert_eq!(once(), once());
}
