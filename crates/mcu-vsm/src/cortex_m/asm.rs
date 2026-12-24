//! An assembler and disassembler for the Cortex-M3, written for
//! CircuitCraft from the public ARMv7-M Architecture Reference Manual.
//!
//! Syntax: ARM's unified assembly language with the directives of the GNU
//! assembler, the form most STM32 material uses.
//! * One instruction per line (or several, separated by `;`), `label:`
//!   before it; comments after `@` or `//`, and between `/*` and `*/`.
//!   Names are case-sensitive, mnemonics and registers are not.
//! * The assembler picks the 16-bit form of an instruction when there is
//!   one; `.w` and `.n` after the mnemonic ask for a form. Branches grow
//!   when their target is far. Conditional instructions need an `it` block.
//! * `ldr r0, =value` loads any constant or address: by a MOV when one can
//!   hold it, else from a literal pool, which goes to the next `.ltorg` or
//!   the end of the program.
//! * Numbers: `42`, `0x2A`, `0b101010`, `'A'`; operators `+ - * / % << >>
//!   & ^ | ~` and parentheses; `.` is the present address; `1:` is a local
//!   label, `1b` and `1f` the nearest one before and after;
//!   `#:lower16:name` and `#:upper16:name`.
//! * Directives: `.word`, `.hword`, `.byte`, `.ascii`, `.asciz`, `.space`,
//!   `.align n` and `.p2align n` (to 2^n bytes), `.balign`, `.org`, `.equ`,
//!   `.thumb_func`, `.type name, %function`, `.ltorg`, `.text`, `.bss`
//!   (variables: labels and `.space`, from the start of the SRAM); the ones
//!   that only inform a linker are accepted and ignored.
//! * The chip's register and bit names are built in.
//!
//! The program starts at the beginning of the flash, so it begins with its
//! vector table. An address in that table needs bit 0 set: `.thumb_func`
//! before a label makes its name carry the bit.

use super::instr::{
    self, AL, Addr, Barrier, CmpOp, Dp, Extend, Hint, Index, Instr, LR, LongOp, Op2, PC, SP, Shift,
    Size, UnOp, Width,
};
pub use crate::text::AsmError;
use crate::text::{self, R, Symbols, split_operands, unescape};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

/// Largest source accepted, in bytes.
pub const MAX_SOURCE: usize = 1 << 20;
/// Most errors reported at once.
const MAX_ERRORS: usize = 50;
/// Most rounds of placing the program before giving up.
const MAX_PASSES: usize = 40;

/// What the assembler has to know of a chip.
#[derive(Clone, Copy)]
pub struct Target {
    pub flash: u32,
    pub flash_bytes: usize,
    pub ram: u32,
    pub ram_bytes: usize,
    /// The chip's predefined names.
    pub symbol: fn(&str) -> Option<i64>,
}

/// A source line that produced bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub line: usize,
    pub address: u32,
    pub bytes: Vec<u8>,
}

/// An assembled program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// Flash bytes from its first address to the last one used; gaps are
    /// 0xFF.
    pub image: Vec<u8>,
    pub listing: Vec<Listing>,
    /// Labels with their addresses (without the Thumb bit).
    pub labels: BTreeMap<String, u32>,
}

#[derive(Debug, Clone)]
enum Kind<'a> {
    Label(&'a str),
    Local(u32),
    Set(&'a str, &'a str),
    Directive(&'a str, &'a str),
    Code(Mnemonic, Vec<&'a str>),
}

#[derive(Debug, Clone)]
struct Statement<'a> {
    line: usize,
    kind: Kind<'a>,
}

/// A mnemonic taken apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mnemonic {
    base: &'static str,
    s: bool,
    cond: Option<u8>,
    /// `.n` or `.w`.
    wide: Option<bool>,
    /// The then/else pattern of `it`, as (count, bits), first one lowest.
    it: (u8, u8),
}

/// Mnemonics without their suffixes, and whether they take an `s`.
const BASES: &[(&str, bool)] = &[
    ("adc", true),
    ("add", true),
    ("addw", false),
    ("adr", false),
    ("and", true),
    ("asr", true),
    ("b", false),
    ("bfc", false),
    ("bfi", false),
    ("bic", true),
    ("bkpt", false),
    ("bl", false),
    ("blx", false),
    ("bx", false),
    ("cbnz", false),
    ("cbz", false),
    ("clrex", false),
    ("clz", false),
    ("cmn", false),
    ("cmp", false),
    ("cpsid", false),
    ("cpsie", false),
    ("dbg", false),
    ("dmb", false),
    ("dsb", false),
    ("eor", true),
    ("isb", false),
    ("ldm", false),
    ("ldmdb", false),
    ("ldmea", false),
    ("ldmfd", false),
    ("ldmia", false),
    ("ldr", false),
    ("ldrb", false),
    ("ldrbt", false),
    ("ldrd", false),
    ("ldrex", false),
    ("ldrexb", false),
    ("ldrexh", false),
    ("ldrh", false),
    ("ldrht", false),
    ("ldrsb", false),
    ("ldrsbt", false),
    ("ldrsh", false),
    ("ldrsht", false),
    ("ldrt", false),
    ("lsl", true),
    ("lsr", true),
    ("mla", false),
    ("mls", false),
    ("mov", true),
    ("movt", false),
    ("movw", false),
    ("mrs", false),
    ("msr", false),
    ("mul", true),
    ("mvn", true),
    ("neg", true),
    ("nop", false),
    ("orn", true),
    ("orr", true),
    ("pld", false),
    ("pli", false),
    ("pop", false),
    ("push", false),
    ("rbit", false),
    ("rev", false),
    ("rev16", false),
    ("revsh", false),
    ("ror", true),
    ("rrx", true),
    ("rsb", true),
    ("sbc", true),
    ("sbfx", false),
    ("sdiv", false),
    ("sev", false),
    ("smlal", false),
    ("smull", false),
    ("ssat", false),
    ("stm", false),
    ("stmdb", false),
    ("stmea", false),
    ("stmfd", false),
    ("stmia", false),
    ("str", false),
    ("strb", false),
    ("strbt", false),
    ("strd", false),
    ("strex", false),
    ("strexb", false),
    ("strexh", false),
    ("strh", false),
    ("strht", false),
    ("strt", false),
    ("sub", true),
    ("subw", false),
    ("svc", false),
    ("sxtb", false),
    ("sxth", false),
    ("tbb", false),
    ("tbh", false),
    ("teq", false),
    ("tst", false),
    ("ubfx", false),
    ("udf", false),
    ("udiv", false),
    ("umlal", false),
    ("umull", false),
    ("usat", false),
    ("uxtb", false),
    ("uxth", false),
    ("wfe", false),
    ("wfi", false),
    ("yield", false),
    ("cpy", false),
];

fn base(name: &str) -> Option<(&'static str, bool)> {
    BASES.iter().find(|(n, _)| *n == name).copied()
}

/// Splits a mnemonic into its base, `s`, condition and width.
fn mnemonic(word: &str) -> Option<Mnemonic> {
    let lower = word.to_ascii_lowercase();
    let (name, wide) = if let Some(n) = lower.strip_suffix(".w") {
        (n, Some(true))
    } else if let Some(n) = lower.strip_suffix(".n") {
        (n, Some(false))
    } else {
        (lower.as_str(), None)
    };
    if let Some(pattern) = name.strip_prefix("it")
        && pattern.len() <= 3
        && pattern.bytes().all(|c| c == b't' || c == b'e')
    {
        let mut bits = 1;
        for (k, c) in pattern.bytes().enumerate() {
            bits |= u8::from(c == b't') << (k + 1);
        }
        return Some(Mnemonic {
            base: "it",
            s: false,
            cond: None,
            wide,
            it: (pattern.len() as u8 + 1, bits),
        });
    }
    let split = name.len().checked_sub(2).filter(|k| *k > 0);
    let with_cond = split.and_then(|k| {
        let c = instr::cond_by_name(name.get(k..)?)?;
        Some((name.get(..k)?, Some(c)))
    });
    for (stem, cond) in [Some((name, None)), with_cond].into_iter().flatten() {
        let found = base(stem).map(|(b, _)| (b, false)).or_else(|| {
            let (b, takes_s) = base(stem.strip_suffix('s')?)?;
            takes_s.then_some((b, true))
        });
        if let Some((base, s)) = found {
            return Some(Mnemonic {
                base,
                s,
                cond,
                wide,
                it: (0, 0),
            });
        }
    }
    None
}

/// A register by name.
fn register(name: &str) -> Option<u8> {
    let n = name.trim().to_ascii_lowercase();
    Some(match n.as_str() {
        "sp" => SP,
        "lr" => LR,
        "pc" => PC,
        "sb" => 9,
        "sl" => 10,
        "fp" => 11,
        "ip" => 12,
        _ => {
            let (kind, digits) = (n.get(..1)?, n.get(1..)?);
            if digits.starts_with('+') || (digits.len() > 1 && digits.starts_with('0')) {
                return None;
            }
            let k: u8 = digits.parse().ok()?;
            match kind {
                "r" if k < 16 => k,
                "a" if (1..=4).contains(&k) => k - 1,
                "v" if (1..=8).contains(&k) => k + 3,
                _ => return None,
            }
        }
    })
}

// --- reading the source --------------------------------------------------------

/// The source without block comments (their line breaks stay).
fn without_block_comments(source: &str) -> R<String> {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(i) = rest.find("/*") {
        out.push_str(rest.get(..i).unwrap_or(""));
        let inside = rest.get(i + 2..).unwrap_or("");
        let end = inside
            .find("*/")
            .ok_or_else(|| "a comment opened with /* is never closed".to_owned())?;
        out.push(' ');
        out.extend(
            inside
                .get(..end)
                .unwrap_or("")
                .chars()
                .filter(|c| *c == '\n'),
        );
        rest = inside.get(end + 2..).unwrap_or("");
    }
    out.push_str(rest);
    Ok(out)
}

/// Splits a line into its statements, without the comment.
fn statements(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut quote: Option<char> = None;
    let (mut prev, mut start) = (' ', 0);
    let mut end = line.len();
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) => {
                if c == q && prev != '\\' {
                    quote = None;
                }
                // A doubled backslash does not escape what follows.
                prev = if c == '\\' && prev == '\\' { ' ' } else { c };
                continue;
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                ';' => {
                    out.push(line.get(start..i).unwrap_or(""));
                    start = i + 1;
                }
                '@' => {
                    end = i;
                    break;
                }
                '/' if prev == '/' => {
                    end = i - 1;
                    break;
                }
                _ => {}
            },
        }
        prev = c;
    }
    out.push(line.get(start..end).unwrap_or(""));
    out
}

/// Names of the GNU assembler may contain dots and dollar signs.
fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$'))
}

struct Reader<'a> {
    out: Vec<Statement<'a>>,
    errors: Vec<AsmError>,
    seen: BTreeSet<&'a str>,
    symbol: fn(&str) -> Option<i64>,
}

impl<'a> Reader<'a> {
    fn push(&mut self, line: usize, kind: Kind<'a>) {
        self.out.push(Statement { line, kind });
    }

    fn statement(&mut self, text: &'a str, line: usize) -> R<()> {
        let mut text = text.trim();
        while let Some(i) = text.find(':') {
            let head = text.get(..i).unwrap_or("").trim_end();
            if let Ok(n) = head.parse::<u32>() {
                self.push(line, Kind::Local(n));
            } else if is_name(head) {
                if register(head).is_some() || (self.symbol)(head).is_some() {
                    return Err(format!("`{head}` is a register or built-in name"));
                }
                if !self.seen.insert(head) {
                    return Err(format!("label `{head}` is defined twice"));
                }
                self.push(line, Kind::Label(head));
            } else if head.contains(|c: char| c.is_whitespace() || c == '#' || c == '"') {
                // The colon belongs to an operand (`#:lower16:`, a string).
                break;
            } else {
                return Err(format!("`{head}` is not a valid label name"));
            }
            text = text.get(i + 1..).unwrap_or("").trim_start();
        }
        if text.is_empty() {
            return Ok(());
        }
        let cut = text.find(char::is_whitespace).unwrap_or(text.len());
        let word = text.get(..cut).unwrap_or("");
        let rest = text.get(cut..).unwrap_or("").trim();
        // `name = value`
        if let Some((name, value)) = text.split_once('=')
            && is_name(name.trim())
        {
            self.push(line, Kind::Set(name.trim(), value.trim()));
            return Ok(());
        }
        if let Some(d) = word.strip_prefix('.') {
            if matches!(d, "equ" | "set") {
                let (name, value) = rest
                    .split_once(',')
                    .ok_or_else(|| format!("expected `.{d} name, value`"))?;
                self.push(line, Kind::Set(name.trim(), value.trim()));
            } else {
                self.push(line, Kind::Directive(d, rest));
            }
            return Ok(());
        }
        let m = mnemonic(word).ok_or_else(|| {
            if word.starts_with('#') {
                "comments start with @ or //".to_owned()
            } else {
                format!("unknown instruction `{word}`")
            }
        })?;
        self.push(line, Kind::Code(m, split_operands(rest)));
        Ok(())
    }
}

// --- placing the program ---------------------------------------------------------

/// Assembles `source` for a chip, or lists every error found (up to 50).
pub fn assemble(source: &str, target: &Target) -> Result<Program, Vec<AsmError>> {
    let one = |message: String| Err(vec![AsmError { line: 0, message }]);
    if source.len() > MAX_SOURCE {
        return one(format!(
            "the source is larger than {} KiB",
            MAX_SOURCE / 1024
        ));
    }
    let source = match without_block_comments(source) {
        Ok(s) => s,
        Err(e) => return one(e),
    };
    let mut reader = Reader {
        out: Vec::new(),
        errors: Vec::new(),
        seen: BTreeSet::new(),
        symbol: target.symbol,
    };
    'lines: for (k, line) in source.lines().enumerate() {
        for (n, s) in statements(line).into_iter().enumerate() {
            if let Err(mut message) = reader.statement(s, k + 1) {
                if n > 0 {
                    message.push_str(" (`;` separates statements: comments start with @ or //)");
                }
                reader.errors.push(AsmError {
                    line: k + 1,
                    message,
                });
                if reader.errors.len() >= MAX_ERRORS {
                    break 'lines;
                }
            }
        }
    }
    if !reader.errors.is_empty() {
        return Err(reader.errors);
    }
    let statements = reader.out;
    let mut a = Assembler::new(target, statements.len());
    for s in &statements {
        // Marks count wherever they stand.
        if let Kind::Directive("type", rest) = s.kind
            && let Some((name, kind)) = rest.split_once(',')
            && kind.trim().trim_start_matches(['%', '@', '#']) == "function"
        {
            a.functions.insert(name.trim().to_owned());
        }
    }
    let mut settled = false;
    for _ in 0..MAX_PASSES {
        let before = a.next_round();
        a.pass(&statements, false);
        a.first = false;
        if a.places == before {
            settled = true;
            break;
        }
    }
    a.next_round();
    a.pass(&statements, true);
    if a.errors.is_empty() && !settled {
        return one("the addresses in this program do not settle".into());
    }
    if !a.errors.is_empty() {
        a.errors.sort_by_key(|e| e.line);
        a.errors.truncate(MAX_ERRORS);
        return Err(a.errors);
    }
    let mut image = vec![0xFF; a.top];
    for l in &a.listing {
        let off = (l.address - target.flash) as usize;
        if let Some(dst) = image.get_mut(off..off + l.bytes.len()) {
            dst.copy_from_slice(&l.bytes);
        }
    }
    a.listing.sort_by_key(|l| l.address);
    Ok(Program {
        image,
        listing: a.listing,
        labels: a.places.labels,
    })
}

/// Where everything is, as one round found it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Places {
    labels: BTreeMap<String, u32>,
    /// Local labels in the order of the source.
    locals: Vec<(u32, u32)>,
    /// Values, and whether they come from an address.
    equs: BTreeMap<String, (i64, bool)>,
    /// The literal pool entry of a statement.
    literals: BTreeMap<usize, u32>,
}

struct Literal {
    statement: usize,
    line: usize,
    value: u32,
}

struct Assembler<'t> {
    target: &'t Target,
    /// The round before, for references ahead.
    old: Places,
    places: Places,
    functions: BTreeSet<String>,
    /// No round has finished yet: unknown names are guessed.
    first: bool,
    emit: bool,
    /// Offsets in the flash and the SRAM, and which one is current.
    text: usize,
    bss: usize,
    in_bss: bool,
    top: usize,
    pool: Vec<Literal>,
    /// Statements that needed their 32-bit form in some round keep it.
    wide: Vec<bool>,
    /// The conditions left of an IT block.
    it: Vec<u8>,
    /// The present instruction stands in an IT block.
    inside: bool,
    listing: Vec<Listing>,
    errors: Vec<AsmError>,
    /// The next label is a function.
    mark: bool,
}

/// The names an operand may use, at one place.
struct Names<'a, 't> {
    a: &'a Assembler<'t>,
    /// Functions carry their Thumb bit.
    thumb: bool,
    /// An unknown name was guessed.
    guessed: Cell<bool>,
    /// An address was used.
    address: Cell<bool>,
}

impl Symbols for Names<'_, '_> {
    const DOT: bool = true;

    fn symbol(&self, name: &str) -> R<i64> {
        let a = self.a;
        if name == "." {
            self.address.set(true);
            return Ok(i64::from(a.here()));
        }
        if let Some(v) = a.places.equs.get(name).or_else(|| a.old.equs.get(name)) {
            if v.1 {
                self.address.set(true);
            }
            return Ok(v.0);
        }
        if let Some(v) = a.old.labels.get(name) {
            self.address.set(true);
            let bit = self.thumb && a.functions.contains(name);
            return Ok(i64::from(*v) | i64::from(bit));
        }
        if let Some(v) = (a.target.symbol)(name) {
            return Ok(v);
        }
        if a.first {
            self.guessed.set(true);
            self.address.set(true);
            return Ok(i64::from(a.here()));
        }
        Err(format!("unknown name `{name}`"))
    }

    fn local(&self, text: &[u8]) -> Option<(R<i64>, usize)> {
        let digits = text.iter().take_while(|c| c.is_ascii_digit()).count();
        let ahead = match text.get(digits)? {
            b'f' => true,
            b'b' => false,
            _ => return None,
        };
        if text
            .get(digits + 1)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        {
            return None;
        }
        let n: u32 = std::str::from_utf8(text.get(..digits)?)
            .ok()?
            .parse()
            .ok()?;
        self.address.set(true);
        let a = self.a;
        // This round has passed `done` local labels so far.
        let done = a.places.locals.len();
        let found = if ahead {
            a.old.locals.iter().skip(done).find(|l| l.0 == n)
        } else {
            a.places.locals.iter().rev().find(|l| l.0 == n)
        };
        let v = match found {
            Some(l) => Ok(i64::from(l.1)),
            None if a.first => {
                self.guessed.set(true);
                Ok(i64::from(a.here()))
            }
            None => Err(format!(
                "no local label `{n}:` {}",
                if ahead { "after this" } else { "before this" }
            )),
        };
        Some((v, digits + 1))
    }
}

/// An instruction ready to encode.
struct Built {
    instr: Instr,
    /// Written as `adds rdn, #imm`.
    two: bool,
}

impl From<Instr> for Built {
    fn from(instr: Instr) -> Self {
        Self { instr, two: false }
    }
}

impl<'t> Assembler<'t> {
    fn new(target: &'t Target, statements: usize) -> Self {
        Self {
            target,
            old: Places::default(),
            places: Places::default(),
            functions: BTreeSet::new(),
            first: true,
            emit: false,
            text: 0,
            bss: 0,
            in_bss: false,
            top: 0,
            pool: Vec::new(),
            wide: vec![false; statements],
            it: Vec::new(),
            inside: false,
            listing: Vec::new(),
            errors: Vec::new(),
            mark: false,
        }
    }

    /// Gets ready for another round; returns what the last one found.
    fn next_round(&mut self) -> Places {
        self.old = std::mem::take(&mut self.places);
        self.text = 0;
        self.bss = 0;
        self.in_bss = false;
        self.top = 0;
        self.pool.clear();
        self.it.clear();
        self.mark = false;
        self.old.clone()
    }

    /// The present address.
    fn here(&self) -> u32 {
        if self.in_bss {
            self.target.ram + self.bss as u32
        } else {
            self.target.flash + self.text as u32
        }
    }

    fn error(&mut self, line: usize, message: String) {
        if self.emit && self.errors.len() <= MAX_ERRORS {
            self.errors.push(AsmError { line, message });
        }
    }

    fn pass(&mut self, statements: &[Statement], emit: bool) {
        self.emit = emit;
        let mut last = 0;
        for (k, s) in statements.iter().enumerate() {
            last = s.line;
            if matches!(s.kind, Kind::Directive("end", _)) {
                break;
            }
            match self.statement(k, s) {
                Ok(()) => {}
                Err(e) => {
                    self.error(s.line, e);
                    if self.errors.len() > MAX_ERRORS {
                        return;
                    }
                }
            }
            if self.text > self.target.flash_bytes || self.bss > self.target.ram_bytes {
                let what = if self.bss > self.target.ram_bytes {
                    format!("the {} KiB SRAM", self.target.ram_bytes / 1024)
                } else {
                    format!("the {} KiB flash", self.target.flash_bytes / 1024)
                };
                self.error(s.line, format!("the program does not fit in {what}"));
                return;
            }
        }
        if !self.it.is_empty() {
            self.error(last, "the program ends inside an IT block".into());
        }
        self.in_bss = false;
        self.flush_pool();
        if self.text > self.target.flash_bytes {
            self.error(
                last,
                format!(
                    "the program does not fit in the {} KiB flash",
                    self.target.flash_bytes / 1024
                ),
            );
        }
    }

    /// Puts bytes at the present address.
    fn put(&mut self, line: usize, bytes: Vec<u8>) {
        let address = self.here();
        self.text += bytes.len();
        self.top = self.top.max(self.text);
        if self.emit && !bytes.is_empty() {
            self.listing.push(Listing {
                line,
                address,
                bytes,
            });
        }
    }

    fn statement(&mut self, k: usize, s: &Statement) -> R<()> {
        match &s.kind {
            Kind::Label(name) => {
                if std::mem::take(&mut self.mark) {
                    self.functions.insert((*name).to_owned());
                }
                let here = self.here();
                self.places.labels.insert((*name).to_owned(), here);
                Ok(())
            }
            Kind::Local(n) => {
                let here = self.here();
                self.places.locals.push((*n, here));
                Ok(())
            }
            Kind::Set(name, value) => {
                if !is_name(name) || register(name).is_some() {
                    return Err(format!("`{name}` is not a valid name"));
                }
                let (v, constant) = self.eval(value, true)?;
                self.places.equs.insert((*name).to_owned(), (v, !constant));
                Ok(())
            }
            Kind::Directive(d, rest) => {
                if !self.it.is_empty()
                    && !matches!(*d, "ltorg" | "pool")
                    && !LINKER_ONLY.contains(d)
                {
                    return Err("an IT block must be followed by its instructions".into());
                }
                self.directive(d, rest, s.line)
            }
            Kind::Code(m, ops) => self.code(k, s.line, m, ops),
        }
    }

    // --- instructions -------------------------------------------------------------

    fn code(&mut self, k: usize, line: usize, m: &Mnemonic, ops: &[&str]) -> R<()> {
        if self.in_bss {
            return Err("instructions go to .text, not .bss".into());
        }
        if !self.text.is_multiple_of(2) {
            return Err("an instruction at an odd address: put `.align 1` before it".into());
        }
        if m.base == "it" {
            return self.it_block(line, m, ops);
        }
        let in_it = !self.it.is_empty();
        let it = if in_it {
            let c = self.it.remove(0);
            let given = m.cond.unwrap_or(AL);
            if given != c {
                let want = if c == AL {
                    "no condition".into()
                } else {
                    format!("`{}`", instr::cond_name(c))
                };
                return Err(format!("the IT block asks for {want} on this instruction"));
            }
            Some(c)
        } else {
            None
        };
        if !in_it && m.cond.is_some_and(|c| c != AL) && m.base != "b" {
            let c = instr::cond_name(m.cond.unwrap_or(AL));
            return Err(format!(
                "a conditional instruction needs an IT block: put `it {c}` before it"
            ));
        }
        self.inside = in_it;
        let guessed = Cell::new(false);
        let built = self.instruction(k, line, m, ops, &guessed);
        let result = built.and_then(|b| {
            if in_it && !instr::allowed_in_it(&b.instr, self.it.is_empty()) {
                return Err(if instr::allowed_in_it(&b.instr, true) {
                    "a jump must be the last instruction of an IT block".into()
                } else {
                    format!("`{}` cannot stand in an IT block", m.base)
                });
            }
            self.encode(k, &b, m, it.is_some())
        });
        match result {
            Ok(w) => {
                if w.len() == 2
                    && !guessed.get()
                    && let Some(x) = self.wide.get_mut(k)
                {
                    *x = true;
                }
                self.put(line, w.iter().flat_map(|w| w.to_le_bytes()).collect());
                Ok(())
            }
            Err(e) => {
                // Later addresses stay about right: a round may fail here
                // only because the next ones have yet to settle.
                let short = m.wide == Some(false) || matches!(m.base, "cbz" | "cbnz");
                self.text += if short { 2 } else { 4 };
                Err(e)
            }
        }
    }

    /// Picks the form of an instruction.
    fn encode(&self, k: usize, b: &Built, m: &Mnemonic, in_it: bool) -> R<Vec<u16>> {
        let i = &b.instr;
        let short = || {
            let two = if b.two {
                instr::encode(i, Width::NarrowTwo, in_it)
            } else {
                None
            };
            two.or_else(|| instr::encode(i, Width::Narrow, in_it))
        };
        let long = || instr::encode(i, Width::Wide, in_it);
        let grown = self.wide.get(k).copied().unwrap_or(false);
        let w = match m.wide {
            Some(true) => long(),
            Some(false) => short(),
            None if grown => long().or_else(short),
            None => short().or_else(long),
        };
        w.ok_or_else(|| self.no_form(i, m, in_it))
    }

    /// Why an instruction has no encoding.
    fn no_form(&self, i: &Instr, m: &Mnemonic, in_it: bool) -> String {
        let other = match m.wide {
            Some(true) => instr::encode(i, Width::Narrow, in_it).map(|_| "no 32-bit form"),
            Some(false) => instr::encode(i, Width::Wide, in_it).map(|_| "no 16-bit form"),
            None => None,
        };
        if let Some(o) = other {
            return format!("`{}` has {o} with these operands", m.base);
        }
        match *i {
            Instr::B { .. } | Instr::Bl { .. } => "the target is too far for this branch".into(),
            Instr::Cbz { .. } => {
                "CBZ and CBNZ only jump forwards, by 126 bytes at most; use CMP and a branch".into()
            }
            Instr::Mem { rn: PC, .. } | Instr::AddWide { rn: PC, .. } => {
                "the address is more than 4095 bytes away (a `.ltorg` nearer by brings literals \
                 closer)"
                    .into()
            }
            Instr::Mem {
                addr: Addr::Imm { offset, add, index },
                ..
            } if offset > 4095 || (offset > 255 && (!add || index != Index::Offset)) => {
                "the offset is out of range (-255..4095, and -255..255 with `!` or after the \
                 bracket)"
                    .into()
            }
            Instr::Dp {
                op2: Op2::Imm(v), ..
            }
            | Instr::Cmp {
                op2: Op2::Imm(v), ..
            }
            | Instr::Mov {
                op2: Op2::Imm(v), ..
            }
            | Instr::Mvn {
                op2: Op2::Imm(v), ..
            } if instr::thumb_imm(v).is_none() => format!(
                "the constant {v:#x} does not fit in this instruction: load it into a register \
                 with `ldr rX, ={v:#x}`"
            ),
            _ => format!("`{}` does not take these operands", m.base),
        }
    }

    fn it_block(&mut self, line: usize, m: &Mnemonic, ops: &[&str]) -> R<()> {
        if !self.it.is_empty() {
            return Err("an IT block inside an IT block".into());
        }
        let c = ops
            .first()
            .filter(|_| ops.len() == 1)
            .and_then(|o| instr::cond_by_name(&o.to_ascii_lowercase()))
            .ok_or("expected a condition such as `it eq`")?;
        let (n, pattern) = m.it;
        if c == AL && pattern.count_ones() != u32::from(n) {
            return Err("`it al` has no else".into());
        }
        let mut mask = 0u8;
        self.it.clear();
        for k in 0..n {
            let then = pattern >> k & 1 != 0;
            self.it.push(if then { c } else { c ^ 1 });
            if k > 0 {
                let bit = if then { c & 1 } else { !c & 1 };
                mask |= bit << (4 - k);
            }
        }
        mask |= 1 << (4 - n);
        let w = instr::encode(&Instr::It { cond: c, mask }, Width::Narrow, false)
            .ok_or("`it` does not take this condition")?;
        self.put(line, w.iter().flat_map(|w| w.to_le_bytes()).collect());
        Ok(())
    }

    // --- values ---------------------------------------------------------------------

    /// The value of an expression, and whether it is a plain constant.
    fn eval_with(&self, text: &str, thumb: bool, guessed: &Cell<bool>) -> R<(i64, bool)> {
        let text = text.trim();
        let (text, half) = if let Some(t) = text.strip_prefix(":lower16:") {
            (t, 1)
        } else if let Some(t) = text.strip_prefix(":upper16:") {
            (t, 2)
        } else {
            (text, 0)
        };
        let names = Names {
            a: self,
            thumb,
            guessed: Cell::new(false),
            address: Cell::new(false),
        };
        let v = text::eval(text, &names)?;
        if names.guessed.get() {
            guessed.set(true);
        }
        let v = match half {
            1 => v & 0xFFFF,
            2 => v >> 16 & 0xFFFF,
            _ => v,
        };
        Ok((v, !names.address.get()))
    }

    fn eval(&self, text: &str, thumb: bool) -> R<(i64, bool)> {
        self.eval_with(text, thumb, &Cell::new(false))
    }

    /// A value as 32 bits, signed or unsigned.
    fn word(v: i64) -> R<u32> {
        u32::try_from(v)
            .or_else(|_| i32::try_from(v).map(|v| v as u32))
            .map_err(|_| format!("{v} does not fit in 32 bits"))
    }

    // --- directives ------------------------------------------------------------------

    fn directive(&mut self, d: &str, rest: &str, line: usize) -> R<()> {
        if LINKER_ONLY.contains(&d) {
            return Ok(());
        }
        let width = match d {
            "word" | "long" | "int" | "4byte" => 4,
            "hword" | "short" | "2byte" | "half" => 2,
            "byte" => 1,
            _ => 0,
        };
        if width > 0 {
            self.only_text(d)?;
            let mut bytes = Vec::new();
            for item in split_operands(rest) {
                let v = self.eval(item, true)?.0;
                let hi = 1i64 << (8 * width);
                if !(-(hi / 2)..hi).contains(&v) {
                    return Err(format!("{v} does not fit in {width} bytes"));
                }
                bytes.extend(v.to_le_bytes().iter().take(width));
            }
            self.put(line, bytes);
            return Ok(());
        }
        match d {
            "ascii" | "asciz" | "string" => {
                self.only_text(d)?;
                let mut bytes = Vec::new();
                for item in split_operands(rest) {
                    let s = item
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .ok_or_else(|| format!(".{d} takes text in double quotes"))?;
                    bytes.extend(unescape(s)?.bytes());
                    if d != "ascii" {
                        bytes.push(0);
                    }
                }
                self.put(line, bytes);
            }
            "space" | "skip" | "zero" => {
                let ops = split_operands(rest);
                let n = ops
                    .first()
                    .ok_or_else(|| format!(".{d} takes a number of bytes"))?;
                let n = self.eval(n, false)?.0;
                let limit = self.target.flash_bytes.max(self.target.ram_bytes);
                let n = usize::try_from(n)
                    .ok()
                    .filter(|n| *n <= limit)
                    .ok_or_else(|| format!(".{d} {n} is out of range"))?;
                if self.in_bss {
                    self.bss += n;
                } else {
                    let fill = match ops.get(1) {
                        Some(f) => self.eval(f, false)?.0 as u8,
                        None => 0,
                    };
                    self.put(line, vec![fill; n]);
                }
            }
            "align" | "p2align" | "balign" => {
                let ops = split_operands(rest);
                let n = match ops.first() {
                    Some(n) => self.eval(n, false)?.0,
                    None => 2,
                };
                let to = if d == "balign" {
                    usize::try_from(n).ok().filter(|n| n.is_power_of_two())
                } else {
                    u32::try_from(n).ok().and_then(|n| 1usize.checked_shl(n))
                };
                let to = to
                    .filter(|t| *t <= 4096)
                    .ok_or_else(|| format!(".{d} {n} is out of range"))?;
                let fill = match ops.get(1).filter(|f| !f.is_empty()) {
                    Some(f) => Some(self.eval(f, false)?.0 as u8),
                    None => None,
                };
                self.align(to, fill, line);
            }
            "org" => {
                self.only_text(d)?;
                let v = self.eval(rest, false)?.0;
                let base = i64::from(self.target.flash);
                let off = if v >= base { v - base } else { v };
                let off = usize::try_from(off)
                    .ok()
                    .filter(|o| *o <= self.target.flash_bytes)
                    .ok_or_else(|| format!(".org {v:#x} is outside the flash"))?;
                if off < self.text {
                    return Err(format!(
                        ".org goes back: the program has already reached {:#x}",
                        self.text
                    ));
                }
                self.text = off;
            }
            "ltorg" | "pool" => {
                self.only_text(d)?;
                self.flush_pool();
            }
            "thumb_func" => self.mark = true,
            "text" => self.in_bss = false,
            "bss" => self.in_bss = true,
            "section" => {
                let name = rest.split(',').next().unwrap_or("").trim();
                let name = name.trim_matches('"');
                self.in_bss = name.starts_with(".bss");
                if name.starts_with(".data") {
                    return Err(NO_DATA.into());
                }
            }
            "data" => return Err(NO_DATA.into()),
            "arm" => return Err("the Cortex-M3 has no ARM state: only Thumb code".into()),
            "code" => {
                if rest.trim() != "16" {
                    return Err("the Cortex-M3 has no ARM state: only Thumb code".into());
                }
            }
            "macro" | "endm" | "rept" | "endr" | "irp" | "if" | "ifdef" | "ifndef" | "else"
            | "elseif" | "endif" | "include" | "incbin" | "float" | "single" | "double"
            | "quad" | "8byte" | "req" => {
                return Err(format!("not yet supported: `.{d}`"));
            }
            _ => return Err(format!("unknown directive `.{d}`")),
        }
        Ok(())
    }

    fn only_text(&self, d: &str) -> R<()> {
        if self.in_bss {
            return Err(format!(
                ".{d} cannot stand in .bss: the SRAM holds nothing at the start (use .space)"
            ));
        }
        Ok(())
    }

    /// Pads to a multiple of `to` bytes, with NOPs in the flash.
    fn align(&mut self, to: usize, fill: Option<u8>, line: usize) {
        if self.in_bss {
            self.bss = self.bss.next_multiple_of(to);
            return;
        }
        let n = self.text.next_multiple_of(to) - self.text;
        let odd = self.text % 2;
        let nop = [0x00, 0xBF];
        let bytes = (0..n)
            .map(|k| {
                fill.unwrap_or(if k < odd {
                    0
                } else {
                    nop.get((k - odd) % 2).copied().unwrap_or(0)
                })
            })
            .collect();
        self.put(line, bytes);
    }

    /// Writes the literals gathered since the last pool; equal ones share a
    /// word.
    fn flush_pool(&mut self) {
        let pool = std::mem::take(&mut self.pool);
        let Some(first) = pool.first() else {
            return;
        };
        self.align(4, None, first.line);
        let mut placed: BTreeMap<u32, u32> = BTreeMap::new();
        for l in &pool {
            let at = match placed.get(&l.value) {
                Some(at) => *at,
                None => {
                    let at = self.here();
                    self.put(l.line, l.value.to_le_bytes().to_vec());
                    placed.insert(l.value, at);
                    at
                }
            };
            self.places.literals.insert(l.statement, at);
        }
    }
}

/// Directives that only tell a linker or a debugger something.
const LINKER_ONLY: [&str; 21] = [
    "syntax",
    "thumb",
    "cpu",
    "arch",
    "fpu",
    "global",
    "globl",
    "extern",
    "weak",
    "type",
    "size",
    "file",
    "ident",
    "cfi_startproc",
    "cfi_endproc",
    "fnstart",
    "fnend",
    "cantunwind",
    "eabi_attribute",
    "loc",
    "end",
];

const NO_DATA: &str = "not yet supported: .data (variables with a start value). Keep constants in \
                       the flash with .word, and variables in .bss, set by the program";

mod operands;

// --- disassembler ----------------------------------------------------------------------

/// A line of a disassembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub address: u32,
    pub text: String,
}

/// Assembly text of a program that starts at `base`. Assembled again, the
/// lines give the same bytes. The words of the vector table, literals that
/// instructions load, and what is no instruction show as `.word` or
/// `.hword`.
pub fn disassemble(image: &[u8], base: u32) -> Vec<Line> {
    let half = |k: usize| {
        let b = image.get(2 * k..2 * k + 2)?;
        Some(b.iter().rev().fold(0u16, |v, b| v << 8 | u16::from(*b)))
    };
    let word = |k: usize| Some(u32::from(half(k)?) | u32::from(half(k + 1)?) << 16);
    let count = image.len() / 2;
    let table = vector_table(image, base);
    // Halfwords that instructions load as literals.
    let mut data = vec![false; count];
    let mut out = Vec::new();
    let mut k = 0;
    // Conditions left of an IT block.
    let mut it: Vec<u8> = Vec::new();
    while k < count {
        let address = base.wrapping_add(2 * k as u32);
        let mut push = |text: String| out.push(Line { address, text });
        let is_data = |k: usize| data.get(k).copied().unwrap_or(false);
        if (k < table || is_data(k) && is_data(k + 1))
            && k % 2 == 0
            && it.is_empty()
            && let Some(w) = word(k)
        {
            push(format!(".word {w:#010x}"));
            k += 2;
            continue;
        }
        let first = half(k).unwrap_or(0);
        let op = instr::decode(first, half(k + 1).unwrap_or(0))
            .filter(|op| op.len() == 2 || k + 1 < count)
            // An IT block was checked as a whole.
            .filter(|op| op.len() == 2 || !it.is_empty() || !is_data(k + 1));
        let Some(op) = op else {
            push(format!(".hword {first:#06x}"));
            k += 1;
            continue;
        };
        if let Instr::It { cond, mask } = op.instr {
            match it_block(cond, mask, &half, k + 1) {
                Some(conds) => {
                    push(instr::text(&op, address, None));
                    it = conds;
                }
                None => push(format!(".hword {first:#06x}")),
            }
            k += 1;
            continue;
        }
        let cond = if it.is_empty() {
            None
        } else {
            Some(it.remove(0))
        };
        if cond.is_none() && !reads_back(&op, false) {
            push(format!(".hword {first:#06x}"));
            k += 1;
            continue;
        }
        if let Instr::Mem {
            rn: PC,
            addr: Addr::Imm {
                offset, add: true, ..
            },
            size,
            ..
        } = op.instr
        {
            let at = (address.wrapping_add(4) & !3).wrapping_add(u32::from(offset));
            let k = (at.wrapping_sub(base) / 2) as usize;
            for x in data
                .iter_mut()
                .skip(k)
                .take(if size == Size::Word { 2 } else { 1 })
            {
                *x = true;
            }
        }
        push(instr::text(&op, address, cond));
        k += op.len() as usize / 2;
    }
    if image.len() % 2 == 1
        && let Some(b) = image.last()
    {
        out.push(Line {
            address: base.wrapping_add(image.len() as u32 - 1),
            text: format!(".byte {b:#04x}"),
        });
    }
    out
}

/// Halfwords of the vector table a program starts with, 0 when it does not
/// look like one.
fn vector_table(image: &[u8], base: u32) -> usize {
    let words = image
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| c.iter().rev().fold(0u32, |v, b| v << 8 | u32::from(*b)));
    let mut first_code = u32::MAX;
    let mut n = 0;
    for (k, w) in words.take(16 + 240).enumerate() {
        let here = 4 * k as u32;
        if here >= first_code {
            break;
        }
        let off = w.wrapping_sub(base);
        let handler = w & 1 != 0 && (off as usize) < image.len();
        let ok = match k {
            0 => w >> 28 == 2,
            1 => handler,
            _ => handler || w == 0 || w == 0xFFFF_FFFF,
        };
        if !ok {
            return if k < 2 { 0 } else { n };
        }
        if handler && k > 0 {
            first_code = first_code.min(off & !1);
        }
        n = 2 * (k + 1);
    }
    if n < 4 {
        return 0;
    }
    n.min(first_code as usize / 2)
}

/// Whether the text of an instruction assembles back to it.
fn reads_back(op: &instr::Op, in_it: bool) -> bool {
    if op.is_wide() {
        return !matches!(op.instr, Instr::Udf(_));
    }
    // Where two 16-bit forms do the same, the assembler has its own choice.
    let word = instr::encode(&op.instr, op.width, false);
    let short = |i: &Instr, in_it| {
        [Width::NarrowTwo, Width::Narrow]
            .into_iter()
            .any(|w| instr::encode(i, w, in_it) == word)
    };
    if in_it {
        short(&instr::quiet(&op.instr), true)
    } else {
        short(&op.instr, false)
    }
}

/// The conditions of an IT block whose instructions, from halfword `k` on,
/// can all be written as such.
fn it_block(
    cond: u8,
    mask: u8,
    half: &impl Fn(usize) -> Option<u16>,
    mut k: usize,
) -> Option<Vec<u8>> {
    let n = 4 - mask.trailing_zeros().min(3);
    let mut out = Vec::new();
    for j in 0..n {
        let c = if j == 0 {
            cond
        } else {
            cond & 14 | mask >> (4 - j) & 1
        };
        let op = instr::decode(half(k)?, half(k + 1).unwrap_or(0))?;
        if op.len() == 4 {
            half(k + 1)?;
        }
        if !instr::allowed_in_it(&op.instr, j + 1 == n) || !reads_back(&op, true) {
            return None;
        }
        k += op.len() as usize / 2;
        out.push(c);
    }
    Some(out)
}

#[cfg(test)]
mod tests;
