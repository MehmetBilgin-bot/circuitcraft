//! The STM32F103C8 of the `mcu.*` commands: its programs and its state.

use super::mcu::{McuRun, errors_json};
use crate::{EngineError, Result};
use cc_mcu_vsm::bridge::Thresholds;
use cc_mcu_vsm::cortex_m::asm::{self, AsmError};
use cc_mcu_vsm::cortex_m::{exception_name, instr};
use cc_mcu_vsm::hex::{parse_intel_hex_at, write_intel_hex_at};
use cc_mcu_vsm::pins::DigitalPins;
pub(super) use cc_mcu_vsm::stm32f1::io::{pin_by_name, pin_name};
use cc_mcu_vsm::stm32f1::{Stm32f103, io};
use cc_mcu_vsm::{PinBus, PinId};
use serde_json::{Map, Value, json};

/// The first program of the guide's exercise 38: the LED of the Blue Pill
/// toggles every 3 000 011 cycles, 375 ms at the 8 MHz the chip starts with.
pub const STM32_BLINK_ASM: &str = "@ STM32F103 (Blue Pill): the LED on PC13 blinks
        .syntax unified
        .word _estack, main     @ vector table: stack, first instruction

        .thumb_func
main:
        ldr r0, =RCC_APB2ENR
        ldr r1, [r0]
        orr r1, #RCC_APB2ENR_IOPCEN
        str r1, [r0]            @ turn on the clock of port C
        ldr r0, =GPIOC_CRH
        ldr r1, [r0]
        bic r1, #0xF << 20
        orr r1, #0x2 << 20
        str r1, [r0]            @ PC13 is a push-pull output
        ldr r4, =GPIOC_ODR
loop:
        ldr r1, [r4]
        eor r1, #1 << 13
        str r1, [r4]            @ toggle the LED (it lights when low)
        ldr r2, =1000000        @ a million rounds of 3 cycles
wait:
        subs r2, #1
        bne wait
        b loop
";

/// The crystal and the PLL bring the chip to 72 MHz; SysTick then
/// interrupts every 0.2 s and its handler toggles the LED (exercise 38).
pub const STM32_CLOCK_ASM: &str = "@ STM32F103 (Blue Pill): 72 MHz clock, and SysTick blinks PC13
        .syntax unified
        .word _estack, main
        .space 13 * 4
        .word tick              @ exception 15: SysTick

        .thumb_func
main:
        ldr r0, =FLASH_ACR
        movs r1, #0x12
        str r1, [r0]            @ two flash wait states, before the speed
        ldr r4, =RCC_BASE
        ldr r1, [r4, #RCC_CR - RCC_BASE]
        orr r1, #RCC_CR_HSEON
        str r1, [r4, #RCC_CR - RCC_BASE]
1:      ldr r1, [r4, #RCC_CR - RCC_BASE]
        tst r1, #RCC_CR_HSERDY
        beq 1b                  @ wait for the 8 MHz crystal
        ldr r1, =0x001D0400     @ PLL: crystal x 9, APB1 at half speed
        str r1, [r4, #RCC_CFGR - RCC_BASE]
        ldr r1, [r4, #RCC_CR - RCC_BASE]
        orr r1, #RCC_CR_PLLON
        str r1, [r4, #RCC_CR - RCC_BASE]
1:      ldr r1, [r4, #RCC_CR - RCC_BASE]
        tst r1, #RCC_CR_PLLRDY
        beq 1b                  @ wait for the PLL
        ldr r1, [r4, #RCC_CFGR - RCC_BASE]
        orr r1, #2
        str r1, [r4, #RCC_CFGR - RCC_BASE]
1:      ldr r1, [r4, #RCC_CFGR - RCC_BASE]
        and r1, #RCC_CFGR_SWS
        cmp r1, #8
        bne 1b                  @ the PLL is the system clock: 72 MHz

        movs r1, #RCC_APB2ENR_IOPCEN
        str r1, [r4, #RCC_APB2ENR - RCC_BASE]
        ldr r0, =GPIOC_CRH
        ldr r1, =0x44244444
        str r1, [r0]            @ PC13 is a push-pull output

        ldr r0, =STK_LOAD
        ldr r1, =72000000 / 5 - 1
        str r1, [r0]            @ 14 400 000 cycles = 0.2 s
        ldr r0, =STK_VAL
        str r1, [r0]            @ start from the beginning
        ldr r0, =STK_CTRL
        movs r1, #7
        str r1, [r0]            @ on, with its interrupt, at 72 MHz
sleep:
        wfi                     @ sleep until an interrupt
        b sleep

        .thumb_func
tick:
        ldr r0, =GPIOC_ODR
        ldr r1, [r0]
        eor r1, #1 << 13
        str r1, [r0]            @ toggle the LED
        bx lr
";

/// A button on PA0 raises an external interrupt; the handler counts the
/// presses in the SRAM and shows the count on PA1 to PA4 (exercise 38).
pub const STM32_BUTTON_ASM: &str =
    "@ STM32F103 (Blue Pill): a button on PA0 counts on the LEDs PA1 to PA4
        .syntax unified
        .word _estack, main
        .space 20 * 4
        .word button            @ exception 22: EXTI0 (interrupt 6)

        .bss
count:  .space 4                @ a variable in the SRAM

        .text
        .thumb_func
main:
        ldr r0, =RCC_APB2ENR
        movs r1, #RCC_APB2ENR_IOPAEN | RCC_APB2ENR_AFIOEN
        str r1, [r0]            @ clocks of port A and AFIO
        ldr r4, =GPIOA_BASE
        ldr r1, =0x44422228
        str r1, [r4, #GPIOx_CRL] @ PA1..PA4 outputs, PA0 input with pull
        movs r1, #1
        str r1, [r4, #GPIOx_ODR] @ the pull of PA0 goes up
        ldr r0, =EXTI_FTSR
        str r1, [r0]            @ line 0: on the falling edge
        ldr r0, =EXTI_IMR
        str r1, [r0]
        ldr r0, =NVIC_ISER0
        movs r1, #1 << EXTI0_IRQn
        str r1, [r0]            @ let the interrupt through
sleep:
        wfi
        b sleep

        .thumb_func
button:
        ldr r0, =EXTI_PR
        movs r1, #1
        str r1, [r0]            @ clear the request by writing one
        ldr r0, =count
        ldr r1, [r0]
        adds r1, #1
        str r1, [r0]
        and r1, #15
        lsls r1, #1             @ the count on bits 1 to 4
        orr r1, #1              @ keep the pull-up of PA0
        ldr r0, =GPIOA_ODR
        str r1, [r0]
        dsb
        bx lr
";

pub(super) fn pins() -> Vec<PinId> {
    io::pins().collect()
}

/// The pins at 3.3 V.
pub(super) fn pin_bus(limit: usize) -> DigitalPins {
    DigitalPins::new(3.3, limit).with_thresholds(Thresholds::stm32(3.3))
}

/// The flash image of a program and, for assembly, its line map.
pub(super) enum Loaded {
    Program(Vec<u8>, Vec<(u32, usize)>),
    Errors(Vec<AsmError>),
}

pub(super) fn load_program(p: &cc_doc::Program) -> Result<Loaded> {
    match p {
        cc_doc::Program::Asm { text } => Ok(match asm::assemble(text, &io::TARGET) {
            Ok(p) => {
                let lines = p.listing.iter().map(|l| (l.address, l.line)).collect();
                Loaded::Program(p.image, lines)
            }
            Err(e) => Loaded::Errors(e),
        }),
        cc_doc::Program::Hex { text } => {
            let image = parse_intel_hex_at(text, io::FLASH_BASE)
                .map_err(|e| EngineError::InvalidParams(e.to_string()))?;
            if image.len() > io::FLASH_BYTES {
                return Err(EngineError::InvalidParams(format!(
                    "the image of {} bytes does not fit in the 64 KiB flash",
                    image.len()
                )));
            }
            Ok(Loaded::Program(image, Vec::new()))
        }
    }
}

pub(super) fn assemble(source: &str) -> Value {
    match asm::assemble(source, &io::TARGET) {
        Ok(p) => {
            let listing: Vec<Value> = p
                .listing
                .iter()
                .map(|l| {
                    let bytes: String = l.bytes.iter().map(|b| format!("{b:02x}")).collect();
                    json!({ "line": l.line, "address": l.address, "bytes": bytes })
                })
                .collect();
            json!({
                "ok": true,
                "errors": [],
                "bytes": p.image.len(),
                "hex": write_intel_hex_at(&p.image, io::FLASH_BASE),
                "labels": p.labels,
                "listing": listing,
            })
        }
        Err(errors) => json!({ "ok": false, "errors": errors_json(&errors) }),
    }
}

pub(super) fn disassemble(p: &cc_doc::Program) -> Result<Value> {
    let mut image = match load_program(p)? {
        Loaded::Program(i, _) => i,
        Loaded::Errors(e) => {
            return Err(EngineError::InvalidParams(super::mcu::errors_text(&e)));
        }
    };
    // Without the erased end, to a full halfword.
    let used = image.iter().rposition(|b| *b != 0xFF).map_or(0, |k| k + 1);
    image.truncate(used.next_multiple_of(2));
    let lines: Vec<Value> = asm::disassemble(&image, io::FLASH_BASE)
        .into_iter()
        .map(|l| json!({ "address": l.address, "text": l.text }))
        .collect();
    Ok(json!({ "lines": lines }))
}

/// What only the STM32 has, for the state of a run.
pub(super) fn state(
    run: &McuRun,
    c: &Stm32f103,
    out: &mut Map<String, Value>,
    memory: Option<&Value>,
) -> Result<()> {
    let core = c.core();
    let pc = core.pc();
    out.insert("pc".into(), json!(pc));
    out.insert("line".into(), json!(run.line(pc)));
    let next = c.op(pc).map(|op| instr::text(&op, pc, core.it_condition()));
    out.insert("next".into(), json!(next));
    let registers: Vec<u32> = (0..15).map(|r| core.register(r)).chain([pc]).collect();
    out.insert("sp".into(), json!(core.register(instr::SP)));
    out.insert("registers".into(), json!(registers));
    let (msp, psp) = core.stack_pointers();
    out.insert("msp".into(), json!(msp));
    out.insert("psp".into(), json!(psp));
    // N Z C V Q, a dash for each clear flag.
    let flags: String = ['N', 'Z', 'C', 'V', 'Q']
        .iter()
        .zip((27..32).rev())
        .map(|(ch, k)| if core.flags() >> k & 1 != 0 { *ch } else { '-' })
        .collect();
    out.insert("flags".into(), json!(flags));
    let mut ports = Map::new();
    for (k, name) in ["A", "B", "C"].into_iter().enumerate() {
        let (crl, crh, odr) = c.port(k as u8);
        // What the pins read, whatever their mode.
        let idr = io::pins()
            .filter(|p| usize::from(p.0 / 16) == k)
            .filter(|p| run.pins.read(*p) == cc_mcu_vsm::Logic::High)
            .fold(0u32, |v, p| v | 1 << (p.0 % 16));
        ports.insert(
            name.into(),
            json!({ "crl": crl, "crh": crh, "odr": odr, "idr": idr }),
        );
    }
    out.insert("ports".into(), Value::Object(ports));
    let clocks = c.clocks();
    let (pclk1, pclk2) = clocks.pclk();
    out.insert(
        "clocks".into(),
        json!({
            "source": clocks.source(),
            "sysclk": clocks.sysclk(),
            "hclk": clocks.hclk(),
            "pclk1": pclk1,
            "pclk2": pclk2,
            "wait_states": clocks.wait_states(),
        }),
    );
    let name = |n: &u8| exception_name(*n, &io::IRQS);
    let names = |list: Vec<u8>| list.iter().map(name).collect::<Vec<_>>();
    let running = core.exception();
    out.insert(
        "interrupts".into(),
        json!({
            "running": (running != 0).then(|| name(&running)),
            "active": names(core.nvic.active()),
            "pending": names(core.nvic.pending()),
            "enabled": names(core.nvic.enabled()),
        }),
    );
    let systick = &core.nvic.systick;
    out.insert(
        "systick".into(),
        json!({
            "enabled": systick.enabled,
            "interrupt": systick.interrupt,
            "reload": systick.reload,
            "value": systick.count(core.cycles()),
            "divisor": if systick.core_clock { 1 } else { 8 },
        }),
    );
    out.insert("notes".into(), json!(c.notes()));
    out.insert("resets".into(), json!(core.resets()));
    if let Some(m) = memory {
        let get = |k: &str| m.get(k).and_then(Value::as_u64).unwrap_or(0);
        let (from, count) = (get("from"), get("count"));
        let bytes = u32::try_from(from)
            .ok()
            .zip(usize::try_from(count).ok())
            .and_then(|(a, n)| c.memory(a, n))
            .ok_or_else(|| {
                EngineError::InvalidParams(format!(
                    "{count} bytes from {from:#010x} are not all in the flash (0x08000000 to \
                     0x0800ffff) or the SRAM (0x20000000 to 0x20004fff)"
                ))
            })?;
        out.insert("memory".into(), json!({ "from": from, "bytes": bytes }));
    }
    Ok(())
}
