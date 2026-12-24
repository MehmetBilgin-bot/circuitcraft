//! Exceptions of the Cortex-M3: the nested vectored interrupt controller,
//! the system handler priorities, SysTick, the system control block and the
//! cycle counter of the DWT, from the ARMv7-M Architecture Reference Manual
//! (ARM DDI 0403, part B) and the Cortex-M3 Technical Reference Manual.

use super::Trap;
use super::instr::Size;

pub const NMI: u8 = 2;
pub const HARD_FAULT: u8 = 3;
pub const SVCALL: u8 = 11;
pub const PENDSV: u8 = 14;
pub const SYSTICK: u8 = 15;
/// Exception number of interrupt request 0.
pub const IRQ0: u8 = 16;
/// Exception numbers handled: 16 of the core and 48 interrupt requests.
pub const EXCEPTIONS: u8 = 64;

/// Start and end of the private peripheral bus (system control space).
pub const PPB_START: u32 = 0xE000_0000;
pub const PPB_END: u32 = 0xE004_0000;

const DWT_CTRL: u32 = 0xE000_1000;
const DWT_CYCCNT: u32 = 0xE000_1004;
const ICTR: u32 = 0xE000_E004;
const ACTLR: u32 = 0xE000_E008;
pub const SYST_CSR: u32 = 0xE000_E010;
pub const SYST_RVR: u32 = 0xE000_E014;
pub const SYST_CVR: u32 = 0xE000_E018;
const SYST_CALIB: u32 = 0xE000_E01C;
const ISER: u32 = 0xE000_E100;
const ICER: u32 = 0xE000_E180;
const ISPR: u32 = 0xE000_E200;
const ICPR: u32 = 0xE000_E280;
const IABR: u32 = 0xE000_E300;
const IPR: u32 = 0xE000_E400;
const CPUID: u32 = 0xE000_ED00;
const ICSR: u32 = 0xE000_ED04;
const VTOR: u32 = 0xE000_ED08;
const AIRCR: u32 = 0xE000_ED0C;
const SCR: u32 = 0xE000_ED10;
const CCR: u32 = 0xE000_ED14;
const SHPR1: u32 = 0xE000_ED18;
const SHCSR: u32 = 0xE000_ED24;
const CFSR: u32 = 0xE000_ED28;
const AFSR: u32 = 0xE000_ED3C;
const MPU_TYPE: u32 = 0xE000_ED90;
const DEMCR: u32 = 0xE000_EDFC;
const STIR: u32 = 0xE000_EF00;

/// CCR bits.
const USERSETMPEND: u32 = 1 << 1;
pub const UNALIGN_TRP: u32 = 1 << 3;
pub const DIV_0_TRP: u32 = 1 << 4;
pub const STKALIGN: u32 = 1 << 9;

/// SCR bits.
pub const SLEEPONEXIT: u32 = 1 << 1;
pub const SLEEPDEEP: u32 = 1 << 2;
const SEVONPEND: u32 = 1 << 4;

/// Registers of the core by name, with their fields (`NAME:bit` or
/// `NAME:bit:width`), for the assembler. SysTick has ARM's names and the
/// STM32 programming manual's.
pub const CORE_REGISTERS: [(&str, u32, &str); 33] = [
    (
        "SYST_CSR",
        SYST_CSR,
        "ENABLE:0 TICKINT:1 CLKSOURCE:2 COUNTFLAG:16",
    ),
    ("SYST_RVR", SYST_RVR, ""),
    ("SYST_CVR", SYST_CVR, ""),
    ("SYST_CALIB", SYST_CALIB, ""),
    (
        "STK_CTRL",
        SYST_CSR,
        "ENABLE:0 TICKINT:1 CLKSOURCE:2 COUNTFLAG:16",
    ),
    ("STK_LOAD", SYST_RVR, ""),
    ("STK_VAL", SYST_CVR, ""),
    ("STK_CALIB", SYST_CALIB, ""),
    ("NVIC_ISER0", ISER, ""),
    ("NVIC_ISER1", ISER + 4, ""),
    ("NVIC_ICER0", ICER, ""),
    ("NVIC_ICER1", ICER + 4, ""),
    ("NVIC_ISPR0", ISPR, ""),
    ("NVIC_ISPR1", ISPR + 4, ""),
    ("NVIC_ICPR0", ICPR, ""),
    ("NVIC_ICPR1", ICPR + 4, ""),
    ("NVIC_IABR0", IABR, ""),
    ("NVIC_IABR1", IABR + 4, ""),
    ("NVIC_IPR0", IPR, ""),
    ("NVIC_STIR", STIR, ""),
    ("SCB_CPUID", CPUID, ""),
    (
        "SCB_ICSR",
        ICSR,
        "VECTACTIVE:0:9 RETTOBASE:11 VECTPENDING:12:9 ISRPENDING:22 PENDSTCLR:25 PENDSTSET:26 PENDSVCLR:27 PENDSVSET:28 NMIPENDSET:31",
    ),
    ("SCB_VTOR", VTOR, ""),
    (
        "SCB_AIRCR",
        AIRCR,
        "VECTCLRACTIVE:1 SYSRESETREQ:2 PRIGROUP:8:3 ENDIANESS:15 VECTKEY:16:16",
    ),
    ("SCB_SCR", SCR, "SLEEPONEXIT:1 SLEEPDEEP:2 SEVONPEND:4"),
    (
        "SCB_CCR",
        CCR,
        "NONBASETHRDENA:0 USERSETMPEND:1 UNALIGN_TRP:3 DIV_0_TRP:4 BFHFNMIGN:8 STKALIGN:9",
    ),
    ("SCB_SHPR1", SHPR1, ""),
    ("SCB_SHPR2", SHPR1 + 4, ""),
    ("SCB_SHPR3", SHPR1 + 8, ""),
    (
        "SCB_SHCSR",
        SHCSR,
        "MEMFAULTENA:16 BUSFAULTENA:17 USGFAULTENA:18",
    ),
    ("DEMCR", DEMCR, "TRCENA:24"),
    ("DWT_CTRL", DWT_CTRL, "CYCCNTENA:0"),
    ("DWT_CYCCNT", DWT_CYCCNT, ""),
];

/// What a write to the system control space asks of the processor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    None,
    /// AIRCR.SYSRESETREQ.
    Reset,
}

/// The 24-bit SysTick timer. Its count is worked out when it is looked at.
#[derive(Debug, Clone, Copy, Default)]
pub struct SysTick {
    pub enabled: bool,
    pub interrupt: bool,
    /// Counts the processor clock; otherwise the processor clock / 8.
    pub core_clock: bool,
    pub reload: u32,
    /// The count at tick `base`.
    value: u32,
    base: u64,
    count_flag: bool,
}

impl SysTick {
    fn divisor(&self) -> u64 {
        if self.core_clock { 1 } else { 8 }
    }

    fn ticks(&self, now: u64) -> u64 {
        now / self.divisor()
    }

    /// Ticks from the last update until the counter next reaches zero.
    fn cycles_to_zero(&self) -> Option<u64> {
        if !self.enabled {
            None
        } else if self.value > 0 {
            Some(u64::from(self.value))
        } else if self.reload > 0 {
            Some(u64::from(self.reload) + 1)
        } else {
            None
        }
    }

    /// Counts up to cycle `now`; true when it reached zero on the way.
    fn update(&mut self, now: u64) -> bool {
        let t = self.ticks(now);
        let n = t.saturating_sub(self.base);
        self.base = t;
        let Some(zero) = self.cycles_to_zero() else {
            return false;
        };
        if n < zero {
            // From zero the first tick loads RVR.
            self.value = if self.value == 0 {
                if n == 0 {
                    0
                } else {
                    self.reload - (n - 1) as u32
                }
            } else {
                self.value - n as u32
            };
            return false;
        }
        let period = u64::from(self.reload) + 1;
        let over = (n - zero) % period;
        self.value = if over == 0 || self.reload == 0 {
            0
        } else {
            (period - over) as u32
        };
        self.count_flag = true;
        true
    }

    /// The cycle the counter next reaches zero at.
    fn next_zero(&self) -> u64 {
        self.cycles_to_zero().map_or(u64::MAX, |n| {
            (self.base.saturating_add(n)).saturating_mul(self.divisor())
        })
    }

    /// The count at cycle `now`.
    pub fn count(&self, now: u64) -> u32 {
        let mut c = *self;
        c.update(now);
        c.value
    }
}

/// The exception state of the processor.
#[derive(Debug, Clone)]
pub struct Nvic {
    /// Interrupt requests the chip has.
    irqs: u8,
    /// Bit k = exception k, in all of these.
    enabled: u64,
    pending: u64,
    active: u64,
    /// Interrupt lines held high by peripherals.
    lines: u64,
    priority: [u8; EXCEPTIONS as usize],
    pub primask: bool,
    pub faultmask: bool,
    pub basepri: u8,
    prigroup: u8,
    pub vtor: u32,
    pub scr: u32,
    pub ccr: u32,
    shcsr: u32,
    pub systick: SysTick,
    demcr: u32,
    cyccnt_on: bool,
    /// CYCCNT minus the cycle count, while it runs; its value otherwise.
    cyccnt: u32,
    /// The event register of WFE.
    pub event: bool,
    /// Something changed that may let an exception in.
    pub check: bool,
}

/// Implemented priority bits: the top four, as on the STM32F1.
const PRIORITY_MASK: u8 = 0xF0;

fn bit(n: u8) -> u64 {
    1u64.checked_shl(u32::from(n)).unwrap_or(0)
}

/// The numbers of the set bits, lowest first.
fn numbers(mut set: u64) -> impl Iterator<Item = u8> {
    std::iter::from_fn(move || {
        if set == 0 {
            return None;
        }
        let n = set.trailing_zeros() as u8;
        set &= set - 1;
        Some(n)
    })
}

impl Nvic {
    pub fn new(irqs: u8) -> Self {
        Self {
            irqs: irqs.min(EXCEPTIONS - IRQ0),
            enabled: bit(IRQ0) - 1,
            pending: 0,
            active: 0,
            lines: 0,
            priority: [0; EXCEPTIONS as usize],
            primask: false,
            faultmask: false,
            basepri: 0,
            prigroup: 0,
            vtor: 0,
            scr: 0,
            ccr: STKALIGN,
            shcsr: 0,
            systick: SysTick::default(),
            demcr: 0,
            cyccnt_on: false,
            cyccnt: 0,
            event: false,
            check: false,
        }
    }

    /// Interrupt request lines.
    pub fn irqs(&self) -> u8 {
        self.irqs
    }

    fn irq_mask(&self) -> u64 {
        let below = u32::from(IRQ0) + u32::from(self.irqs);
        (1u64.checked_shl(below).unwrap_or(0)).wrapping_sub(bit(IRQ0))
    }

    /// The group priority of an exception: smaller is more urgent.
    fn level(&self, n: u8) -> i16 {
        match n {
            0 | 1 => -3,
            NMI => -2,
            HARD_FAULT => -1,
            _ => self.group(self.priority.get(usize::from(n)).copied().unwrap_or(0)),
        }
    }

    fn group(&self, p: u8) -> i16 {
        let sub = (2u16 << self.prigroup) - 1;
        i16::from(p & !(sub as u8))
    }

    /// The priority the processor runs at now, without PRIMASK.
    fn base_level(&self) -> i16 {
        let mut p = numbers(self.active)
            .map(|n| self.level(n))
            .min()
            .unwrap_or(256);
        if self.basepri != 0 {
            p = p.min(self.group(self.basepri));
        }
        if self.faultmask {
            p = p.min(-1);
        }
        p
    }

    /// The most urgent exception that is pending and enabled.
    fn best(&self) -> Option<(i16, u8)> {
        let ready = self.pending & self.enabled;
        numbers(ready)
            .map(|n| {
                let p = self.priority.get(usize::from(n)).copied().unwrap_or(0);
                (self.level(n), p, n)
            })
            .min()
            .map(|(l, _, n)| (l, n))
    }

    /// The priority the processor runs at now.
    fn running_level(&self) -> i16 {
        let l = self.base_level();
        if self.primask { l.min(0) } else { l }
    }

    /// The exception to enter now, if any may interrupt.
    pub fn next(&self) -> Option<u8> {
        let (l, n) = self.best()?;
        (l < self.running_level()).then_some(n)
    }

    /// Whether exception `n` could interrupt what runs now.
    pub fn can_take(&self, n: u8) -> bool {
        self.level(n) < self.running_level()
    }

    /// Whether a pending exception ends a sleep: PRIMASK does not matter.
    pub fn wakes(&self) -> bool {
        self.best().is_some_and(|(l, _)| l < self.base_level())
    }

    /// Whether some interrupt could still end a sleep on its own.
    pub fn may_wake(&self) -> bool {
        self.enabled & self.irq_mask() != 0 || (self.systick.enabled && self.systick.interrupt)
    }

    pub fn set_pending(&mut self, n: u8) {
        let b = bit(n);
        if self.pending & b == 0 && self.scr & SEVONPEND != 0 {
            self.event = true;
        }
        self.pending |= b;
        self.check = true;
    }

    pub fn is_pending(&self, n: u8) -> bool {
        self.pending & bit(n) != 0
    }

    /// Enters exception `n`.
    pub fn activate(&mut self, n: u8) {
        self.pending &= !bit(n);
        self.active |= bit(n);
        self.check = true;
    }

    /// Leaves exception `n`; false when it was not active. A line still
    /// held high makes its interrupt pending again.
    pub fn deactivate(&mut self, n: u8) -> bool {
        let was = self.active & bit(n) != 0;
        self.active &= !bit(n);
        self.pending |= self.lines & bit(n);
        if n != NMI {
            self.faultmask = false;
        }
        self.check = true;
        was
    }

    /// Takes the levels of the interrupt request lines (bit k = IRQ k).
    pub fn set_lines(&mut self, irqs: u64) {
        let lines = irqs << IRQ0 & self.irq_mask();
        if lines == self.lines {
            return;
        }
        let rose = lines & !self.lines;
        self.lines = lines;
        for n in numbers(rose) {
            self.set_pending(n);
        }
    }

    /// Exceptions being served, by number.
    pub fn active(&self) -> Vec<u8> {
        numbers(self.active).collect()
    }

    /// Exceptions waiting, by number.
    pub fn pending(&self) -> Vec<u8> {
        numbers(self.pending).collect()
    }

    /// Enabled interrupt requests, by exception number.
    pub fn enabled(&self) -> Vec<u8> {
        numbers(self.enabled & self.irq_mask()).collect()
    }

    /// Brings SysTick up to cycle `now`.
    pub fn advance(&mut self, now: u64) {
        if self.systick.update(now) && self.systick.interrupt {
            self.set_pending(SYSTICK);
        }
    }

    /// The cycle SysTick next has something to do.
    pub fn next_event(&self) -> u64 {
        if self.systick.interrupt {
            self.systick.next_zero()
        } else {
            u64::MAX
        }
    }

    fn cycle_count(&self, now: u64) -> u32 {
        if self.cyccnt_on {
            self.cyccnt.wrapping_add(now as u32)
        } else {
            self.cyccnt
        }
    }

    /// The exception mask words behind ISER, ISPR and the like.
    fn word(set: u64, k: u32) -> u32 {
        (set >> IRQ0).checked_shr(32 * k).unwrap_or(0) as u32
    }

    fn unword(&self, k: u32, v: u32) -> u64 {
        (u64::from(v)
            .checked_shl(32 * k)
            .unwrap_or(0)
            .checked_shl(u32::from(IRQ0))
            .unwrap_or(0))
            & self.irq_mask()
    }

    /// The priority byte behind a byte address of IPR or SHPR.
    fn priority_index(&self, address: u32) -> Option<u8> {
        if (IPR..IPR + 240).contains(&address) {
            let k = address - IPR;
            return Some(u8::try_from(k).ok()?.saturating_add(IRQ0));
        }
        if (SHPR1..SHPR1 + 12).contains(&address) {
            return Some((address - SHPR1) as u8 + 4);
        }
        None
    }

    fn priority_ok(&self, n: u8) -> bool {
        matches!(n, 4..=6 | SVCALL | 12 | PENDSV | SYSTICK)
            || (n >= IRQ0 && n < IRQ0.saturating_add(self.irqs))
    }

    /// Reads a register of the private peripheral bus.
    pub fn read(&mut self, address: u32, size: Size, ipsr: u8, now: u64) -> Result<u32, Trap> {
        if self.priority_index(address).is_some() {
            let n = match size {
                Size::Byte => 1,
                Size::Half => 2,
                Size::Word => 4,
            };
            let mut v = 0;
            for k in 0..n {
                let p = self
                    .priority_index(address + k)
                    .and_then(|i| self.priority.get(usize::from(i)))
                    .copied()
                    .unwrap_or(0);
                v |= u32::from(p) << (8 * k);
            }
            return Ok(v);
        }
        if size != Size::Word {
            return bus("system registers are read as whole words");
        }
        Ok(match address {
            DWT_CTRL => 0x4000_0000 | u32::from(self.cyccnt_on),
            DWT_CYCCNT => self.cycle_count(now),
            ICTR => u32::from(self.irqs.div_ceil(32).saturating_sub(1)),
            ACTLR => 0,
            SYST_CSR => {
                self.advance(now);
                let t = &mut self.systick;
                let flag = std::mem::take(&mut t.count_flag);
                u32::from(t.enabled)
                    | u32::from(t.interrupt) << 1
                    | u32::from(t.core_clock) << 2
                    | u32::from(flag) << 16
            }
            SYST_RVR => self.systick.reload,
            SYST_CVR => self.systick.count(now),
            SYST_CALIB => 9000,
            ISER..=0xE000_E11F => Self::word(self.enabled, (address - ISER) / 4),
            ICER..=0xE000_E19F => Self::word(self.enabled, (address - ICER) / 4),
            ISPR..=0xE000_E21F => Self::word(self.pending, (address - ISPR) / 4),
            ICPR..=0xE000_E29F => Self::word(self.pending, (address - ICPR) / 4),
            IABR..=0xE000_E31F => Self::word(self.active, (address - IABR) / 4),
            CPUID => 0x411F_C231,
            ICSR => {
                self.advance(now);
                let irqs = self.pending & self.irq_mask() != 0;
                let best = self.best().map_or(0, |(_, n)| n);
                let others = self.active & !bit(ipsr) != 0;
                u32::from(ipsr)
                    | u32::from(!others) << 11
                    | u32::from(best) << 12
                    | u32::from(irqs) << 22
                    | u32::from(self.is_pending(SYSTICK)) << 26
                    | u32::from(self.is_pending(PENDSV)) << 28
                    | u32::from(self.is_pending(NMI)) << 31
            }
            VTOR => self.vtor,
            AIRCR => 0xFA05_0000 | u32::from(self.prigroup) << 8,
            SCR => self.scr,
            CCR => self.ccr,
            SHCSR => {
                self.shcsr
                    | u32::from(self.active & bit(SVCALL) != 0) << 7
                    | u32::from(self.active & bit(PENDSV) != 0) << 10
                    | u32::from(self.active & bit(SYSTICK) != 0) << 11
                    | u32::from(self.is_pending(SVCALL)) << 15
            }
            // No fault is ever outstanding: a fault stops the program.
            CFSR..=AFSR => 0,
            MPU_TYPE => 0,
            DEMCR => self.demcr,
            _ => return bus("no register of the processor is there"),
        })
    }

    /// Writes a register of the private peripheral bus.
    pub fn write(&mut self, address: u32, size: Size, v: u32, now: u64) -> Result<Effect, Trap> {
        if self.priority_index(address).is_some() {
            let n = match size {
                Size::Byte => 1,
                Size::Half => 2,
                Size::Word => 4,
            };
            for k in 0..n {
                if let Some(i) = self.priority_index(address + k)
                    && self.priority_ok(i)
                    && let Some(p) = self.priority.get_mut(usize::from(i))
                {
                    *p = (v >> (8 * k)) as u8 & PRIORITY_MASK;
                }
            }
            self.check = true;
            return Ok(Effect::None);
        }
        if size != Size::Word {
            return bus("system registers are written as whole words");
        }
        self.check = true;
        match address {
            DWT_CTRL => {
                let count = self.cycle_count(now);
                self.cyccnt_on = v & 1 != 0 && self.demcr >> 24 & 1 != 0;
                self.set_cycle_count(count, now);
                if v & !1 & !0x4000_0000 != 0 {
                    return unsupported("the DWT beyond its cycle counter");
                }
            }
            DWT_CYCCNT => self.set_cycle_count(v, now),
            ACTLR => {}
            SYST_CSR => {
                self.advance(now);
                let t = &mut self.systick;
                t.enabled = v & 1 != 0;
                t.interrupt = v & 2 != 0;
                t.core_clock = v & 4 != 0;
                t.base = t.ticks(now);
            }
            SYST_RVR => {
                self.advance(now);
                self.systick.reload = v & 0xFF_FFFF;
            }
            SYST_CVR => {
                // Any write clears the count and COUNTFLAG.
                self.advance(now);
                self.systick.value = 0;
                self.systick.count_flag = false;
            }
            ISER..=0xE000_E11F => self.enabled |= self.unword((address - ISER) / 4, v),
            ICER..=0xE000_E19F => self.enabled &= !self.unword((address - ICER) / 4, v),
            ISPR..=0xE000_E21F => {
                for n in numbers(self.unword((address - ISPR) / 4, v)) {
                    self.set_pending(n);
                }
            }
            ICPR..=0xE000_E29F => {
                // A line still held high keeps its interrupt pending.
                self.pending &= !(self.unword((address - ICPR) / 4, v) & !self.lines);
            }
            ICSR => {
                self.advance(now);
                if v >> 31 & 1 != 0 {
                    self.set_pending(NMI);
                }
                for (k, n) in [(28, PENDSV), (26, SYSTICK)] {
                    if v >> k & 1 != 0 {
                        self.set_pending(n);
                    } else if v >> (k - 1) & 1 != 0 {
                        self.pending &= !bit(n);
                    }
                }
            }
            VTOR => self.vtor = v & 0x3FFF_FF80,
            AIRCR => {
                if v >> 16 != 0x05FA {
                    return Err(Trap::Setting(
                        "SCB_AIRCR takes a write only with 0x05FA in its upper half".into(),
                    ));
                }
                self.prigroup = (v >> 8 & 7) as u8;
                if v & 4 != 0 {
                    return Ok(Effect::Reset);
                }
            }
            SCR => self.scr = v & (SLEEPONEXIT | SLEEPDEEP | SEVONPEND),
            CCR => {
                self.ccr = v & (1 | USERSETMPEND | UNALIGN_TRP | DIV_0_TRP | 1 << 8 | STKALIGN);
            }
            SHCSR => self.shcsr = v & 0x7_0000,
            CFSR..=AFSR => {}
            DEMCR => self.demcr = v & 0x0100_0000,
            STIR => {
                let n = (v & 0x1FF) as u8;
                if v & 0x1FF < u32::from(self.irqs) {
                    self.set_pending(n + IRQ0);
                }
            }
            0xE000_0000..=0xE000_0FFF => return unsupported("the ITM trace port"),
            0xE000_ED94..=0xE000_EDEF => {
                return bus("this chip has no memory protection unit");
            }
            _ => return bus("no writable register of the processor is there"),
        }
        Ok(Effect::None)
    }

    fn set_cycle_count(&mut self, v: u32, now: u64) {
        self.cyccnt = if self.cyccnt_on {
            v.wrapping_sub(now as u32)
        } else {
            v
        };
    }
}

fn bus<T>(what: &str) -> Result<T, Trap> {
    Err(Trap::Bus(what.into()))
}

fn unsupported<T>(what: &str) -> Result<T, Trap> {
    Err(Trap::Unsupported(what.into()))
}
