//! ATmega328P register names, data-space addresses and reset values, from
//! the register summary of the public ATmega328P datasheet (Microchip
//! DS40002061).
//!
//! Addresses are data-space addresses. A register in the I/O space
//! (0x20..=0x5F) is reached by IN/OUT at `address - 0x20`, and by the bit
//! instructions (SBI, CBI, SBIS, SBIC) when that is below 0x20.

/// Start of the I/O space in data memory.
pub const IO_BASE: u16 = 0x20;
/// First SRAM address.
pub const SRAM_START: u16 = 0x0100;
/// Last SRAM address (2 KiB of SRAM).
pub const RAMEND: u16 = 0x08FF;

pub const PINB: u16 = 0x23;
pub const DDRB: u16 = 0x24;
pub const PORTB: u16 = 0x25;
pub const PINC: u16 = 0x26;
pub const DDRC: u16 = 0x27;
pub const PORTC: u16 = 0x28;
pub const PIND: u16 = 0x29;
pub const DDRD: u16 = 0x2A;
pub const PORTD: u16 = 0x2B;
pub const PCIFR: u16 = 0x3B;
pub const EIFR: u16 = 0x3C;
pub const EIMSK: u16 = 0x3D;
pub const GPIOR0: u16 = 0x3E;
pub const GPIOR1: u16 = 0x4A;
pub const GPIOR2: u16 = 0x4B;
pub const SMCR: u16 = 0x53;
pub const MCUSR: u16 = 0x54;
pub const MCUCR: u16 = 0x55;
pub const SPL: u16 = 0x5D;
pub const SPH: u16 = 0x5E;
pub const SREG: u16 = 0x5F;
pub const PRR: u16 = 0x64;
pub const PCICR: u16 = 0x68;
pub const EICRA: u16 = 0x69;
pub const PCMSK0: u16 = 0x6B;
pub const PCMSK1: u16 = 0x6C;
pub const PCMSK2: u16 = 0x6D;

/// What the model does with a register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Modelled: reads and writes behave as the datasheet says.
    Modelled,
    /// A peripheral that is not modelled yet: it stays in its reset
    /// state. Writing the reset value is accepted; any other value is
    /// "not yet supported".
    Idle,
}

/// One named register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Register {
    pub name: &'static str,
    pub address: u16,
    pub reset: u8,
    pub kind: Kind,
}

const fn m(name: &'static str, address: u16, reset: u8) -> Register {
    Register {
        name,
        address,
        reset,
        kind: Kind::Modelled,
    }
}

const fn i(name: &'static str, address: u16, reset: u8) -> Register {
    Register {
        name,
        address,
        reset,
        kind: Kind::Idle,
    }
}

/// Every register of the ATmega328P, by address.
pub const REGISTERS: [Register; 87] = [
    m("PINB", PINB, 0),
    m("DDRB", DDRB, 0),
    m("PORTB", PORTB, 0),
    m("PINC", PINC, 0),
    m("DDRC", DDRC, 0),
    m("PORTC", PORTC, 0),
    m("PIND", PIND, 0),
    m("DDRD", DDRD, 0),
    m("PORTD", PORTD, 0),
    m("TIFR0", 0x35, 0),
    m("TIFR1", 0x36, 0),
    m("TIFR2", 0x37, 0),
    m("PCIFR", PCIFR, 0),
    m("EIFR", EIFR, 0),
    m("EIMSK", EIMSK, 0),
    m("GPIOR0", GPIOR0, 0),
    m("EECR", 0x3F, 0),
    m("EEDR", 0x40, 0),
    m("EEARL", 0x41, 0),
    m("EEARH", 0x42, 0),
    m("GTCCR", 0x43, 0),
    m("TCCR0A", 0x44, 0),
    m("TCCR0B", 0x45, 0),
    m("TCNT0", 0x46, 0),
    m("OCR0A", 0x47, 0),
    m("OCR0B", 0x48, 0),
    m("GPIOR1", GPIOR1, 0),
    m("GPIOR2", GPIOR2, 0),
    i("SPCR", 0x4C, 0),
    i("SPSR", 0x4D, 0),
    i("SPDR", 0x4E, 0),
    i("ACSR", 0x50, 0),
    m("SMCR", SMCR, 0),
    m("MCUSR", MCUSR, 0x01),
    m("MCUCR", MCUCR, 0),
    i("SPMCSR", 0x57, 0),
    m("SPL", SPL, 0xFF),
    m("SPH", SPH, 0x08),
    m("SREG", SREG, 0),
    m("WDTCSR", 0x60, 0),
    i("CLKPR", 0x61, 0),
    m("PRR", PRR, 0),
    m("OSCCAL", 0x66, 0x80),
    m("PCICR", PCICR, 0),
    m("EICRA", EICRA, 0),
    m("PCMSK0", PCMSK0, 0),
    m("PCMSK1", PCMSK1, 0),
    m("PCMSK2", PCMSK2, 0),
    m("TIMSK0", 0x6E, 0),
    m("TIMSK1", 0x6F, 0),
    m("TIMSK2", 0x70, 0),
    m("ADCL", 0x78, 0),
    m("ADCH", 0x79, 0),
    m("ADCSRA", 0x7A, 0),
    m("ADCSRB", 0x7B, 0),
    m("ADMUX", 0x7C, 0),
    m("DIDR0", 0x7E, 0),
    m("DIDR1", 0x7F, 0),
    m("TCCR1A", 0x80, 0),
    m("TCCR1B", 0x81, 0),
    m("TCCR1C", 0x82, 0),
    m("TCNT1L", 0x84, 0),
    m("TCNT1H", 0x85, 0),
    m("ICR1L", 0x86, 0),
    m("ICR1H", 0x87, 0),
    m("OCR1AL", 0x88, 0),
    m("OCR1AH", 0x89, 0),
    m("OCR1BL", 0x8A, 0),
    m("OCR1BH", 0x8B, 0),
    m("TCCR2A", 0xB0, 0),
    m("TCCR2B", 0xB1, 0),
    m("TCNT2", 0xB2, 0),
    m("OCR2A", 0xB3, 0),
    m("OCR2B", 0xB4, 0),
    m("ASSR", 0xB6, 0),
    i("TWBR", 0xB8, 0),
    i("TWSR", 0xB9, 0xF8),
    i("TWAR", 0xBA, 0xFE),
    i("TWDR", 0xBB, 0xFF),
    i("TWCR", 0xBC, 0),
    i("TWAMR", 0xBD, 0),
    m("UCSR0A", 0xC0, 0x20),
    m("UCSR0B", 0xC1, 0),
    m("UCSR0C", 0xC2, 0x06),
    m("UBRR0L", 0xC4, 0),
    m("UBRR0H", 0xC5, 0),
    m("UDR0", 0xC6, 0),
];

/// The register at a data address.
pub fn register(address: u16) -> Option<&'static Register> {
    REGISTERS.iter().find(|r| r.address == address)
}

/// A register by name (any case).
pub fn by_name(name: &str) -> Option<&'static Register> {
    REGISTERS.iter().find(|r| r.name.eq_ignore_ascii_case(name))
}

/// Name of a data address: a register name, `r0`..`r31`, or hex.
pub fn address_name(address: u16) -> String {
    if address < IO_BASE {
        return format!("r{address}");
    }
    register(address).map_or_else(|| format!("0x{address:04x}"), |r| r.name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_are_unique_and_in_the_peripheral_space() {
        for (k, r) in REGISTERS.iter().enumerate() {
            assert!((IO_BASE..SRAM_START).contains(&r.address), "{}", r.name);
            assert!(
                REGISTERS
                    .iter()
                    .skip(k + 1)
                    .all(|o| o.address != r.address && o.name != r.name),
                "{}",
                r.name
            );
        }
        assert_eq!(by_name("portb").map(|r| r.address), Some(0x25));
        assert_eq!(address_name(0x5F), "SREG");
        assert_eq!(address_name(3), "r3");
        assert_eq!(address_name(0x2C), "0x002c");
    }
}
