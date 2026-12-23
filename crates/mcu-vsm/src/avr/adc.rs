//! The ATmega328P's 10-bit analog-to-digital converter, from the public
//! datasheet (DS40002061, chapter "Analog-to-Digital Converter"): the ADC
//! prescaler, single, free running and auto-triggered conversions (INT0,
//! Timer0 compare A and overflow, Timer1 compare B, overflow and capture),
//! conversion times of 25 ADC clocks for the first conversion, 13 for the
//! next ones and 13.5 when auto-triggered, the sample taken at the
//! sample-and-hold point, the AVCC and internal 1.1 V references, left
//! adjusted results, the ADCL/ADCH read lock, the temperature sensor, the
//! bandgap and ground channels, the digital input disable registers and
//! the noise reduction sleep mode start.
//!
//! The result is `floor(Vin · 1024 / Vref)`, limited to 0..1023 (the
//! datasheet's formula, without the converter's own errors). AVCC is the
//! supply the chip runs at (5 V on the Uno); the AREF pin is not modelled.

use super::{Atmega328p, bit, io};
use crate::{PinBus, PinId, Result, VsmError};

pub const ADCL: u16 = 0x78;
pub const ADCH: u16 = 0x79;
pub const ADCSRA: u16 = 0x7A;
pub const ADCSRB: u16 = 0x7B;
pub const ADMUX: u16 = 0x7C;
pub const DIDR0: u16 = 0x7E;
pub const DIDR1: u16 = 0x7F;
pub const VECTOR_ADC: u16 = 21;
const PRADC: u8 = 0;
/// AVCC on the Arduino Uno.
pub const AVCC: f64 = 5.0;
/// Internal bandgap reference.
pub const VBG: f64 = 1.1;
/// Temperature sensor output at 25 °C (datasheet table "Temperature vs.
/// Sensor Output Voltage").
pub const TEMP_SENSOR_V: f64 = 0.314;

#[derive(Debug, Clone)]
struct Conv {
    sample_at: u64,
    end: u64,
    sample: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Adc {
    /// Cycle the ADC was enabled at (its prescaler runs from there).
    enabled_at: u64,
    /// The next conversion is the first after enabling.
    first: bool,
    conv: Option<Conv>,
    /// ADCL was read: the data registers keep their value until ADCH is
    /// read.
    locked: bool,
    /// The last result, as converted.
    pub result: u16,
}

impl Adc {
    /// Moves the conversion in time while the ADC clock is stopped.
    pub fn freeze(&mut self, n: u64) {
        self.enabled_at = self.enabled_at.saturating_add(n);
        if let Some(c) = &mut self.conv {
            c.sample_at = c.sample_at.saturating_add(n);
            c.end = c.end.saturating_add(n);
        }
    }
}

impl Atmega328p {
    fn adc_clock(&self) -> u64 {
        let ps = self.peek(ADCSRA) & 7;
        if ps <= 1 { 2 } else { 1 << ps }
    }

    fn adc_on(&self) -> bool {
        bit(self.peek(ADCSRA), 7) && !bit(self.peek(io::PRR), PRADC)
    }

    /// Starts a conversion. `auto`: started by a trigger (13.5 ADC
    /// clocks from now); otherwise at the next ADC clock edge.
    fn adc_start(&mut self, auto: bool) {
        let d = self.adc_clock();
        let now = self.cycles;
        let (start, sample, end) = if self.adc.first {
            let p = now.saturating_sub(self.adc.enabled_at);
            (now + (d - p % d), 27 * d / 2, 25 * d)
        } else if auto {
            (now, 2 * d, 27 * d / 2)
        } else {
            let p = now.saturating_sub(self.adc.enabled_at);
            (now + (d - p % d), 3 * d / 2, 13 * d)
        };
        self.adc.first = false;
        self.adc.conv = Some(Conv {
            sample_at: start + sample,
            end: start + end,
            sample: None,
        });
        let a = self.peek(ADCSRA) | 1 << 6;
        self.poke(ADCSRA, a);
    }

    fn adc_check_reference(&self) -> Result<()> {
        let refs = self.peek(ADMUX) >> 6;
        match refs {
            0 => Err(VsmError::Unsupported(format!(
                "ADC reference AREF (ADMUX.REFS = 0): the AREF pin is not modelled; use AVCC (REFS0 = 1, Arduino's default) or the internal 1.1 V (REFS = 3) (at program address 0x{:04x})",
                self.pc_bytes()
            ))),
            2 => Err(VsmError::Unsupported(format!(
                "ADMUX.REFS = 2 is reserved in the datasheet (at program address 0x{:04x})",
                self.pc_bytes()
            ))),
            _ => Ok(()),
        }
    }

    pub(crate) fn adc_write(&mut self, address: u16, v: u8) -> Result<()> {
        match address {
            ADMUX => {
                let mux = v & 0x0F;
                if matches!(mux, 6 | 7) {
                    return Err(VsmError::Unsupported(format!(
                        "ADMUX = 0x{v:02x}: ADC6 and ADC7 are not on the Arduino Uno's DIP package (at program address 0x{:04x})",
                        self.pc_bytes()
                    )));
                }
                if (9..=13).contains(&mux) {
                    return Err(VsmError::Unsupported(format!(
                        "ADMUX = 0x{v:02x}: channel {mux} is reserved in the datasheet (at program address 0x{:04x})",
                        self.pc_bytes()
                    )));
                }
                self.poke(ADMUX, v & 0xEF);
                let a = self.peek(ADCSRA);
                if bit(a, 7) && (bit(a, 6) || bit(a, 5)) {
                    self.adc_check_reference()?;
                }
                // ADLAR acts on the present result at once.
                if !self.adc.locked {
                    self.adc_store(self.adc.result);
                }
            }
            ADCSRA => {
                let old = self.peek(ADCSRA);
                // ADIF is cleared by writing one; ADSC stays set while
                // converting.
                let adif = bit(old, 4) && !bit(v, 4);
                let mut a = (v & 0xAF) | u8::from(adif) << 4;
                let now = self.cycles;
                if !bit(old, 7) && bit(v, 7) {
                    self.adc.enabled_at = now;
                    self.adc.first = true;
                }
                if !bit(v, 7) {
                    self.adc.conv = None;
                    a &= !(1 << 6);
                    self.poke(ADCSRA, a);
                    return Ok(());
                }
                if bit(v, 5) && (self.peek(ADCSRB) & 7) == 1 {
                    return Err(self.comparator_trigger());
                }
                let converting = self.adc.conv.is_some();
                self.poke(ADCSRA, a | u8::from(converting) << 6);
                if (bit(v, 6) || bit(v, 5)) && !converting {
                    self.adc_check_reference()?;
                }
                if bit(v, 6) && !converting && !bit(self.peek(io::PRR), PRADC) {
                    self.adc_start(false);
                }
            }
            ADCSRB => {
                if bit(v, 6) {
                    return Err(VsmError::Unsupported(format!(
                        "ADCSRB.ACME: the analog comparator is not modelled (at program address 0x{:04x})",
                        self.pc_bytes()
                    )));
                }
                if bit(self.peek(ADCSRA), 5) && (v & 7) == 1 {
                    return Err(self.comparator_trigger());
                }
                self.poke(ADCSRB, v & 0x47);
            }
            DIDR0 => self.poke(DIDR0, v & 0x3F),
            DIDR1 => self.poke(DIDR1, v & 0x03),
            // ADCL and ADCH are read-only.
            _ => {}
        }
        Ok(())
    }

    fn comparator_trigger(&self) -> VsmError {
        VsmError::Unsupported(format!(
            "ADC auto trigger source 1 (analog comparator): the analog comparator is not modelled (at program address 0x{:04x})",
            self.pc_bytes()
        ))
    }

    pub(crate) fn adc_read(&mut self, address: u16) -> u8 {
        match address {
            ADCL => self.adc.locked = true,
            ADCH => self.adc.locked = false,
            _ => {}
        }
        self.peek(address)
    }

    fn adc_store(&mut self, result: u16) {
        let (l, h) = if bit(self.peek(ADMUX), 5) {
            (((result & 3) << 6) as u8, (result >> 2) as u8)
        } else {
            (result as u8, (result >> 8) as u8)
        };
        self.poke(ADCL, l);
        self.poke(ADCH, h);
    }

    fn adc_input(&self, pins: &dyn PinBus) -> (f64, f64) {
        let m = self.peek(ADMUX);
        let vref = if m >> 6 == 3 { VBG } else { AVCC };
        let v = match m & 0x0F {
            ch @ 0..=5 => pins.voltage(PinId(8 + u16::from(ch))),
            8 => TEMP_SENSOR_V,
            14 => VBG,
            _ => 0.0,
        };
        (v, vref)
    }

    /// Advances a conversion to the present cycle.
    pub(crate) fn tick_adc(&mut self, pins: &dyn PinBus) {
        if !self.adc_on() {
            return;
        }
        let now = self.cycles;
        while let Some(c) = &self.adc.conv {
            if c.sample.is_none() && now >= c.sample_at {
                let (v, vref) = self.adc_input(pins);
                if let Some(c) = &mut self.adc.conv {
                    c.sample = Some(v / vref);
                }
                continue;
            }
            if now < c.end {
                break;
            }
            let end = c.end;
            let ratio = c.sample.unwrap_or(0.0);
            let code = (ratio * 1024.0).floor();
            let result = if code.is_nan() {
                0
            } else {
                code.clamp(0.0, 1023.0) as u16
            };
            self.adc.conv = None;
            self.adc.result = result;
            if !self.adc.locked {
                self.adc_store(result);
            }
            let a = self.peek(ADCSRA) | 1 << 4;
            let free = bit(a, 5) && self.peek(ADCSRB) & 7 == 0;
            if free {
                // Free running: the next conversion starts at once.
                let d = self.adc_clock();
                self.adc.conv = Some(Conv {
                    sample_at: end + 3 * d / 2,
                    end: end + 13 * d,
                    sample: None,
                });
                self.poke(ADCSRA, a);
            } else {
                self.poke(ADCSRA, a & !(1 << 6));
            }
        }
    }

    /// CPU cycles until the ADC next does something.
    pub(crate) fn adc_next_event(&self) -> u64 {
        if !self.adc_on() {
            return u64::MAX;
        }
        let now = self.cycles;
        match &self.adc.conv {
            Some(c) if c.sample.is_none() => c.sample_at.saturating_sub(now).max(1),
            Some(c) => c.end.saturating_sub(now).max(1),
            None => u64::MAX,
        }
    }

    /// An interrupt flag rose: start an auto-triggered conversion if it is
    /// the selected trigger.
    pub(crate) fn adc_trigger_flag(&mut self, flags: u16, f: u8) {
        use super::timer::{ICF, OCFA, OCFB, TIFR0, TIFR1, TOV};
        let source = match (flags, f) {
            (io::EIFR, 0) => 2,
            (TIFR0, OCFA) => 3,
            (TIFR0, TOV) => 4,
            (TIFR1, OCFB) => 5,
            (TIFR1, TOV) => 6,
            (TIFR1, ICF) => 7,
            _ => return,
        };
        let a = self.peek(ADCSRA);
        if self.adc_on()
            && bit(a, 5)
            && self.peek(ADCSRB) & 7 == source
            && self.adc.conv.is_none()
            && self.adc_check_reference().is_ok()
        {
            self.adc_start(true);
        }
    }

    /// SLEEP in ADC noise reduction mode starts a conversion.
    pub(crate) fn adc_sleep_start(&mut self) -> Result<()> {
        if self.adc_on() && self.adc.conv.is_none() {
            self.adc_check_reference()?;
            self.adc_start(false);
        }
        Ok(())
    }

    /// The ADC interrupt, clearing ADIF when taken.
    pub(crate) fn adc_pending(&mut self, take: bool) -> Option<u16> {
        let a = self.peek(ADCSRA);
        if bit(a, 3) && bit(a, 4) {
            if take {
                self.poke(ADCSRA, a & !(1 << 4));
            }
            return Some(VECTOR_ADC);
        }
        None
    }

    /// The last conversion result.
    pub fn adc_result(&self) -> u16 {
        self.adc.result
    }

    /// Pins whose digital input is disabled (DIDR0/DIDR1), as a bit mask
    /// by pin id.
    pub(crate) fn digital_disabled(&self) -> u32 {
        u32::from(self.peek(DIDR0) & 0x3F) << 8 | u32::from(self.peek(DIDR1) & 3) << (16 + 6)
    }
}
