//! The clock tree of the STM32F103 (RM0008, "Reset and clock control").
//!
//! The chip starts on its 8 MHz internal oscillator (HSI). A program may
//! switch the crystal on (HSE, 8 MHz as on the usual boards), feed the PLL
//! from HSI / 2, HSE or HSE / 2, multiply by 2 to 16, and choose the system
//! clock; the AHB, APB1 and APB2 prescalers follow. Each source takes its
//! start-up time from the datasheet before its ready flag is set.
//!
//! Settings the manual forbids stop the program instead of running at a
//! speed the chip does not reach: a processor clock above 72 MHz, APB1
//! above 36 MHz, a PLL output below 16 MHz, or too few flash wait states.
//! What the manual says the hardware ignores is ignored: turning off the
//! clock in use, or changing the PLL while it runs.

use super::Access;
use super::io::RCC_REGISTERS;
use crate::SimTime;
use crate::cortex_m::Trap;

pub const HSI_HZ: u64 = 8_000_000;
/// The crystal of the usual boards.
pub const HSE_HZ: u64 = 8_000_000;
const MAX_HCLK: u64 = 72_000_000;
const MAX_PCLK1: u64 = 36_000_000;

const PS_PER_US: u64 = 1_000_000;
/// Start-up times: crystal 2 ms (typical), PLL lock 200 µs (maximum), LSI
/// 85 µs (maximum), HSI 2 µs (maximum).
const HSE_START: u64 = 2_000 * PS_PER_US;
const PLL_LOCK: u64 = 200 * PS_PER_US;
const LSI_START: u64 = 85 * PS_PER_US;
const HSI_START: u64 = 2 * PS_PER_US;

/// A clock source that takes a while to start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Source {
    on: bool,
    ready: bool,
    /// Picosecond it becomes ready at.
    ready_at: u64,
}

impl Source {
    fn running() -> Self {
        Self {
            on: true,
            ready: true,
            ready_at: 0,
        }
    }

    fn switch(&mut self, on: bool, now: u64, start: u64) {
        if on && !self.on {
            *self = Self {
                on,
                ready: false,
                ready_at: now.saturating_add(start),
            };
        } else if !on {
            *self = Self::default();
        }
    }

    fn waits(&self) -> bool {
        self.on && !self.ready
    }
}

/// The peripheral buses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    Apb1,
    Apb2,
}

/// Ready flags in RCC_CIR.
const LSI_FLAG: u32 = 1;
const HSI_FLAG: u32 = 1 << 2;
const HSE_FLAG: u32 = 1 << 3;
const PLL_FLAG: u32 = 1 << 4;

#[derive(Debug, Clone)]
pub struct Rcc {
    hsi: Source,
    hse: Source,
    pll: Source,
    lsi: Source,
    /// CR bits kept as written: HSITRIM, HSEBYP, CSSON.
    cr: u32,
    /// CFGR without SWS.
    cfgr: u32,
    /// The system clock in use: 0 HSI, 1 HSE, 2 PLL.
    source: u32,
    /// CIR enable bits and flags.
    cir_enable: u32,
    cir_flags: u32,
    apb2rstr: u32,
    apb1rstr: u32,
    ahbenr: u32,
    apb2enr: u32,
    apb1enr: u32,
    /// Reset flags, CSR bits 31..26.
    reset_flags: u32,
    acr: u32,
    hclk: u64,
    /// Time is `base_ps` plus the cycles since `base_cycle` at `hclk`.
    base_ps: u64,
    base_cycle: u64,
    /// The cycle a source becomes ready at.
    event_at: u64,
}

fn setting<T>(text: String) -> Access<T> {
    Err(Trap::Setting(text))
}

fn mhz(hz: u64) -> String {
    format!("{} MHz", hz as f64 / 1e6)
}

impl Rcc {
    /// The clocks after a reset at time `t`, which is processor cycle
    /// `cycle`.
    pub fn new(t: SimTime, cycle: u64) -> Self {
        Self {
            hsi: Source::running(),
            hse: Source::default(),
            pll: Source::default(),
            lsi: Source::default(),
            cr: 0x80,
            cfgr: 0,
            source: 0,
            cir_enable: 0,
            cir_flags: 0,
            apb2rstr: 0,
            apb1rstr: 0,
            ahbenr: 0x14,
            apb2enr: 0,
            apb1enr: 0,
            reset_flags: 0x0C00_0000,
            acr: 0x30,
            hclk: HSI_HZ,
            base_ps: t.0,
            base_cycle: cycle,
            event_at: u64::MAX,
        }
    }

    /// Marks the last reset as asked for by the program (CSR.SFTRSTF).
    pub fn set_software_reset(&mut self) {
        self.reset_flags = 0x1400_0000;
    }

    /// The processor clock (HCLK).
    pub fn hclk(&self) -> u64 {
        self.hclk
    }

    /// The system clock before the AHB prescaler.
    pub fn sysclk(&self) -> u64 {
        self.source_hz(self.source)
    }

    fn source_hz(&self, source: u32) -> u64 {
        match source {
            0 => HSI_HZ,
            1 => HSE_HZ,
            _ => self.pll_hz(),
        }
    }

    /// The name of the system clock's source.
    pub fn source(&self) -> &'static str {
        match self.source {
            0 => "HSI",
            1 => "HSE",
            _ => "PLL",
        }
    }

    /// The clocks of the peripheral buses APB1 and APB2.
    pub fn pclk(&self) -> (u64, u64) {
        (
            self.hclk / self.apb_divisor(8),
            self.hclk / self.apb_divisor(11),
        )
    }

    /// The divisor of the APB prescaler field at bit `at` of CFGR.
    fn apb_divisor(&self, at: u32) -> u64 {
        match self.cfgr >> at & 7 {
            k @ 4..=7 => 2 << (k - 4),
            _ => 1,
        }
    }

    /// Flash wait states set in FLASH_ACR.
    pub fn wait_states(&self) -> u32 {
        self.acr & 7
    }

    fn pll_hz(&self) -> u64 {
        let input = match (self.cfgr >> 16 & 1, self.cfgr >> 17 & 1) {
            (0, _) => HSI_HZ / 2,
            (_, 0) => HSE_HZ,
            _ => HSE_HZ / 2,
        };
        input * u64::from((self.cfgr >> 18 & 15).min(14) + 2)
    }

    fn ahb_divisor(&self) -> u64 {
        match self.cfgr >> 4 & 15 {
            k @ 8..=11 => 2 << (k - 8),
            k @ 12..=15 => 64 << (k - 12),
            _ => 1,
        }
    }

    /// The time at a processor cycle.
    pub fn time(&self, cycle: u64) -> SimTime {
        let n = u128::from(cycle.saturating_sub(self.base_cycle));
        let ps = (n * u128::from(SimTime::PS_PER_S))
            .checked_div(u128::from(self.hclk))
            .and_then(|t| u64::try_from(t).ok())
            .unwrap_or(u64::MAX);
        SimTime(self.base_ps.saturating_add(ps))
    }

    /// The cycle something happens at next.
    pub fn event_at(&self) -> u64 {
        self.event_at
    }

    /// Whether RCC asks for its interrupt.
    pub fn interrupt(&self) -> bool {
        self.cir_flags & self.cir_enable != 0
    }

    /// Whether the clock of a peripheral is on.
    pub fn is_on(&self, bus: Bus, bit: u32) -> bool {
        let r = match bus {
            Bus::Apb1 => self.apb1enr,
            Bus::Apb2 => self.apb2enr,
        };
        r >> bit & 1 != 0
    }

    /// Processor cycles for each clock of a peripheral bus.
    pub fn bus_divisor(&self, bus: Bus) -> u64 {
        self.apb_divisor(match bus {
            Bus::Apb1 => 8,
            Bus::Apb2 => 11,
        })
    }

    /// Processor cycles for each clock of the timers on a bus: they get
    /// twice the bus clock, unless the bus runs as fast as the processor.
    pub fn timer_divisor(&self, bus: Bus) -> u64 {
        (self.bus_divisor(bus) / 2).max(1)
    }

    /// Processor cycles for each clock of the ADCs.
    pub fn adc_divisor(&self) -> u64 {
        self.bus_divisor(Bus::Apb2) * u64::from((self.cfgr >> 14 & 3) + 1) * 2
    }

    pub fn flash_acr(&self) -> u32 {
        self.acr
    }

    pub fn set_flash_acr(&mut self, v: u32) -> Access<()> {
        // PRFTBS (bit 5) follows PRFTBE.
        self.acr = v & 0x1F | (v & 0x10) << 1;
        self.check()
    }

    /// Checks the speeds of the clock in use and of the one the program is
    /// switching to.
    fn check(&self) -> Access<()> {
        let wanted = self.cfgr & 3;
        if wanted == 3 {
            return setting("RCC_CFGR_SW = 3 selects no clock".into());
        }
        for source in [self.source, wanted] {
            let sysclk = self.source_hz(source);
            if sysclk > MAX_HCLK {
                return setting(format!(
                    "a system clock of {}: the chip runs at 72 MHz at most",
                    mhz(sysclk)
                ));
            }
            let need = match sysclk {
                0..=24_000_000 => 0,
                24_000_001..=48_000_000 => 1,
                _ => 2,
            };
            if self.wait_states() < need {
                return setting(format!(
                    "a system clock of {} needs {need} flash wait states and FLASH_ACR_LATENCY \
                     is {}: raise it before switching to the faster clock",
                    mhz(sysclk),
                    self.wait_states()
                ));
            }
            let pclk1 = sysclk / self.ahb_divisor() / self.apb_divisor(8);
            if pclk1 > MAX_PCLK1 {
                return setting(format!(
                    "an APB1 clock of {}: 36 MHz at most, so set RCC_CFGR_PPRE1 before switching \
                     to the faster clock",
                    mhz(pclk1)
                ));
            }
        }
        Ok(())
    }

    /// Brings the ready flags up to processor cycle `now`.
    pub fn sync(&mut self, now: u64) {
        let t = self.time(now).0;
        for (s, flag) in [
            (&mut self.hsi, HSI_FLAG),
            (&mut self.hse, HSE_FLAG),
            (&mut self.pll, PLL_FLAG),
            (&mut self.lsi, LSI_FLAG),
        ] {
            if s.waits() && s.ready_at <= t {
                s.ready = true;
                // The flag needs its interrupt enabled.
                self.cir_flags |= flag & self.cir_enable;
            }
        }
        self.retune(now);
    }

    /// Works out the cycle of the next event.
    fn plan(&mut self, now: u64) {
        let t = self.time(now).0;
        let next = [self.hsi, self.hse, self.pll, self.lsi]
            .into_iter()
            .filter(Source::waits)
            .map(|s| s.ready_at.saturating_sub(t))
            .min();
        self.event_at = next.map_or(u64::MAX, |ps| {
            let cycles =
                (u128::from(ps) * u128::from(self.hclk)).div_ceil(u128::from(SimTime::PS_PER_S));
            now.saturating_add(u64::try_from(cycles).unwrap_or(u64::MAX).max(1))
        });
    }

    /// Applies the clock settings from processor cycle `now` on. The switch
    /// waits for the source it goes to.
    fn retune(&mut self, now: u64) {
        let wanted = self.cfgr & 3;
        if match wanted {
            0 => self.hsi.ready,
            1 => self.hse.ready,
            _ => self.pll.ready,
        } {
            self.source = wanted;
        }
        let hclk = self.sysclk() / self.ahb_divisor();
        if hclk != self.hclk {
            self.base_ps = self.time(now).0;
            self.base_cycle = now;
            self.hclk = hclk;
        }
        self.plan(now);
    }

    /// Reads a register by its offset.
    pub fn read(&mut self, offset: u32, now: u64) -> Option<u32> {
        self.sync(now);
        let bit = |on: bool, k: u32| u32::from(on) << k;
        Some(match offset {
            0x00 => {
                self.cr
                    | bit(self.hsi.on, 0)
                    | bit(self.hsi.ready, 1)
                    | bit(self.hse.on, 16)
                    | bit(self.hse.ready, 17)
                    | bit(self.pll.on, 24)
                    | bit(self.pll.ready, 25)
            }
            0x04 => self.cfgr | self.source << 2,
            0x08 => self.cir_enable << 8 | self.cir_flags,
            0x0C => self.apb2rstr,
            0x10 => self.apb1rstr,
            0x14 => self.ahbenr,
            0x18 => self.apb2enr,
            0x1C => self.apb1enr,
            0x20 => 0,
            0x24 => self.reset_flags | bit(self.lsi.on, 0) | bit(self.lsi.ready, 1),
            _ => return None,
        })
    }

    /// Writes a register by its offset; returns the blocks of a bus
    /// to reset (one bit each).
    pub fn write(&mut self, offset: u32, v: u32, now: u64) -> Access<Option<(Bus, u32)>> {
        self.sync(now);
        let on = |k: u32| v >> k & 1 != 0;
        match offset {
            0x00 => {
                let t = self.time(now).0;
                let pll_uses_hse = self.pll.on && self.cfgr >> 16 & 1 != 0;
                let pll_uses_hsi = self.pll.on && self.cfgr >> 16 & 1 == 0;
                // The clock in use cannot be turned off.
                if on(0) || (self.source != 0 && !(self.source == 2 && pll_uses_hsi)) {
                    self.hsi.switch(on(0), t, HSI_START);
                }
                if on(16) || (self.source != 1 && !(self.source == 2 && pll_uses_hse)) {
                    self.hse.switch(on(16), t, HSE_START);
                }
                if on(24) && !self.pll.on {
                    let hse = self.cfgr >> 16 & 1 != 0;
                    if hse && !self.hse.ready {
                        return setting(
                            "the PLL was turned on before its source: set RCC_CR_HSEON and wait \
                             for RCC_CR_HSERDY first"
                                .into(),
                        );
                    }
                    let hz = self.pll_hz();
                    if !(16_000_000..=MAX_HCLK).contains(&hz) {
                        return setting(format!(
                            "a PLL output of {}: it must be 16 MHz to 72 MHz",
                            mhz(hz)
                        ));
                    }
                }
                if on(24) || self.source != 2 {
                    self.pll.switch(on(24), t, PLL_LOCK);
                }
                self.cr = v & 0x000C_00F8;
                self.check()?;
                self.retune(now);
            }
            0x04 => {
                if v >> 24 & 7 != 0 {
                    return Err(Trap::Unsupported(
                        "the clock output on PA8 (RCC_CFGR_MCO)".into(),
                    ));
                }
                let mut v = v & 0x007F_FFF3;
                if self.pll.on {
                    // PLLSRC, PLLXTPRE and PLLMUL hold while the PLL runs.
                    let hold = 0x003F_0000;
                    v = v & !hold | self.cfgr & hold;
                }
                self.cfgr = v;
                self.check()?;
                self.retune(now);
            }
            0x08 => {
                self.cir_enable = v >> 8 & 0x1F;
                self.cir_flags &= !(v >> 16 & 0x9F);
            }
            0x0C => {
                self.apb2rstr = v & 0x5E7D;
                return Ok(Some((Bus::Apb2, self.apb2rstr)));
            }
            0x10 => {
                self.apb1rstr = v & 0x1AE6_4807;
                return Ok(Some((Bus::Apb1, self.apb1rstr)));
            }
            0x14 => self.ahbenr = v & 0x55,
            0x18 => self.apb2enr = v & 0x5E7D,
            0x1C => self.apb1enr = v & 0x1AE6_4807,
            0x20 => {
                if v != 0 {
                    return Err(Trap::Unsupported(
                        "the backup domain: the 32 kHz crystal and the RTC (RCC_BDCR)".into(),
                    ));
                }
            }
            0x24 => {
                let t = self.time(now).0;
                self.lsi.switch(on(0), t, LSI_START);
                if on(24) {
                    self.reset_flags = 0;
                }
                self.plan(now);
            }
            _ => {
                return Err(Trap::Bus(format!(
                    "RCC has no register there (offsets 0 to {:#x})",
                    RCC_REGISTERS.last().map_or(0, |r| r.1)
                )));
            }
        }
        Ok(None)
    }
}
