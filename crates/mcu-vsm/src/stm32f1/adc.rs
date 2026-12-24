//! ADC1 and ADC2 of the STM32F103, from the public Reference Manual (ST
//! RM0008, "Analog-to-digital converter") and datasheet (ST DS5319).
//!
//! Modelled: 12-bit conversions of the pins and, on ADC1, of the
//! temperature sensor and the internal reference; the sampling times; the
//! regular sequence, single, continuous, scanned and in parts
//! (discontinuous); the injected sequence with offsets, triggered or
//! automatic; start by software, by the timers and by external interrupt
//! lines 11 and 15; the analog watchdog; calibration; alignment and
//! interrupts.
//!
//! The result is `floor(4096 · V / VDDA)`, 0 to 4095, without the
//! converter's own errors. Not modelled, and told when used: DMA and the
//! dual modes.

use super::Access;
use crate::cortex_m::Trap;

/// The analog supply, which is the reference: 3.3 V on the usual boards.
pub const VDDA: f64 = 3.3;
/// The temperature sensor at 25 °C, and the internal reference (typical).
pub const TEMPERATURE_V: f64 = 1.43;
pub const REFERENCE_V: f64 = 1.20;
/// The fastest converter clock.
pub const MAX_CLOCK: u64 = 14_000_000;

/// Clocks of a calibration, and of clearing the last one.
const CALIBRATION: u64 = 83;
const CLEARING: u64 = 4;

/// SR bits.
const AWD: u32 = 1;
const EOC: u32 = 1 << 1;
const JEOC: u32 = 1 << 2;
const JSTRT: u32 = 1 << 3;
const STRT: u32 = 1 << 4;

/// CR1 bits.
const EOCIE: u32 = 1 << 5;
const AWDIE: u32 = 1 << 6;
const JEOCIE: u32 = 1 << 7;
const SCAN: u32 = 1 << 8;
const AWDSGL: u32 = 1 << 9;
const JAUTO: u32 = 1 << 10;
const DISCEN: u32 = 1 << 11;
const JDISCEN: u32 = 1 << 12;
const JAWDEN: u32 = 1 << 22;
const AWDEN: u32 = 1 << 23;

/// CR2 bits.
const ADON: u32 = 1;
const CONT: u32 = 1 << 1;
const CAL: u32 = 1 << 2;
const RSTCAL: u32 = 1 << 3;
const DMA: u32 = 1 << 8;
const ALIGN: u32 = 1 << 11;
const JEXTTRIG: u32 = 1 << 15;
const EXTTRIG: u32 = 1 << 20;
const JSWSTART: u32 = 1 << 21;
const SWSTART: u32 = 1 << 22;
const TSVREFE: u32 = 1 << 23;

/// Sampling times in half clocks.
const SAMPLING: [u64; 8] = [3, 15, 27, 57, 83, 111, 143, 479];
/// The conversion after the sampling, in half clocks.
const CONVERSION: u64 = 25;

/// What a conversion measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A pin: port A 0 to 7, port B 0 and 1.
    Pin(u16),
    Temperature,
    Reference,
    /// Tied to ground.
    Ground,
}

#[derive(Debug, Clone, Copy)]
struct Conversion {
    channel: u32,
    injected: bool,
    sample_at: u64,
    end: u64,
    value: Option<u16>,
}

#[derive(Debug, Clone)]
pub struct Adc {
    /// 0 for ADC1.
    id: u8,
    sr: u32,
    cr1: u32,
    cr2: u32,
    smpr: [u32; 2],
    jofr: [u32; 4],
    htr: u32,
    ltr: u32,
    sqr: [u32; 3],
    jsqr: u32,
    jdr: [u16; 4],
    dr: u16,
    /// The result as converted, and its channel, for display.
    last: Option<(u32, u16)>,
    /// The cycle the converter is ready at after power-up.
    ready_at: u64,
    calibrating: Option<u64>,
    clearing: Option<u64>,
    calibrated: bool,
    now: Option<Conversion>,
    /// Places in the sequences; `None`: the group does not run.
    regular: Option<u32>,
    injected: Option<u32>,
    /// Where the next trigger goes on in the discontinuous modes.
    regular_next: u32,
    injected_next: u32,
    /// Conversions left in this part of a discontinuous sequence.
    part: u32,
}

fn get<T: Copy + Default>(a: &[T], k: usize) -> T {
    a.get(k).copied().unwrap_or_default()
}

fn put<T>(a: &mut [T], k: usize, v: T) {
    if let Some(x) = a.get_mut(k) {
        *x = v;
    }
}

impl Adc {
    pub fn new(id: u8) -> Self {
        Self {
            id,
            sr: 0,
            cr1: 0,
            cr2: 0,
            smpr: [0; 2],
            jofr: [0; 4],
            htr: 0xFFF,
            ltr: 0,
            sqr: [0; 3],
            jsqr: 0,
            jdr: [0; 4],
            dr: 0,
            last: None,
            ready_at: 0,
            calibrating: None,
            clearing: None,
            calibrated: false,
            now: None,
            regular: None,
            injected: None,
            regular_next: 0,
            injected_next: 0,
            part: 0,
        }
    }

    pub fn name(&self) -> String {
        format!("ADC{}", self.id + 1)
    }

    pub fn enabled(&self) -> bool {
        self.cr2 & ADON != 0
    }

    pub fn is_converting(&self) -> bool {
        self.now.is_some()
    }

    pub fn is_calibrated(&self) -> bool {
        self.calibrated
    }

    /// The last conversion: channel and result (0 to 4095).
    pub fn last(&self) -> Option<(u32, u16)> {
        self.last
    }

    // --- sequences ---------------------------------------------------------

    /// Conversions in the regular sequence.
    fn length(&self) -> u32 {
        if self.cr1 & SCAN != 0 {
            (get(&self.sqr, 0) >> 20 & 15) + 1
        } else {
            1
        }
    }

    fn regular_channel(&self, place: u32) -> u32 {
        // SQR3 holds places 0 to 5, SQR2 6 to 11, SQR1 12 to 15.
        let r = get(&self.sqr, 2usize.saturating_sub(place as usize / 6));
        r >> (5 * (place % 6)) & 31
    }

    fn injected_length(&self) -> u32 {
        if self.cr1 & SCAN != 0 {
            (self.jsqr >> 20 & 3) + 1
        } else {
            1
        }
    }

    /// The injected sequence ends at JSQ4: a shorter one starts later.
    fn injected_channel(&self, place: u32) -> u32 {
        let first = 3 - (self.jsqr >> 20 & 3);
        self.jsqr >> (5 * (first + place).min(3)) & 31
    }

    fn sampling(&self, channel: u32) -> u64 {
        let r = get(&self.smpr, if channel >= 10 { 0 } else { 1 });
        get(&SAMPLING, (r >> (3 * (channel % 10)) & 7) as usize)
    }

    /// What a channel is connected to.
    fn source(&self, channel: u32) -> Access<Source> {
        Ok(match (channel, self.id) {
            (0..=7, _) => Source::Pin(channel as u16),
            (8 | 9, _) => Source::Pin(channel as u16 + 8),
            (16, 0) if self.cr2 & TSVREFE != 0 => Source::Temperature,
            (17, 0) if self.cr2 & TSVREFE != 0 => Source::Reference,
            (16 | 17, 0) => {
                return Err(Trap::Setting(format!(
                    "{} measures channel {channel}, an internal voltage, while it is off: set \
                     ADC_CR2_TSVREFE",
                    self.name()
                )));
            }
            (16 | 17, _) => Source::Ground,
            (10..=15, _) => {
                return Err(Trap::Setting(format!(
                    "{} channel {channel} is PC{}, which the 48-pin chip has no pin for",
                    self.name(),
                    channel - 10
                )));
            }
            _ => {
                return Err(Trap::Setting(format!(
                    "{} has no channel {channel}",
                    self.name()
                )));
            }
        })
    }

    // --- conversions ---------------------------------------------------------

    /// Starts converting a channel at cycle `at`, or at the converter's
    /// next clock. `clock` is its period in processor cycles.
    fn convert(&mut self, channel: u32, injected: bool, at: u64, clock: u64) -> Access<()> {
        self.source(channel)?;
        let start = at.max(self.ready_at).div_ceil(clock) * clock;
        let sampled = self.sampling(channel);
        self.now = Some(Conversion {
            channel,
            injected,
            sample_at: start + sampled * clock / 2,
            end: start + (sampled + CONVERSION) * clock / 2,
            value: None,
        });
        Ok(())
    }

    /// Lets the next conversion begin when none is under way: the injected
    /// group goes first.
    fn go_on(&mut self, at: u64, clock: u64) -> Access<()> {
        if self.now.is_some() {
            return Ok(());
        }
        if let Some(k) = self.injected {
            return self.convert(self.injected_channel(k), true, at, clock);
        }
        if let Some(k) = self.regular {
            return self.convert(self.regular_channel(k), false, at, clock);
        }
        Ok(())
    }

    /// Whether conversions may start; the converter's clock must not be too
    /// fast (`hz`).
    fn check_clock(&self, hz: u64) -> Access<()> {
        if hz > MAX_CLOCK {
            return Err(Trap::Setting(format!(
                "{} would run at {} MHz: 14 MHz at most, so raise RCC_CFGR_ADCPRE",
                self.name(),
                hz as f64 / 1e6
            )));
        }
        Ok(())
    }

    /// Starts the regular group.
    pub fn start_regular(&mut self, at: u64, clock: u64, hz: u64) -> Access<()> {
        if !self.enabled() || self.regular.is_some() {
            return Ok(());
        }
        self.check_clock(hz)?;
        let place = if self.cr1 & DISCEN != 0 {
            self.part = (self.cr1 >> 13 & 7) + 1;
            self.regular_next
        } else {
            0
        };
        self.regular = Some(if place < self.length() { place } else { 0 });
        self.sr |= STRT;
        self.go_on(at, clock)
    }

    /// Starts the injected group; a regular conversion under way is broken
    /// off and done again afterwards.
    pub fn start_injected(&mut self, at: u64, clock: u64, hz: u64) -> Access<()> {
        if !self.enabled() || self.injected.is_some() || self.cr1 & JAUTO != 0 {
            return Ok(());
        }
        self.check_clock(hz)?;
        let place = if self.cr1 & JDISCEN != 0 {
            self.injected_next
        } else {
            0
        };
        self.injected = Some(if place < self.injected_length() {
            place
        } else {
            0
        });
        self.sr |= JSTRT;
        self.now = None;
        self.go_on(at, clock)
    }

    /// A trigger signal: `source` is its number in EXTSEL and JEXTSEL.
    pub fn trigger(
        &mut self,
        regular: Option<u32>,
        injected: Option<u32>,
        at: u64,
        clock: u64,
        hz: u64,
    ) -> Access<()> {
        if injected == Some(self.cr2 >> 12 & 7) && self.cr2 & JEXTTRIG != 0 {
            self.start_injected(at, clock, hz)?;
        }
        if regular == Some(self.cr2 >> 17 & 7) && self.cr2 & EXTTRIG != 0 {
            self.start_regular(at, clock, hz)?;
        }
        Ok(())
    }

    /// Brings the converter up to cycle `now`; `measure` gives the voltage
    /// of a source.
    pub fn sync(
        &mut self,
        now: u64,
        clock: u64,
        mut measure: impl FnMut(Source) -> f64,
    ) -> Access<()> {
        if self.calibrating.is_some_and(|at| at <= now) {
            self.calibrating = None;
            self.calibrated = true;
        }
        if self.clearing.is_some_and(|at| at <= now) {
            self.clearing = None;
        }
        while let Some(c) = &mut self.now {
            if c.value.is_none() && c.sample_at <= now {
                let channel = c.channel;
                let v = measure(self.source(channel)?);
                let code = (v / VDDA * 4096.0).floor();
                let code = if code.is_nan() {
                    0
                } else {
                    code.clamp(0.0, 4095.0) as u16
                };
                if let Some(c) = &mut self.now {
                    c.value = Some(code);
                }
                continue;
            }
            if c.end > now {
                break;
            }
            let c = *c;
            self.now = None;
            self.finish(c);
            self.go_on(c.end, clock)?;
        }
        Ok(())
    }

    fn finish(&mut self, c: Conversion) {
        let code = c.value.unwrap_or(0);
        self.last = Some((c.channel, code));
        let watched = self.cr1 & if c.injected { JAWDEN } else { AWDEN } != 0
            && (self.cr1 & AWDSGL == 0 || self.cr1 & 31 == c.channel);
        if watched && (u32::from(code) > self.htr || u32::from(code) < self.ltr) {
            self.sr |= AWD;
        }
        if c.injected {
            self.finish_injected(code);
        } else {
            self.finish_regular(code);
        }
    }

    fn finish_regular(&mut self, code: u16) {
        self.dr = if self.cr2 & ALIGN != 0 {
            code << 4
        } else {
            code
        };
        let place = self.regular.unwrap_or(0) + 1;
        let last = place >= self.length();
        if self.cr1 & DISCEN != 0 {
            // Each conversion of a part ends with EOC.
            self.sr |= EOC;
            self.regular_next = if last { 0 } else { place };
            self.part = self.part.saturating_sub(1);
            self.regular = (!last && self.part > 0).then_some(place);
            return;
        }
        if !last {
            self.regular = Some(place);
            return;
        }
        self.sr |= EOC;
        self.regular = (self.cr2 & CONT != 0).then_some(0);
        if self.cr1 & JAUTO != 0 {
            self.sr |= JSTRT;
            self.injected = Some(0);
        }
    }

    fn finish_injected(&mut self, code: u16) {
        let k = self.injected.unwrap_or(0);
        // The offset may make the result negative.
        let v = i32::from(code) - get(&self.jofr, k as usize) as i32;
        let v = if self.cr2 & ALIGN != 0 { v << 3 } else { v };
        put(&mut self.jdr, k as usize, v as u16);
        let last = k + 1 >= self.injected_length();
        if last {
            self.sr |= JEOC | EOC;
        }
        if self.cr1 & JDISCEN != 0 && self.cr1 & JAUTO == 0 {
            self.injected_next = if last { 0 } else { k + 1 };
            self.injected = None;
        } else {
            self.injected = (!last).then_some(k + 1);
        }
    }

    /// The cycle something happens at next.
    pub fn next_event(&self) -> u64 {
        let conversion = self.now.map(|c| {
            if c.value.is_none() {
                c.sample_at
            } else {
                c.end
            }
        });
        [conversion, self.calibrating, self.clearing]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(u64::MAX)
    }

    /// Moves what is under way `cycles` later: its clock was off.
    pub fn shift(&mut self, cycles: u64) {
        if let Some(c) = &mut self.now {
            c.sample_at = c.sample_at.saturating_add(cycles);
            c.end = c.end.saturating_add(cycles);
        }
        for t in [&mut self.calibrating, &mut self.clearing]
            .into_iter()
            .flatten()
        {
            *t = t.saturating_add(cycles);
        }
    }

    // --- registers -------------------------------------------------------------

    pub fn read(&mut self, offset: u32) -> Option<u32> {
        let k = |base: u32| (offset.saturating_sub(base) / 4) as usize;
        Some(match offset {
            0x00 => self.sr,
            0x04 => self.cr1,
            0x08 => {
                self.cr2
                    | if self.calibrating.is_some() { CAL } else { 0 }
                    | if self.clearing.is_some() { RSTCAL } else { 0 }
            }
            0x0C | 0x10 => get(&self.smpr, k(0x0C)),
            0x14..=0x20 => get(&self.jofr, k(0x14)),
            0x24 => self.htr,
            0x28 => self.ltr,
            0x2C..=0x34 => get(&self.sqr, k(0x2C)),
            0x38 => self.jsqr,
            0x3C..=0x48 => get(&self.jdr, k(0x3C)).into(),
            0x4C => {
                self.sr &= !EOC;
                self.dr.into()
            }
            _ => return None,
        })
    }

    /// Writes a register at cycle `now`; false when there is none. `clock`
    /// is the period of the converter's clock in processor cycles, `hz` its
    /// frequency, `microsecond` the cycles of one.
    pub fn write(
        &mut self,
        offset: u32,
        v: u32,
        now: u64,
        (clock, hz, microsecond): (u64, u64, u64),
    ) -> Access<bool> {
        let k = |base: u32| (offset.saturating_sub(base) / 4) as usize;
        match offset {
            // Flags are cleared by writing zero.
            0x00 => self.sr &= v,
            0x04 => {
                if v >> 16 & 15 != 0 {
                    return Err(Trap::Unsupported(
                        "the dual modes of ADC1 and ADC2 (ADC_CR1_DUALMOD)".into(),
                    ));
                }
                self.cr1 = v & 0x00C0_FFFF;
                self.regular_next = 0;
                self.injected_next = 0;
            }
            0x08 => self.control(v, now, (clock, hz, microsecond))?,
            0x0C => put(&mut self.smpr, 0, v & 0x00FF_FFFF),
            0x10 => put(&mut self.smpr, 1, v & 0x3FFF_FFFF),
            0x14..=0x20 => put(&mut self.jofr, k(0x14), v & 0xFFF),
            0x24 => self.htr = v & 0xFFF,
            0x28 => self.ltr = v & 0xFFF,
            0x2C..=0x34 => {
                put(&mut self.sqr, k(0x2C), v & 0x3FFF_FFFF);
                self.regular_next = 0;
                self.start_over(now, clock)?;
            }
            0x38 => {
                self.jsqr = v & 0x003F_FFFF;
                self.injected_next = 0;
                self.start_over(now, clock)?;
            }
            // The results are read-only.
            0x3C..=0x4C => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// A sequence changed under a running conversion: it begins again.
    fn start_over(&mut self, now: u64, clock: u64) -> Access<()> {
        if self.now.take().is_some() {
            self.regular = self.regular.map(|_| 0);
            self.injected = self.injected.map(|_| 0);
            self.go_on(now, clock)?;
        }
        Ok(())
    }

    /// CR2.
    fn control(
        &mut self,
        v: u32,
        now: u64,
        (clock, hz, microsecond): (u64, u64, u64),
    ) -> Access<()> {
        if v & DMA != 0 {
            return Err(Trap::Unsupported(format!(
                "DMA requests of {} (ADC_CR2_DMA)",
                self.name()
            )));
        }
        let keep = ADON | CONT | ALIGN | 7 << 12 | JEXTTRIG | 7 << 17 | EXTTRIG | TSVREFE;
        let old = self.cr2;
        self.cr2 = v & keep;
        if v & ADON == 0 {
            // Power-down breaks everything off.
            self.now = None;
            self.regular = None;
            self.injected = None;
            self.calibrating = None;
            self.clearing = None;
            return Ok(());
        }
        if old & ADON == 0 {
            // It takes a microsecond to wake up.
            self.ready_at = now.saturating_add(microsecond);
        }
        if v & (CAL | RSTCAL) != 0 {
            self.check_clock(hz)?;
            let start = now.max(self.ready_at);
            if v & RSTCAL != 0 && self.clearing.is_none() {
                self.calibrated = false;
                self.clearing = Some(start + CLEARING * clock);
            }
            if v & CAL != 0 && self.calibrating.is_none() {
                self.calibrating = Some(start + CALIBRATION * clock);
            }
            return Ok(());
        }
        if v & JSWSTART != 0 && v >> 12 & 7 == 7 && v & JEXTTRIG != 0 {
            self.start_injected(now, clock, hz)?;
        }
        if v & SWSTART != 0 {
            if v >> 17 & 7 == 7 && v & EXTTRIG != 0 {
                self.start_regular(now, clock, hz)?;
            }
        } else if old & ADON != 0 && self.cr2 == old {
            // Writing ADON again, with nothing else changed, starts as well.
            self.start_regular(now, clock, hz)?;
        }
        Ok(())
    }

    /// Whether writing `v` to CR2 asks for a start that cannot happen: the
    /// software trigger works only when it is the selected one.
    pub fn start_is_lost(v: u32) -> bool {
        (v & SWSTART != 0 && (v >> 17 & 7 != 7 || v & EXTTRIG == 0))
            || (v & JSWSTART != 0 && (v >> 12 & 7 != 7 || v & JEXTTRIG == 0))
    }

    /// Whether the converter asks for the interrupt it shares.
    pub fn interrupt(&self) -> bool {
        [(EOC, EOCIE), (JEOC, JEOCIE), (AWD, AWDIE)]
            .iter()
            .any(|(flag, enable)| self.sr & flag != 0 && self.cr1 & enable != 0)
    }
}
