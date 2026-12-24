//! Names of the STM32F103C8: registers with their addresses, reset values
//! and fields, interrupt requests, memory and pins, from the public
//! STM32F10x Reference Manual (ST RM0008), the STM32F10x Programming Manual
//! (ST PM0056) and the STM32F103x8/xB datasheet (ST DS5319).

use crate::PinId;
use crate::cortex_m::asm::Target;
use crate::cortex_m::nvic::CORE_REGISTERS;

pub const FLASH_BASE: u32 = 0x0800_0000;
/// 64 KiB of flash.
pub const FLASH_BYTES: usize = 64 * 1024;
pub const SRAM_BASE: u32 = 0x2000_0000;
/// 20 KiB of SRAM.
pub const SRAM_BYTES: usize = 20 * 1024;
/// The first address after the SRAM: the usual initial stack pointer.
pub const RAM_END: u32 = SRAM_BASE + SRAM_BYTES as u32;

/// This chip for the assembler.
pub const TARGET: Target = Target {
    flash: FLASH_BASE,
    flash_bytes: FLASH_BYTES,
    ram: SRAM_BASE,
    ram_bytes: SRAM_BYTES,
    symbol,
};

pub const AFIO: u32 = 0x4001_0000;
pub const EXTI: u32 = 0x4001_0400;
/// GPIOA; the other ports follow every 0x400.
pub const GPIOA: u32 = 0x4001_0800;
pub const RCC: u32 = 0x4002_1000;
pub const FLASH_IF: u32 = 0x4002_2000;
pub const DBGMCU: u32 = 0xE004_2000;

/// GPIO ports of the chip: A to D (only the crystal pins of D exist).
pub const PORTS: u8 = 4;

/// One register: name, offset in its block, reset value, fields as
/// `NAME:bit` or `NAME:bit:width`.
pub type Register = (&'static str, u32, u32, &'static str);

pub const RCC_REGISTERS: [Register; 10] = [
    (
        "CR",
        0x00,
        0x83,
        "HSION:0 HSIRDY:1 HSITRIM:3:5 HSICAL:8:8 HSEON:16 HSERDY:17 HSEBYP:18 CSSON:19 PLLON:24 PLLRDY:25",
    ),
    (
        "CFGR",
        0x04,
        0,
        "SW:0:2 SWS:2:2 HPRE:4:4 PPRE1:8:3 PPRE2:11:3 ADCPRE:14:2 PLLSRC:16 PLLXTPRE:17 PLLMUL:18:4 PLLMULL:18:4 USBPRE:22 MCO:24:3 SW_HSI:0:0 SW_HSE:0 SW_PLL:1 SWS_HSE:2 SWS_PLL:3",
    ),
    (
        "CIR",
        0x08,
        0,
        "LSIRDYF:0 LSERDYF:1 HSIRDYF:2 HSERDYF:3 PLLRDYF:4 CSSF:7 LSIRDYIE:8 LSERDYIE:9 HSIRDYIE:10 HSERDYIE:11 PLLRDYIE:12 LSIRDYC:16 LSERDYC:17 HSIRDYC:18 HSERDYC:19 PLLRDYC:20 CSSC:23",
    ),
    (
        "APB2RSTR",
        0x0C,
        0,
        "AFIORST:0 IOPARST:2 IOPBRST:3 IOPCRST:4 IOPDRST:5 IOPERST:6 ADC1RST:9 ADC2RST:10 TIM1RST:11 SPI1RST:12 USART1RST:14",
    ),
    (
        "APB1RSTR",
        0x10,
        0,
        "TIM2RST:0 TIM3RST:1 TIM4RST:2 WWDGRST:11 SPI2RST:14 USART2RST:17 USART3RST:18 I2C1RST:21 I2C2RST:22 USBRST:23 CANRST:25 BKPRST:27 PWRRST:28",
    ),
    ("AHBENR", 0x14, 0x14, "DMA1EN:0 SRAMEN:2 FLITFEN:4 CRCEN:6"),
    (
        "APB2ENR",
        0x18,
        0,
        "AFIOEN:0 IOPAEN:2 IOPBEN:3 IOPCEN:4 IOPDEN:5 IOPEEN:6 ADC1EN:9 ADC2EN:10 TIM1EN:11 SPI1EN:12 USART1EN:14",
    ),
    (
        "APB1ENR",
        0x1C,
        0,
        "TIM2EN:0 TIM3EN:1 TIM4EN:2 WWDGEN:11 SPI2EN:14 USART2EN:17 USART3EN:18 I2C1EN:21 I2C2EN:22 USBEN:23 CANEN:25 BKPEN:27 PWREN:28",
    ),
    (
        "BDCR",
        0x20,
        0,
        "LSEON:0 LSERDY:1 LSEBYP:2 RTCSEL:8:2 RTCEN:15 BDRST:16",
    ),
    (
        "CSR",
        0x24,
        0x0C00_0000,
        "LSION:0 LSIRDY:1 RMVF:24 PINRSTF:26 PORRSTF:27 SFTRSTF:28 IWDGRSTF:29 WWDGRSTF:30 LPWRRSTF:31",
    ),
];

pub const FLASH_REGISTERS: [Register; 8] = [
    (
        "ACR",
        0x00,
        0x30,
        "LATENCY:0:3 HLFCYA:3 PRFTBE:4 PRFTBS:5 LATENCY_1:0 LATENCY_2:1",
    ),
    ("KEYR", 0x04, 0, ""),
    ("OPTKEYR", 0x08, 0, ""),
    ("SR", 0x0C, 0, "BSY:0 PGERR:2 WRPRTERR:4 EOP:5"),
    (
        "CR",
        0x10,
        0x80,
        "PG:0 PER:1 MER:2 OPTPG:4 OPTER:5 STRT:6 LOCK:7 OPTWRE:9 ERRIE:10 EOPIE:12",
    ),
    ("AR", 0x14, 0, ""),
    ("OBR", 0x1C, 0x03FF_FFFC, "OPTERR:0 RDPRT:1"),
    ("WRPR", 0x20, 0xFFFF_FFFF, ""),
];

pub const GPIO_REGISTERS: [Register; 7] = [
    (
        "CRL",
        0x00,
        0x4444_4444,
        "MODE0:0:2 CNF0:2:2 MODE1:4:2 CNF1:6:2 MODE2:8:2 CNF2:10:2 MODE3:12:2 CNF3:14:2 MODE4:16:2 CNF4:18:2 MODE5:20:2 CNF5:22:2 MODE6:24:2 CNF6:26:2 MODE7:28:2 CNF7:30:2",
    ),
    (
        "CRH",
        0x04,
        0x4444_4444,
        "MODE8:0:2 CNF8:2:2 MODE9:4:2 CNF9:6:2 MODE10:8:2 CNF10:10:2 MODE11:12:2 CNF11:14:2 MODE12:16:2 CNF12:18:2 MODE13:20:2 CNF13:22:2 MODE14:24:2 CNF14:26:2 MODE15:28:2 CNF15:30:2",
    ),
    (
        "IDR",
        0x08,
        0,
        "IDR0:0 IDR1:1 IDR2:2 IDR3:3 IDR4:4 IDR5:5 IDR6:6 IDR7:7 IDR8:8 IDR9:9 IDR10:10 IDR11:11 IDR12:12 IDR13:13 IDR14:14 IDR15:15",
    ),
    (
        "ODR",
        0x0C,
        0,
        "ODR0:0 ODR1:1 ODR2:2 ODR3:3 ODR4:4 ODR5:5 ODR6:6 ODR7:7 ODR8:8 ODR9:9 ODR10:10 ODR11:11 ODR12:12 ODR13:13 ODR14:14 ODR15:15",
    ),
    (
        "BSRR",
        0x10,
        0,
        "BS0:0 BS1:1 BS2:2 BS3:3 BS4:4 BS5:5 BS6:6 BS7:7 BS8:8 BS9:9 BS10:10 BS11:11 BS12:12 BS13:13 BS14:14 BS15:15 BR0:16 BR1:17 BR2:18 BR3:19 BR4:20 BR5:21 BR6:22 BR7:23 BR8:24 BR9:25 BR10:26 BR11:27 BR12:28 BR13:29 BR14:30 BR15:31",
    ),
    (
        "BRR",
        0x14,
        0,
        "BR0:0 BR1:1 BR2:2 BR3:3 BR4:4 BR5:5 BR6:6 BR7:7 BR8:8 BR9:9 BR10:10 BR11:11 BR12:12 BR13:13 BR14:14 BR15:15",
    ),
    ("LCKR", 0x18, 0, "LCKK:16"),
];

pub const AFIO_REGISTERS: [Register; 7] = [
    ("EVCR", 0x00, 0, "PIN:0:4 PORT:4:3 EVOE:7"),
    (
        "MAPR",
        0x04,
        0,
        "SPI1_REMAP:0 I2C1_REMAP:1 USART1_REMAP:2 USART2_REMAP:3 USART3_REMAP:4:2 TIM1_REMAP:6:2 TIM2_REMAP:8:2 TIM3_REMAP:10:2 TIM4_REMAP:12 CAN_REMAP:13:2 PD01_REMAP:15 SWJ_CFG:24:3 SWJ_CFG_NOJNTRST:24 SWJ_CFG_JTAGDISABLE:25 SWJ_CFG_DISABLE:26",
    ),
    (
        "EXTICR1",
        0x08,
        0,
        "EXTI0:0:4 EXTI1:4:4 EXTI2:8:4 EXTI3:12:4",
    ),
    (
        "EXTICR2",
        0x0C,
        0,
        "EXTI4:0:4 EXTI5:4:4 EXTI6:8:4 EXTI7:12:4",
    ),
    (
        "EXTICR3",
        0x10,
        0,
        "EXTI8:0:4 EXTI9:4:4 EXTI10:8:4 EXTI11:12:4",
    ),
    (
        "EXTICR4",
        0x14,
        0,
        "EXTI12:0:4 EXTI13:4:4 EXTI14:8:4 EXTI15:12:4",
    ),
    ("MAPR2", 0x1C, 0, ""),
];

/// The lines of EXTI are fields of each register: `EXTI_IMR_MR0`…
pub const EXTI_REGISTERS: [(&str, u32, &str); 6] = [
    ("IMR", 0x00, "MR"),
    ("EMR", 0x04, "MR"),
    ("RTSR", 0x08, "TR"),
    ("FTSR", 0x0C, "TR"),
    ("SWIER", 0x10, "SWIER"),
    ("PR", 0x14, "PR"),
];
/// External interrupt lines: 16 pins, PVD, RTC alarm, USB wake-up.
pub const EXTI_LINES: u32 = 19;

/// Peripherals of the chip that are not modelled yet: name, first address,
/// size of the register block.
pub const OTHERS: [(&str, u32, u32); 25] = [
    ("TIM2", 0x4000_0000, 0x400),
    ("TIM3", 0x4000_0400, 0x400),
    ("TIM4", 0x4000_0800, 0x400),
    ("RTC", 0x4000_2800, 0x400),
    ("WWDG", 0x4000_2C00, 0x400),
    ("IWDG", 0x4000_3000, 0x400),
    ("SPI2", 0x4000_3800, 0x400),
    ("USART2", 0x4000_4400, 0x400),
    ("USART3", 0x4000_4800, 0x400),
    ("I2C1", 0x4000_5400, 0x400),
    ("I2C2", 0x4000_5800, 0x400),
    ("USB", 0x4000_5C00, 0x400),
    ("USB/CAN SRAM", 0x4000_6000, 0x400),
    ("CAN", 0x4000_6400, 0x400),
    ("BKP", 0x4000_6C00, 0x400),
    ("PWR", 0x4000_7000, 0x400),
    ("ADC1", 0x4001_2400, 0x400),
    ("ADC2", 0x4001_2800, 0x400),
    ("TIM1", 0x4001_2C00, 0x400),
    ("SPI1", 0x4001_3000, 0x400),
    ("USART1", 0x4001_3800, 0x400),
    ("DMA1", 0x4002_0000, 0x400),
    ("CRC", 0x4002_3000, 0x400),
    ("the boot loader", 0x1FFF_F000, 0x800),
    ("the option bytes", 0x1FFF_F800, 0x10),
];

/// Interrupt requests, in the order of their numbers.
pub const IRQS: [&str; 43] = [
    "WWDG",
    "PVD",
    "TAMPER",
    "RTC",
    "FLASH",
    "RCC",
    "EXTI0",
    "EXTI1",
    "EXTI2",
    "EXTI3",
    "EXTI4",
    "DMA1_Channel1",
    "DMA1_Channel2",
    "DMA1_Channel3",
    "DMA1_Channel4",
    "DMA1_Channel5",
    "DMA1_Channel6",
    "DMA1_Channel7",
    "ADC1_2",
    "USB_HP_CAN1_TX",
    "USB_LP_CAN1_RX0",
    "CAN1_RX1",
    "CAN1_SCE",
    "EXTI9_5",
    "TIM1_BRK",
    "TIM1_UP",
    "TIM1_TRG_COM",
    "TIM1_CC",
    "TIM2",
    "TIM3",
    "TIM4",
    "I2C1_EV",
    "I2C1_ER",
    "I2C2_EV",
    "I2C2_ER",
    "SPI1",
    "SPI2",
    "USART1",
    "USART2",
    "USART3",
    "EXTI15_10",
    "RTC_Alarm",
    "USBWakeUp",
];
pub const IRQ_RCC: u8 = 5;

/// The IRQ number of an external interrupt line 0..=15.
pub fn exti_irq(line: u32) -> u8 {
    match line {
        0..=4 => 6 + line as u8,
        5..=9 => 23,
        _ => 40,
    }
}

/// The blocks of registers: prefix, first address, registers.
const BLOCKS: [(&str, u32, &[Register]); 3] = [
    ("RCC", RCC, &RCC_REGISTERS),
    ("FLASH", FLASH_IF, &FLASH_REGISTERS),
    ("AFIO", AFIO, &AFIO_REGISTERS),
];

/// First address of GPIO port `k` (0 = A).
pub fn port_base(k: u8) -> u32 {
    GPIOA + u32::from(k) * 0x400
}

pub fn port_letter(k: u8) -> char {
    char::from(b'A' + k.min(25))
}

/// The name of a register address, such as `GPIOC_CRH`.
pub fn register_name(address: u32) -> Option<String> {
    let find = |set: &[Register], off: u32| set.iter().find(|r| r.1 == off).map(|r| r.0);
    for (block, base, set) in BLOCKS {
        if let Some(n) = address.checked_sub(base).and_then(|off| find(set, off)) {
            return Some(format!("{block}_{n}"));
        }
    }
    if let Some(off) = address.checked_sub(EXTI)
        && let Some(r) = EXTI_REGISTERS.iter().find(|r| r.1 == off)
    {
        return Some(format!("EXTI_{}", r.0));
    }
    for k in 0..PORTS {
        if let Some(n) = address
            .checked_sub(port_base(k))
            .and_then(|off| find(&GPIO_REGISTERS, off))
        {
            return Some(format!("GPIO{}_{n}", port_letter(k)));
        }
    }
    CORE_REGISTERS
        .iter()
        .find(|r| r.1 == address)
        .map(|r| r.0.to_owned())
}

/// The mask or the lowest bit (`position`) of a field in a field list.
fn field(fields: &str, name: &str, position: bool) -> Option<i64> {
    for f in fields.split(' ') {
        let mut p = f.split(':');
        if p.next() != Some(name) {
            continue;
        }
        let bit: u32 = p.next()?.parse().ok()?;
        let width: u32 = p.next().map_or(Some(1), |w| w.parse().ok())?;
        return Some(if position {
            i64::from(bit)
        } else {
            ((1i64 << width) - 1) << bit
        });
    }
    None
}

/// A register or one of its fields after the block name: `CRH`,
/// `CRH_MODE13`.
fn in_block(set: &[Register], base: u32, rest: &str, position: bool) -> Option<i64> {
    set.iter().find_map(|(name, off, _, fields)| {
        let after = rest.strip_prefix(name)?;
        if after.is_empty() {
            return (!position).then_some(i64::from(base + off));
        }
        field(fields, after.strip_prefix('_')?, position)
    })
}

/// The value of a predefined name:
/// * registers by address (`RCC_APB2ENR`, `GPIOC_CRH`, `EXTI_PR`,
///   `STK_CTRL`, `NVIC_ISER0`, `SCB_VTOR`), and by offset in any GPIO port
///   (`GPIOx_BSRR`);
/// * their fields as masks (`RCC_APB2ENR_IOPCEN`, `GPIO_CRH_MODE13`,
///   `EXTI_IMR_MR0`), and with `_Pos` the number of their lowest bit;
/// * blocks (`GPIOC_BASE`), memory (`FLASH_BASE`, `SRAM_BASE`, `_estack`);
/// * interrupt request numbers (`EXTI0_IRQn`).
pub fn symbol(name: &str) -> Option<i64> {
    let fixed = match name {
        "FLASH_BASE" => FLASH_BASE,
        "SRAM_BASE" => SRAM_BASE,
        "_estack" => RAM_END,
        "AFIO_BASE" => AFIO,
        "EXTI_BASE" => EXTI,
        "RCC_BASE" => RCC,
        "DBGMCU_IDCODE" => DBGMCU,
        _ => 0,
    };
    if fixed != 0 {
        return Some(i64::from(fixed));
    }
    if let Some(irq) = name.strip_suffix("_IRQn") {
        return IRQS.iter().position(|n| *n == irq).map(|k| k as i64);
    }
    let (name, position) = match name.strip_suffix("_Pos") {
        Some(n) => (n, true),
        None => (name, false),
    };
    for (block, base, set) in BLOCKS {
        if let Some(rest) = name.strip_prefix(block).and_then(|n| n.strip_prefix('_')) {
            return in_block(set, base, rest, position);
        }
    }
    if let Some(rest) = name.strip_prefix("EXTI_") {
        return EXTI_REGISTERS.iter().find_map(|(reg, off, line)| {
            let after = rest.strip_prefix(reg)?;
            if after.is_empty() {
                return (!position).then_some(i64::from(EXTI + off));
            }
            let n: u32 = after.strip_prefix('_')?.strip_prefix(line)?.parse().ok()?;
            (n < EXTI_LINES).then(|| if position { i64::from(n) } else { 1 << n })
        });
    }
    if let Some(rest) = name.strip_prefix("GPIO") {
        if let Some(reg) = rest.strip_prefix("x_") {
            return in_block(&GPIO_REGISTERS, 0, reg, position);
        }
        if let Some(reg) = rest.strip_prefix('_') {
            // Fields only: a bare register name needs its port.
            return if reg.contains('_') {
                in_block(&GPIO_REGISTERS, 0, reg, position)
            } else {
                None
            };
        }
        let k = (0..PORTS).find(|k| rest.starts_with(port_letter(*k)))?;
        let reg = rest.get(1..)?.strip_prefix('_')?;
        if reg == "BASE" {
            return Some(i64::from(port_base(k)));
        }
        return in_block(&GPIO_REGISTERS, port_base(k), reg, position);
    }
    CORE_REGISTERS.iter().find_map(|(reg, address, fields)| {
        let after = name.strip_prefix(reg)?;
        if after.is_empty() {
            return (!position).then_some(i64::from(*address));
        }
        field(fields, after.strip_prefix('_')?, position)
    })
}

/// Name of a pin: `PA0`, `PC13`. Pins are numbered 16 to a port.
pub fn pin_name(pin: PinId) -> String {
    let port = u8::try_from(pin.0 / 16).unwrap_or(25);
    format!("P{}{}", port_letter(port), pin.0 % 16)
}

/// Whether the 48-pin package brings a pin out as general I/O. PD0 and PD1
/// carry the crystal.
pub fn has_pin(pin: PinId) -> bool {
    matches!(pin.0, 0..=31 | 45..=47)
}

/// The pin named `PA0` (any case), when the chip has it.
pub fn pin_by_name(name: &str) -> Option<PinId> {
    let n = name.trim().to_ascii_uppercase();
    let rest = n.strip_prefix('P')?;
    let port = (0..PORTS).find(|k| rest.starts_with(port_letter(*k)))?;
    let bit: u16 = rest.get(1..)?.parse().ok()?;
    let pin = PinId(u16::from(port) * 16 + bit);
    (bit < 16 && has_pin(pin)).then_some(pin)
}

/// Every general I/O pin, port by port.
pub fn pins() -> impl Iterator<Item = PinId> {
    (0..u16::from(PORTS) * 16)
        .map(PinId)
        .filter(|p| has_pin(*p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_their_values() {
        for (name, v) in [
            ("RCC_APB2ENR", 0x4002_1018),
            ("RCC_APB2ENR_IOPCEN", 0x10),
            ("RCC_CFGR_PLLMULL", 0x3C_0000),
            ("RCC_CFGR_PLLMULL_Pos", 18),
            ("GPIOC_BASE", 0x4001_1000),
            ("GPIOC_CRH", 0x4001_1004),
            ("GPIOx_BSRR", 0x10),
            ("GPIO_CRH_MODE13", 0x30_0000),
            ("GPIOC_BSRR_BR13", 1 << 29),
            ("EXTI_PR", 0x4001_0414),
            ("EXTI_IMR_MR0", 1),
            ("EXTI_IMR_MR13_Pos", 13),
            ("EXTI0_IRQn", 6),
            ("EXTI15_10_IRQn", 40),
            ("STK_CTRL_TICKINT", 2),
            ("SYST_CSR", 0xE000_E010),
            ("NVIC_ISER1", 0xE000_E104),
            ("SCB_AIRCR_SYSRESETREQ", 4),
            ("AFIO_MAPR_SWJ_CFG_JTAGDISABLE", 1 << 25),
            ("FLASH_ACR_LATENCY_2", 2),
            ("_estack", 0x2000_5000),
        ] {
            assert_eq!(symbol(name), Some(v), "{name}");
        }
        for name in [
            "",
            "GPIO",
            "GPIO_CRH",
            "GPIOE_CRH",
            "GPIOx",
            "RCC_",
            "RCC_CR_X",
            "RCC_CR_Pos",
            "EXTI_IMR_MR19",
            "X_IRQn",
            "_Pos",
        ] {
            assert_eq!(symbol(name), None, "{name}");
        }
        assert_eq!(register_name(0x4001_1004).as_deref(), Some("GPIOC_CRH"));
        assert_eq!(register_name(0x4002_1000).as_deref(), Some("RCC_CR"));
        assert_eq!(register_name(0x4002_1028), None);
    }

    #[test]
    fn pins_have_names() {
        assert_eq!(pins().count(), 35);
        for p in pins() {
            assert_eq!(pin_by_name(&pin_name(p)), Some(p));
        }
        for bad in ["PC0", "PD0", "PA16", "PE1", "A0", "P", "PA", "PÄ1", ""] {
            assert_eq!(pin_by_name(bad), None, "{bad}");
        }
        assert_eq!(IRQS.get(usize::from(exti_irq(7))), Some(&"EXTI9_5"));
    }
}
