//! A small AVR assembler for the ATmega328P, written for CircuitCraft from
//! the public "AVR Instruction Set Manual" (mnemonics, operands, ranges).
//!
//! Syntax (Atmel style):
//! * one instruction per line, `label:` before it, comments after `;` or
//!   `//`; mnemonics, registers and symbols in any case;
//! * code addresses are **word** addresses: labels, `.org`, `jmp`/`call`
//!   operands and the `PC` symbol (the current instruction). `rjmp PC`
//!   loops forever, `brne PC-2` branches two words back. For LPM, double
//!   a label: `ldi ZL, lo8(table*2)`;
//! * numbers: `42`, `0x2A`, `$2A`, `0b101010`, `'A'`; operators
//!   `+ - * / % << >> & ^ | ~` and parentheses; `lo8()`/`low()`,
//!   `hi8()`/`high()`;
//! * directives: `.org n`, `.equ NAME = value`, `.def name = rN`,
//!   `.db 1, 2, "text"` (padded to a whole word), `.dw 0x1234, label`;
//! * the ATmega328P's register names (`PORTB`, `DDRB`, `SREG`, `EICRA`…:
//!   I/O addresses for IN/OUT/SBI, data addresses for the extended ones),
//!   bit names (`PB5`, `DDD2`, `INT0`, `ISC01`, `PCIE0`, `SE`, `PUD`,
//!   `TOIE0`, `COM1A1`, `TXEN0`, `ADSC`, `EEPE`, `WDCE`…), 16-bit register
//!   names (`TCNT1`, `OCR1A`, `ADC`, `UBRR0`, `EEAR`), `RAMEND`, `E2END`
//!   and the vector addresses (`INT0addr`, `OVF0addr`, `URXCaddr`…).

use super::instr::{
    self, Instr, Mode, Op2, OpI, OpMul, Ptr, bit_by_name, mul_by_name, op1_by_name, op2_by_name,
    opi_by_name, regbit_by_name,
};
use super::{FLASH_WORDS, io};
use std::collections::BTreeMap;

/// Largest source accepted, in bytes.
pub const MAX_SOURCE: usize = 1 << 20;
/// Most errors reported at once.
const MAX_ERRORS: usize = 50;

/// One error, on a 1-based source line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsmError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for AsmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// A source line that produced program words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub line: usize,
    /// Word address of the first word.
    pub address: u16,
    pub words: Vec<u16>,
}

/// An assembled program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// Flash words from address 0 to the last one used; gaps are 0xFFFF.
    pub words: Vec<u16>,
    pub listing: Vec<Listing>,
    /// Labels with their word addresses.
    pub labels: BTreeMap<String, u16>,
}

type R<T> = Result<T, String>;

/// Assembles `source`, or lists every error found (up to 50).
pub fn assemble(source: &str) -> Result<Program, Vec<AsmError>> {
    if source.len() > MAX_SOURCE {
        return Err(vec![AsmError {
            line: 0,
            message: format!("the source is larger than {} KiB", MAX_SOURCE / 1024),
        }]);
    }
    let mut a = Assembler::new();
    a.pass(source, false);
    if a.errors.is_empty() {
        a.pass(source, true);
    }
    if !a.errors.is_empty() {
        a.errors.truncate(MAX_ERRORS);
        return Err(a.errors);
    }
    let mut words = vec![0xFFFF; a.top];
    for l in &a.listing {
        for (k, w) in l.words.iter().enumerate() {
            if let Some(x) = words.get_mut(usize::from(l.address) + k) {
                *x = *w;
            }
        }
    }
    Ok(Program {
        words,
        listing: a.listing,
        labels: a.labels,
    })
}

/// Assembly text of program words, one `(word address, text)` per
/// instruction; words that are no instruction show as `.dw`.
pub fn disassemble(words: &[u16]) -> Vec<(u16, String)> {
    let mut out = Vec::new();
    let mut k = 0usize;
    while k < words.len().min(FLASH_WORDS) {
        let w = words.get(k).copied().unwrap_or(0xFFFF);
        let next = words.get(k + 1).copied().unwrap_or(0xFFFF);
        let (text, n) = match Instr::decode(w, next) {
            Some(i) => (i.to_string(), usize::from(i.words())),
            None => (format!(".dw 0x{w:04x}"), 1),
        };
        out.push((k as u16, text));
        k += n;
    }
    out
}

struct Assembler {
    pc: usize,
    top: usize,
    final_pass: bool,
    labels: BTreeMap<String, u16>,
    equs: BTreeMap<String, i64>,
    defs: BTreeMap<String, u8>,
    listing: Vec<Listing>,
    errors: Vec<AsmError>,
    used: Vec<bool>,
}

/// Predefined symbols: register addresses, bit names, vectors.
fn builtin(name: &str) -> Option<i64> {
    let up = name.to_ascii_uppercase();
    if let Some(r) = io::by_name(&up) {
        let a = r.address;
        return Some(i64::from(if a < 0x60 { a - io::IO_BASE } else { a }));
    }
    let fixed: &[(&str, i64)] = &[
        ("RAMEND", i64::from(io::RAMEND)),
        ("SRAM_START", i64::from(io::SRAM_START)),
        ("FLASHEND", (FLASH_WORDS - 1) as i64),
        ("INT0ADDR", 0x0002),
        ("INT1ADDR", 0x0004),
        ("PCI0ADDR", 0x0006),
        ("PCI1ADDR", 0x0008),
        ("PCI2ADDR", 0x000A),
        ("WDTADDR", 0x000C),
        ("OC2AADDR", 0x000E),
        ("OC2BADDR", 0x0010),
        ("OVF2ADDR", 0x0012),
        ("ICP1ADDR", 0x0014),
        ("OC1AADDR", 0x0016),
        ("OC1BADDR", 0x0018),
        ("OVF1ADDR", 0x001A),
        ("OC0AADDR", 0x001C),
        ("OC0BADDR", 0x001E),
        ("OVF0ADDR", 0x0020),
        ("SPIADDR", 0x0022),
        ("URXCADDR", 0x0024),
        ("UDREADDR", 0x0026),
        ("UTXCADDR", 0x0028),
        ("ADCCADDR", 0x002A),
        ("ERDYADDR", 0x002C),
        ("ACIADDR", 0x002E),
        ("TWIADDR", 0x0030),
        ("SPMRADDR", 0x0032),
        ("ISC00", 0),
        ("ISC01", 1),
        ("ISC10", 2),
        ("ISC11", 3),
        ("INT0", 0),
        ("INT1", 1),
        ("INTF0", 0),
        ("INTF1", 1),
        ("PCIE0", 0),
        ("PCIE1", 1),
        ("PCIE2", 2),
        ("PCIF0", 0),
        ("PCIF1", 1),
        ("PCIF2", 2),
        ("SE", 0),
        ("SM0", 1),
        ("SM1", 2),
        ("SM2", 3),
        ("PUD", 4),
        ("SREG_C", 0),
        ("SREG_Z", 1),
        ("SREG_N", 2),
        ("SREG_V", 3),
        ("SREG_S", 4),
        ("SREG_H", 5),
        ("SREG_T", 6),
        ("SREG_I", 7),
        ("TOIE0", 0),
        ("OCIE0A", 1),
        ("OCIE0B", 2),
        ("TOV0", 0),
        ("OCF0A", 1),
        ("OCF0B", 2),
        ("WGM00", 0),
        ("WGM01", 1),
        ("COM0B0", 4),
        ("COM0B1", 5),
        ("COM0A0", 6),
        ("COM0A1", 7),
        ("CS00", 0),
        ("CS01", 1),
        ("CS02", 2),
        ("WGM02", 3),
        ("FOC0B", 6),
        ("FOC0A", 7),
        ("WGM10", 0),
        ("WGM11", 1),
        ("COM1B0", 4),
        ("COM1B1", 5),
        ("COM1A0", 6),
        ("COM1A1", 7),
        ("CS10", 0),
        ("CS11", 1),
        ("CS12", 2),
        ("WGM12", 3),
        ("WGM13", 4),
        ("ICES1", 6),
        ("ICNC1", 7),
        ("FOC1B", 6),
        ("FOC1A", 7),
        ("TOIE1", 0),
        ("OCIE1A", 1),
        ("OCIE1B", 2),
        ("ICIE1", 5),
        ("TOV1", 0),
        ("OCF1A", 1),
        ("OCF1B", 2),
        ("ICF1", 5),
        ("WGM20", 0),
        ("WGM21", 1),
        ("COM2B0", 4),
        ("COM2B1", 5),
        ("COM2A0", 6),
        ("COM2A1", 7),
        ("CS20", 0),
        ("CS21", 1),
        ("CS22", 2),
        ("WGM22", 3),
        ("FOC2B", 6),
        ("FOC2A", 7),
        ("TOIE2", 0),
        ("OCIE2A", 1),
        ("OCIE2B", 2),
        ("TOV2", 0),
        ("OCF2A", 1),
        ("OCF2B", 2),
        ("TCR2BUB", 0),
        ("TCR2AUB", 1),
        ("OCR2BUB", 2),
        ("OCR2AUB", 3),
        ("TCN2UB", 4),
        ("AS2", 5),
        ("EXCLK", 6),
        ("PSRSYNC", 0),
        ("PSRASY", 1),
        ("TSM", 7),
        ("RXC0", 7),
        ("TXC0", 6),
        ("UDRE0", 5),
        ("FE0", 4),
        ("DOR0", 3),
        ("UPE0", 2),
        ("U2X0", 1),
        ("MPCM0", 0),
        ("RXCIE0", 7),
        ("TXCIE0", 6),
        ("UDRIE0", 5),
        ("RXEN0", 4),
        ("TXEN0", 3),
        ("UCSZ02", 2),
        ("RXB80", 1),
        ("TXB80", 0),
        ("UMSEL01", 7),
        ("UMSEL00", 6),
        ("UPM01", 5),
        ("UPM00", 4),
        ("USBS0", 3),
        ("UCSZ01", 2),
        ("UCSZ00", 1),
        ("UCPOL0", 0),
        ("REFS1", 7),
        ("REFS0", 6),
        ("ADLAR", 5),
        ("MUX3", 3),
        ("MUX2", 2),
        ("MUX1", 1),
        ("MUX0", 0),
        ("ADEN", 7),
        ("ADSC", 6),
        ("ADATE", 5),
        ("ADIF", 4),
        ("ADIE", 3),
        ("ADPS2", 2),
        ("ADPS1", 1),
        ("ADPS0", 0),
        ("ACME", 6),
        ("ADTS2", 2),
        ("ADTS1", 1),
        ("ADTS0", 0),
        ("ADC0D", 0),
        ("ADC1D", 1),
        ("ADC2D", 2),
        ("ADC3D", 3),
        ("ADC4D", 4),
        ("ADC5D", 5),
        ("AIN1D", 1),
        ("AIN0D", 0),
        ("EEPM1", 5),
        ("EEPM0", 4),
        ("EERIE", 3),
        ("EEMPE", 2),
        ("EEPE", 1),
        ("EERE", 0),
        ("WDIF", 7),
        ("WDIE", 6),
        ("WDP3", 5),
        ("WDCE", 4),
        ("WDE", 3),
        ("WDP2", 2),
        ("WDP1", 1),
        ("WDP0", 0),
        ("WDRF", 3),
        ("BORF", 2),
        ("EXTRF", 1),
        ("PORF", 0),
        ("PRTWI", 7),
        ("PRTIM2", 6),
        ("PRTIM0", 5),
        ("PRTIM1", 3),
        ("PRSPI", 2),
        ("PRUSART0", 1),
        ("PRADC", 0),
        // 16-bit registers by their low byte (data addresses).
        ("TCNT1", 0x84),
        ("ICR1", 0x86),
        ("OCR1A", 0x88),
        ("OCR1B", 0x8A),
        ("UBRR0", 0xC4),
        ("ADC", 0x78),
        ("ADCW", 0x78),
        // EEAR is in the I/O space.
        ("EEAR", 0x21),
        ("E2END", 0x3FF),
    ];
    if let Some((_, v)) = fixed.iter().find(|(n, _)| *n == up) {
        return Some(*v);
    }
    // Port bits: PB5, PORTB5, DDB5, PINB5, PCINT0..23.
    let bit_of = |rest: &str| rest.parse::<i64>().ok().filter(|b| (0..8).contains(b));
    for prefix in ["PORT", "DD", "PIN", "P"] {
        if let Some(rest) = up.strip_prefix(prefix) {
            let mut c = rest.chars();
            if let Some('B' | 'C' | 'D') = c.next()
                && let Some(b) = bit_of(c.as_str())
            {
                return Some(b);
            }
        }
    }
    if let Some(n) = up.strip_prefix("PCINT") {
        return n
            .parse::<i64>()
            .ok()
            .filter(|n| (0..24).contains(n))
            .map(|n| n % 8);
    }
    None
}

impl Assembler {
    fn new() -> Self {
        Self {
            pc: 0,
            top: 0,
            final_pass: false,
            labels: BTreeMap::new(),
            equs: BTreeMap::new(),
            defs: BTreeMap::new(),
            listing: Vec::new(),
            errors: Vec::new(),
            used: vec![false; FLASH_WORDS],
        }
    }

    fn error(&mut self, line: usize, message: String) {
        if self.errors.len() <= MAX_ERRORS {
            self.errors.push(AsmError { line, message });
        }
    }

    fn pass(&mut self, source: &str, final_pass: bool) {
        self.pc = 0;
        self.final_pass = final_pass;
        self.equs.clear();
        self.defs.clear();
        for (k, raw) in source.lines().enumerate() {
            let line = k + 1;
            if let Err(e) = self.line(raw, line) {
                self.error(line, e);
            }
            if self.errors.len() > MAX_ERRORS {
                return;
            }
        }
    }

    fn line(&mut self, raw: &str, line: usize) -> R<()> {
        let mut text = strip_comment(raw).trim();
        // Labels (several may share a line).
        while let Some((head, rest)) = split_label(text) {
            if !is_ident(head) {
                return Err(format!("`{head}` is not a valid label name"));
            }
            let key = head.to_ascii_lowercase();
            let here = u16::try_from(self.pc).map_err(|_| "label beyond the flash".to_owned())?;
            if !self.final_pass {
                if self.labels.contains_key(&key) {
                    return Err(format!("label `{head}` is defined twice"));
                }
                if builtin(head).is_some() || parse_reg(head).is_some() {
                    return Err(format!("`{head}` is a register or built-in name"));
                }
                self.labels.insert(key, here);
            }
            text = rest.trim();
        }
        if text.is_empty() {
            return Ok(());
        }
        let (word, rest) = match text.find(char::is_whitespace) {
            Some(i) => (
                text.get(..i).unwrap_or(""),
                text.get(i..).unwrap_or("").trim(),
            ),
            None => (text, ""),
        };
        let mnemonic = word.to_ascii_lowercase();
        if let Some(d) = mnemonic.strip_prefix('.') {
            return self.directive(d, rest, line);
        }
        let ops = split_operands(rest);
        let size = instr_size(&mnemonic);
        let start = self.pc;
        let words = if self.final_pass {
            let i = self.instruction(&mnemonic, &ops)?;
            i.encode()
        } else {
            if size == 0 {
                return Err(format!("unknown instruction `{word}`"));
            }
            vec![0; size]
        };
        self.emit(start, words, line)
    }

    fn emit(&mut self, start: usize, words: Vec<u16>, line: usize) -> R<()> {
        let end = start + words.len();
        if end > FLASH_WORDS {
            return Err(format!(
                "the program does not fit in the {FLASH_WORDS}-word flash"
            ));
        }
        if !self.final_pass {
            for k in start..end {
                if let Some(u) = self.used.get_mut(k) {
                    if *u {
                        return Err(format!("address 0x{k:04x} is used twice (check .org)"));
                    }
                    *u = true;
                }
            }
        } else {
            self.listing.push(Listing {
                line,
                address: start as u16,
                words,
            });
        }
        self.pc = end;
        self.top = self.top.max(end);
        Ok(())
    }

    fn directive(&mut self, d: &str, rest: &str, line: usize) -> R<()> {
        match d {
            "org" => {
                let v = self.eval(rest, true)?;
                let v = usize::try_from(v)
                    .ok()
                    .filter(|v| *v < FLASH_WORDS)
                    .ok_or_else(|| format!(".org {v} is outside the flash (0..{FLASH_WORDS})"))?;
                self.pc = v;
                Ok(())
            }
            "equ" | "set" => {
                let (name, value) = split_assign(rest)?;
                if !is_ident(name) {
                    return Err(format!("`{name}` is not a valid name"));
                }
                let v = self.eval(value, true)?;
                self.equs.insert(name.to_ascii_lowercase(), v);
                Ok(())
            }
            "def" => {
                let (name, value) = split_assign(rest)?;
                let r = parse_reg(value)
                    .or_else(|| self.defs.get(&value.to_ascii_lowercase()).copied())
                    .ok_or_else(|| format!("`{value}` is not a register"))?;
                if !is_ident(name) {
                    return Err(format!("`{name}` is not a valid name"));
                }
                self.defs.insert(name.to_ascii_lowercase(), r);
                Ok(())
            }
            "db" | "byte" => {
                let mut bytes = Vec::new();
                for item in split_operands(rest) {
                    if let Some(s) = item.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                        bytes.extend(unescape(s)?.bytes());
                    } else {
                        let v = self.eval(item, false)?;
                        let b = u8::try_from(v)
                            .or_else(|_| i8::try_from(v).map(|b| b as u8))
                            .map_err(|_| format!("{v} does not fit in a byte"))?;
                        bytes.push(b);
                    }
                }
                if bytes.len() % 2 == 1 {
                    bytes.push(0);
                }
                let words = bytes
                    .chunks(2)
                    .map(|c| {
                        u16::from_le_bytes([
                            c.first().copied().unwrap_or(0),
                            c.get(1).copied().unwrap_or(0),
                        ])
                    })
                    .collect();
                self.emit(self.pc, words, line)
            }
            "dw" | "word" => {
                let mut words = Vec::new();
                for item in split_operands(rest) {
                    let v = self.eval(item, false)?;
                    let w = u16::try_from(v)
                        .or_else(|_| i16::try_from(v).map(|w| w as u16))
                        .map_err(|_| format!("{v} does not fit in a word"))?;
                    words.push(w);
                }
                self.emit(self.pc, words, line)
            }
            "include" | "device" | "cseg" | "list" | "nolist" | "exit" => {
                if d == "include" {
                    // The ATmega328P definitions are built in.
                    Ok(())
                } else if d == "device" && !rest.trim().eq_ignore_ascii_case("atmega328p") {
                    Err(format!("not yet supported: device {}", rest.trim()))
                } else {
                    Ok(())
                }
            }
            _ => Err(format!("unknown directive `.{d}`")),
        }
    }

    // --- operands ------------------------------------------------------------

    fn reg(&self, text: &str) -> R<u8> {
        let t = text.trim();
        parse_reg(t)
            .or_else(|| self.defs.get(&t.to_ascii_lowercase()).copied())
            .ok_or_else(|| format!("expected a register (r0..r31), found `{t}`"))
    }

    fn reg_in(&self, text: &str, lo: u8, hi: u8) -> R<u8> {
        let r = self.reg(text)?;
        if (lo..=hi).contains(&r) {
            Ok(r)
        } else {
            Err(format!("this instruction takes r{lo}..r{hi}, not r{r}"))
        }
    }

    /// A register pair `r24` or `r25:r24`, low register even.
    fn pair(&self, text: &str, allowed: &[u8]) -> R<u8> {
        let low = match text.split_once(':') {
            Some((hi, lo)) => {
                let (h, l) = (self.reg(hi)?, self.reg(lo)?);
                if h != l.wrapping_add(1) {
                    return Err(format!("`{text}` is not a register pair"));
                }
                l
            }
            None => self.reg(text)?,
        };
        if allowed.contains(&low) {
            Ok(low)
        } else {
            let names: Vec<String> = allowed.iter().map(|r| format!("r{r}")).collect();
            Err(format!(
                "this instruction takes the pair starting at {}, not r{low}",
                names.join(", ")
            ))
        }
    }

    fn value(&self, text: &str, lo: i64, hi: i64, what: &str) -> R<i64> {
        let v = self.eval(text, false)?;
        if (lo..=hi).contains(&v) || !self.final_pass {
            Ok(v)
        } else {
            Err(format!("{what} {v} is out of range ({lo}..{hi})"))
        }
    }

    fn byte(&self, text: &str) -> R<u8> {
        let v = self.value(text, -128, 255, "constant")?;
        Ok(v as u8)
    }

    /// A relative jump to `text` (a word address) in `bits` bits.
    fn relative(&self, text: &str, bits: u32) -> R<i16> {
        let target = self.eval(text, false)?;
        let k = target - (self.pc as i64 + 1);
        let span = 1i64 << (bits - 1);
        if !self.final_pass {
            return Ok(0);
        }
        if (-span..span).contains(&k) {
            Ok(k as i16)
        } else {
            Err(format!(
                "jump target is {k} words away; this instruction reaches {}..{} (use jmp or rjmp)",
                -span,
                span - 1
            ))
        }
    }

    fn ptr(&self, text: &str) -> R<(Ptr, Mode)> {
        let t = text.trim().to_ascii_uppercase();
        let p = |c: &str| match c {
            "X" => Some(Ptr::X),
            "Y" => Some(Ptr::Y),
            "Z" => Some(Ptr::Z),
            _ => None,
        };
        if let Some(rest) = t.strip_prefix('-')
            && let Some(ptr) = p(rest.trim())
        {
            return Ok((ptr, Mode::PreDec));
        }
        if let Some(rest) = t.strip_suffix('+')
            && let Some(ptr) = p(rest.trim())
        {
            return Ok((ptr, Mode::PostInc));
        }
        if let Some(ptr) = p(&t) {
            return Ok((ptr, Mode::Plain));
        }
        Err(format!(
            "expected X, Y or Z (with + or -), found `{}`",
            text.trim()
        ))
    }

    /// `Y+q` / `Z+q`.
    fn displacement(&self, text: &str) -> R<(Ptr, u8)> {
        let t = text.trim();
        let (head, q) = t
            .split_once('+')
            .ok_or_else(|| format!("expected Y+q or Z+q, found `{t}`"))?;
        let ptr = match head.trim().to_ascii_uppercase().as_str() {
            "Y" => Ptr::Y,
            "Z" => Ptr::Z,
            _ => return Err(format!("displacement works with Y or Z, not `{head}`")),
        };
        let q = self.value(q, 0, 63, "displacement")?;
        Ok((ptr, q as u8))
    }

    fn eval(&self, text: &str, constant: bool) -> R<i64> {
        let mut p = Expr {
            s: text.trim().as_bytes(),
            k: 0,
            a: self,
            constant,
        };
        let v = p.expr(0)?;
        p.ws();
        if p.k < p.s.len() {
            return Err(format!("cannot read `{}`", text.trim()));
        }
        Ok(v)
    }

    fn symbol(&self, name: &str, constant: bool) -> R<i64> {
        let key = name.to_ascii_lowercase();
        if key == "pc" {
            return Ok(self.pc as i64);
        }
        if let Some(v) = self.equs.get(&key) {
            return Ok(*v);
        }
        if let Some(v) = self.labels.get(&key) {
            return Ok(i64::from(*v));
        }
        if let Some(v) = builtin(name) {
            return Ok(v);
        }
        if self.final_pass || constant {
            Err(format!("unknown symbol `{name}`"))
        } else {
            Ok(0)
        }
    }

    fn count(&self, m: &str, ops: &[&str], n: usize) -> R<()> {
        if ops.len() == n {
            Ok(())
        } else {
            Err(format!(
                "`{m}` takes {n} operand{}, found {}",
                if n == 1 { "" } else { "s" },
                ops.len()
            ))
        }
    }

    fn instruction(&self, m: &str, ops: &[&str]) -> R<Instr> {
        let op = |k: usize| ops.get(k).copied().unwrap_or("");
        let high = |t: &str| self.reg_in(t, 16, 31);
        if let Some(op2) = op2_by_name(m) {
            self.count(m, ops, 2)?;
            return Ok(Instr::Alu {
                op: op2,
                d: self.reg(op(0))?,
                r: self.reg(op(1))?,
            });
        }
        if let Some(opi) = opi_by_name(m) {
            self.count(m, ops, 2)?;
            return Ok(Instr::Imm {
                op: opi,
                d: high(op(0))?,
                k: self.byte(op(1))?,
            });
        }
        if let Some(op1) = op1_by_name(m) {
            self.count(m, ops, 1)?;
            return Ok(Instr::One {
                op: op1,
                d: self.reg(op(0))?,
            });
        }
        if let Some(mul) = mul_by_name(m) {
            self.count(m, ops, 2)?;
            let hi = if mul == OpMul::Muls { 31 } else { 23 };
            return Ok(Instr::Mul2 {
                op: mul,
                d: self.reg_in(op(0), 16, hi)?,
                r: self.reg_in(op(1), 16, hi)?,
            });
        }
        if let Some(b) = bit_by_name(m) {
            self.count(m, ops, 2)?;
            return Ok(Instr::Bit {
                op: b,
                a: self.value(op(0), 0, 31, "I/O address")? as u8,
                b: self.value(op(1), 0, 7, "bit")? as u8,
            });
        }
        if let Some(rb) = regbit_by_name(m) {
            self.count(m, ops, 2)?;
            return Ok(Instr::RegBit {
                op: rb,
                r: self.reg(op(0))?,
                b: self.value(op(1), 0, 7, "bit")? as u8,
            });
        }
        if let Some(s) = instr::branch_names()
            .iter()
            .position(|(a, b)| *a == m || *b == m)
        {
            self.count(m, ops, 1)?;
            let set = instr::branch_names().get(s).is_some_and(|(a, _)| *a == m);
            let k = self.relative(op(0), 7)? as i8;
            let s = s as u8;
            return Ok(if set {
                Instr::Brbs { s, k }
            } else {
                Instr::Brbc { s, k }
            });
        }
        if let Some(s) = instr::flag_names()
            .iter()
            .position(|(a, b)| *a == m || *b == m)
        {
            self.count(m, ops, 0)?;
            let set = instr::flag_names().get(s).is_some_and(|(a, _)| *a == m);
            let s = s as u8;
            return Ok(if set {
                Instr::Bset { s }
            } else {
                Instr::Bclr { s }
            });
        }
        let none = |i: Instr| -> R<Instr> {
            self.count(m, ops, 0)?;
            Ok(i)
        };
        match m {
            "nop" => none(Instr::Nop),
            "ret" => none(Instr::Ret),
            "reti" => none(Instr::Reti),
            "ijmp" => none(Instr::Ijmp),
            "icall" => none(Instr::Icall),
            "sleep" => none(Instr::Sleep),
            "break" => none(Instr::Break),
            "wdr" => none(Instr::Wdr),
            "spm" => none(Instr::Spm),
            "lsl" | "rol" | "tst" | "clr" => {
                self.count(m, ops, 1)?;
                let d = self.reg(op(0))?;
                let op = match m {
                    "lsl" => Op2::Add,
                    "rol" => Op2::Adc,
                    "tst" => Op2::And,
                    _ => Op2::Eor,
                };
                Ok(Instr::Alu { op, d, r: d })
            }
            "ser" => {
                self.count(m, ops, 1)?;
                Ok(Instr::Imm {
                    op: OpI::Ldi,
                    d: high(op(0))?,
                    k: 0xFF,
                })
            }
            "sbr" | "cbr" => {
                self.count(m, ops, 2)?;
                let k = self.byte(op(1))?;
                Ok(Instr::Imm {
                    op: if m == "sbr" { OpI::Ori } else { OpI::Andi },
                    d: high(op(0))?,
                    k: if m == "sbr" { k } else { !k },
                })
            }
            "brsh" | "brlo" => {
                self.count(m, ops, 1)?;
                let k = self.relative(op(0), 7)? as i8;
                Ok(if m == "brlo" {
                    Instr::Brbs { s: 0, k }
                } else {
                    Instr::Brbc { s: 0, k }
                })
            }
            "brbs" | "brbc" => {
                self.count(m, ops, 2)?;
                let s = self.value(op(0), 0, 7, "SREG bit")? as u8;
                let k = self.relative(op(1), 7)? as i8;
                Ok(if m == "brbs" {
                    Instr::Brbs { s, k }
                } else {
                    Instr::Brbc { s, k }
                })
            }
            "bset" | "bclr" => {
                self.count(m, ops, 1)?;
                let s = self.value(op(0), 0, 7, "SREG bit")? as u8;
                Ok(if m == "bset" {
                    Instr::Bset { s }
                } else {
                    Instr::Bclr { s }
                })
            }
            "movw" => {
                self.count(m, ops, 2)?;
                let even: Vec<u8> = (0..32).step_by(2).collect();
                Ok(Instr::Movw {
                    d: self.pair(op(0), &even)?,
                    r: self.pair(op(1), &even)?,
                })
            }
            "adiw" | "sbiw" => {
                self.count(m, ops, 2)?;
                let d = self.pair_or_ptr(op(0))?;
                let k = self.value(op(1), 0, 63, "constant")? as u8;
                Ok(if m == "adiw" {
                    Instr::Adiw { d, k }
                } else {
                    Instr::Sbiw { d, k }
                })
            }
            "rjmp" | "rcall" => {
                self.count(m, ops, 1)?;
                let k = self.relative(op(0), 12)?;
                Ok(if m == "rjmp" {
                    Instr::Rjmp { k }
                } else {
                    Instr::Rcall { k }
                })
            }
            "jmp" | "call" => {
                self.count(m, ops, 1)?;
                let k = self.value(op(0), 0, FLASH_WORDS as i64 - 1, "address")? as u32;
                Ok(if m == "jmp" {
                    Instr::Jmp { k }
                } else {
                    Instr::Call { k }
                })
            }
            "in" => {
                self.count(m, ops, 2)?;
                Ok(Instr::In {
                    d: self.reg(op(0))?,
                    a: self.value(op(1), 0, 63, "I/O address")? as u8,
                })
            }
            "out" => {
                self.count(m, ops, 2)?;
                Ok(Instr::Out {
                    a: self.value(op(0), 0, 63, "I/O address")? as u8,
                    r: self.reg(op(1))?,
                })
            }
            "push" => {
                self.count(m, ops, 1)?;
                Ok(Instr::Push {
                    r: self.reg(op(0))?,
                })
            }
            "pop" => {
                self.count(m, ops, 1)?;
                Ok(Instr::Pop {
                    d: self.reg(op(0))?,
                })
            }
            "lds" => {
                self.count(m, ops, 2)?;
                Ok(Instr::Lds {
                    d: self.reg(op(0))?,
                    k: self.value(op(1), 0, 0xFFFF, "address")? as u16,
                })
            }
            "sts" => {
                self.count(m, ops, 2)?;
                Ok(Instr::Sts {
                    k: self.value(op(0), 0, 0xFFFF, "address")? as u16,
                    r: self.reg(op(1))?,
                })
            }
            "ld" => {
                self.count(m, ops, 2)?;
                let d = self.reg(op(0))?;
                let (ptr, mode) = self.ptr(op(1))?;
                Ok(plain_to_disp(Instr::Ld { d, ptr, mode }))
            }
            "st" => {
                self.count(m, ops, 2)?;
                let (ptr, mode) = self.ptr(op(0))?;
                let r = self.reg(op(1))?;
                Ok(plain_to_disp(Instr::St { r, ptr, mode }))
            }
            "ldd" => {
                self.count(m, ops, 2)?;
                let d = self.reg(op(0))?;
                let (ptr, q) = self.displacement(op(1))?;
                Ok(Instr::Ldd { d, ptr, q })
            }
            "std" => {
                self.count(m, ops, 2)?;
                let (ptr, q) = self.displacement(op(0))?;
                let r = self.reg(op(1))?;
                Ok(Instr::Std { r, ptr, q })
            }
            "lpm" => match ops.len() {
                0 => Ok(Instr::LpmR0),
                2 => {
                    let d = self.reg(op(0))?;
                    let (ptr, mode) = self.ptr(op(1))?;
                    match (ptr, mode) {
                        (Ptr::Z, Mode::Plain) => Ok(Instr::Lpm { d, inc: false }),
                        (Ptr::Z, Mode::PostInc) => Ok(Instr::Lpm { d, inc: true }),
                        _ => Err("lpm reads through Z or Z+".into()),
                    }
                }
                _ => Err("`lpm` takes no operands or two (lpm r0, Z+)".into()),
            },
            _ => Err(format!("unknown instruction `{m}`")),
        }
    }

    fn pair_or_ptr(&self, text: &str) -> R<u8> {
        match text.trim().to_ascii_uppercase().as_str() {
            "X" => Ok(26),
            "Y" => Ok(28),
            "Z" => Ok(30),
            _ => self.pair(text, &[24, 26, 28, 30]),
        }
    }
}

/// `ld r, Y` is `ldd r, Y+0` (the same word).
fn plain_to_disp(i: Instr) -> Instr {
    match i {
        Instr::Ld {
            d,
            ptr: ptr @ (Ptr::Y | Ptr::Z),
            mode: Mode::Plain,
        } => Instr::Ldd { d, ptr, q: 0 },
        Instr::St {
            r,
            ptr: ptr @ (Ptr::Y | Ptr::Z),
            mode: Mode::Plain,
        } => Instr::Std { r, ptr, q: 0 },
        other => other,
    }
}

/// Words a mnemonic takes (0 = unknown).
fn instr_size(m: &str) -> usize {
    match m {
        "jmp" | "call" | "lds" | "sts" => 2,
        "nop" | "ret" | "reti" | "ijmp" | "icall" | "sleep" | "break" | "wdr" | "spm" | "lsl"
        | "rol" | "tst" | "clr" | "ser" | "sbr" | "cbr" | "brsh" | "brlo" | "brbs" | "brbc"
        | "bset" | "bclr" | "movw" | "adiw" | "sbiw" | "rjmp" | "rcall" | "in" | "out" | "push"
        | "pop" | "ld" | "st" | "ldd" | "std" | "lpm" => 1,
        _ => {
            let known = op2_by_name(m).is_some()
                || opi_by_name(m).is_some()
                || op1_by_name(m).is_some()
                || mul_by_name(m).is_some()
                || bit_by_name(m).is_some()
                || regbit_by_name(m).is_some()
                || instr::branch_names()
                    .iter()
                    .any(|(a, b)| *a == m || *b == m)
                || instr::flag_names().iter().any(|(a, b)| *a == m || *b == m);
            usize::from(known)
        }
    }
}

fn parse_reg(t: &str) -> Option<u8> {
    let l = t.trim().to_ascii_lowercase();
    let alias = ["xl", "xh", "yl", "yh", "zl", "zh"];
    if let Some(k) = alias.iter().position(|a| *a == l) {
        return Some(26 + k as u8);
    }
    let n: u8 = l.strip_prefix('r')?.parse().ok()?;
    (n < 32).then_some(n)
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    c.next()
        .is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

/// Splits `label: rest`, unless the colon belongs to a register pair.
fn split_label(text: &str) -> Option<(&str, &str)> {
    let i = text.find(':')?;
    let head = text.get(..i)?.trim();
    if head.contains(char::is_whitespace) || head.contains(',') {
        return None;
    }
    Some((head, text.get(i + 1..)?))
}

fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut prev = ' ';
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) if c == q && prev != '\\' => quote = None,
            Some(_) => {}
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                } else if c == ';' || (c == '/' && prev == '/') {
                    let cut = if c == '/' { i - 1 } else { i };
                    return line.get(..cut).unwrap_or(line);
                }
            }
        }
        prev = c;
    }
    line
}

/// Splits operands at top-level commas.
fn split_operands(text: &str) -> Vec<&str> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut start = 0;
    let mut prev = ' ';
    for (i, c) in text.char_indices() {
        match quote {
            Some(q) if c == q && prev != '\\' => quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => quote = Some(c),
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 0 => {
                    out.push(text.get(start..i).unwrap_or("").trim());
                    start = i + 1;
                }
                _ => {}
            },
        }
        prev = c;
    }
    out.push(text.get(start..).unwrap_or("").trim());
    out
}

fn split_assign(text: &str) -> R<(&str, &str)> {
    let (a, b) = text
        .split_once('=')
        .or_else(|| text.split_once(','))
        .ok_or_else(|| format!("expected `name = value`, found `{}`", text.trim()))?;
    Ok((a.trim(), b.trim()))
}

fn unescape(s: &str) -> R<String> {
    let mut out = String::new();
    let mut c = s.chars();
    while let Some(x) = c.next() {
        if x == '\\' {
            match c.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('0') => out.push('\0'),
                Some(y @ ('\\' | '"' | '\'')) => out.push(y),
                other => return Err(format!("unknown escape \\{}", other.unwrap_or(' '))),
            }
        } else if x.is_ascii() {
            out.push(x);
        } else {
            return Err(format!("`{x}` is not an ASCII character"));
        }
    }
    Ok(out)
}

/// Expression reader (precedence climbing).
struct Expr<'a> {
    s: &'a [u8],
    k: usize,
    a: &'a Assembler,
    constant: bool,
}

impl Expr<'_> {
    fn ws(&mut self) {
        while self.s.get(self.k).is_some_and(|c| c.is_ascii_whitespace()) {
            self.k += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.k).copied()
    }

    fn binary(&mut self) -> Option<(&'static str, u8)> {
        self.ws();
        let two = (self.peek()?, self.s.get(self.k + 1).copied());
        let op = match two {
            (b'<', Some(b'<')) => ("<<", 4),
            (b'>', Some(b'>')) => (">>", 4),
            (b'*', _) => ("*", 6),
            (b'/', _) => ("/", 6),
            (b'%', _) => ("%", 6),
            (b'+', _) => ("+", 5),
            (b'-', _) => ("-", 5),
            (b'&', _) => ("&", 3),
            (b'^', _) => ("^", 2),
            (b'|', _) => ("|", 1),
            _ => return None,
        };
        Some(op)
    }

    fn expr(&mut self, min: u8) -> R<i64> {
        let mut lhs = self.unary()?;
        while let Some((op, prec)) = self.binary() {
            if prec < min {
                break;
            }
            self.k += op.len();
            let rhs = self.expr(prec + 1)?;
            lhs = match op {
                "+" => lhs.wrapping_add(rhs),
                "-" => lhs.wrapping_sub(rhs),
                "*" => lhs.wrapping_mul(rhs),
                "/" | "%" => {
                    if rhs == 0 {
                        return Err("division by zero".into());
                    }
                    if op == "/" {
                        lhs.wrapping_div(rhs)
                    } else {
                        lhs.wrapping_rem(rhs)
                    }
                }
                "<<" | ">>" => {
                    let n = u32::try_from(rhs)
                        .ok()
                        .filter(|n| *n < 63)
                        .ok_or("shift out of range")?;
                    if op == "<<" { lhs << n } else { lhs >> n }
                }
                "&" => lhs & rhs,
                "^" => lhs ^ rhs,
                _ => lhs | rhs,
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> R<i64> {
        self.ws();
        match self.peek() {
            Some(b'-') => {
                self.k += 1;
                Ok(self.unary()?.wrapping_neg())
            }
            Some(b'~') => {
                self.k += 1;
                Ok(!self.unary()?)
            }
            Some(b'+') => {
                self.k += 1;
                self.unary()
            }
            Some(b'(') => {
                self.k += 1;
                let v = self.expr(0)?;
                self.ws();
                if self.peek() != Some(b')') {
                    return Err("missing `)`".into());
                }
                self.k += 1;
                Ok(v)
            }
            Some(b'\'') => {
                let rest = self.s.get(self.k + 1..).unwrap_or(&[]);
                let (c, n) = match rest {
                    [b'\\', e, b'\'', ..] => (
                        match e {
                            b'n' => b'\n',
                            b'r' => b'\r',
                            b't' => b'\t',
                            b'0' => 0,
                            other => *other,
                        },
                        4,
                    ),
                    [c, b'\'', ..] => (*c, 3),
                    _ => return Err("bad character constant".into()),
                };
                self.k += n;
                Ok(i64::from(c))
            }
            Some(b'$') => {
                self.k += 1;
                self.number(16)
            }
            Some(c) if c.is_ascii_digit() => {
                let rest = self.s.get(self.k..).unwrap_or(&[]);
                match rest {
                    [b'0', b'x' | b'X', ..] => {
                        self.k += 2;
                        self.number(16)
                    }
                    [b'0', b'b' | b'B', d, ..] if *d == b'0' || *d == b'1' => {
                        self.k += 2;
                        self.number(2)
                    }
                    _ => self.number(10),
                }
            }
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => {
                let start = self.k;
                while self
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
                {
                    self.k += 1;
                }
                let name = std::str::from_utf8(self.s.get(start..self.k).unwrap_or(&[]))
                    .unwrap_or("")
                    .to_owned();
                self.ws();
                if self.peek() == Some(b'(') {
                    self.k += 1;
                    let v = self.expr(0)?;
                    self.ws();
                    if self.peek() != Some(b')') {
                        return Err("missing `)`".into());
                    }
                    self.k += 1;
                    return match name.to_ascii_lowercase().as_str() {
                        "lo8" | "low" => Ok(v & 0xFF),
                        "hi8" | "high" => Ok((v >> 8) & 0xFF),
                        _ => Err(format!("unknown function `{name}`")),
                    };
                }
                self.a.symbol(&name, self.constant)
            }
            _ => Err(format!(
                "expected a value in `{}`",
                String::from_utf8_lossy(self.s)
            )),
        }
    }

    fn number(&mut self, radix: u32) -> R<i64> {
        let start = self.k;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric()) {
            self.k += 1;
        }
        let text = std::str::from_utf8(self.s.get(start..self.k).unwrap_or(&[])).unwrap_or("");
        i64::from_str_radix(text, radix).map_err(|_| format!("`{text}` is not a number"))
    }
}
