//! AVR instructions of the ATmega328P (the "AVRe+" core): decoding a
//! program word, encoding it back and writing it as assembly.
//!
//! Encodings, operand ranges and mnemonics come from the public "AVR
//! Instruction Set Manual" (Microchip document DS40002198). Instructions
//! the ATmega328P does not have (ELPM, EIJMP, EICALL, DES, XCH, LAS, LAC,
//! LAT, SPM Z+) decode to `None`, like every unused encoding.

use std::fmt;

/// Pointer register of a load or store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ptr {
    X,
    Y,
    Z,
}

impl Ptr {
    /// Number of the pointer's low register (r26, r28, r30).
    pub fn low_reg(self) -> u8 {
        match self {
            Ptr::X => 26,
            Ptr::Y => 28,
            Ptr::Z => 30,
        }
    }

    fn letter(self) -> char {
        match self {
            Ptr::X => 'X',
            Ptr::Y => 'Y',
            Ptr::Z => 'Z',
        }
    }
}

/// How a pointer changes around an access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Plain,
    PostInc,
    PreDec,
}

/// Two-register operations `op Rd, Rr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Op2 {
    Cpc,
    Sbc,
    Add,
    Cpse,
    Cp,
    Sub,
    Adc,
    And,
    Eor,
    Or,
    Mov,
    Mul,
}

/// Register-immediate operations `op Rd, K` (Rd in r16..r31).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpI {
    Cpi,
    Sbci,
    Subi,
    Ori,
    Andi,
    Ldi,
}

/// One-register operations `op Rd`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Op1 {
    Com,
    Neg,
    Swap,
    Inc,
    Asr,
    Lsr,
    Ror,
    Dec,
}

/// Multiplications on restricted registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpMul {
    Muls,
    Mulsu,
    Fmul,
    Fmuls,
    Fmulsu,
}

/// I/O bit operations `op A, b` (A in 0..31).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpBit {
    Cbi,
    Sbic,
    Sbi,
    Sbis,
}

/// Register bit operations `op Rd, b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpRegBit {
    Bld,
    Bst,
    Sbrc,
    Sbrs,
}

/// One decoded instruction. Register numbers are 0..=31, relative jumps
/// are in words from the next instruction, absolute ones are word
/// addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Instr {
    Nop,
    /// `movw Rd+1:Rd, Rr+1:Rr` (even registers).
    Movw {
        d: u8,
        r: u8,
    },
    Mul2 {
        op: OpMul,
        d: u8,
        r: u8,
    },
    Alu {
        op: Op2,
        d: u8,
        r: u8,
    },
    Imm {
        op: OpI,
        d: u8,
        k: u8,
    },
    Ld {
        d: u8,
        ptr: Ptr,
        mode: Mode,
    },
    /// `ldd Rd, Y+q` / `ldd Rd, Z+q` (q in 0..=63).
    Ldd {
        d: u8,
        ptr: Ptr,
        q: u8,
    },
    St {
        r: u8,
        ptr: Ptr,
        mode: Mode,
    },
    Std {
        r: u8,
        ptr: Ptr,
        q: u8,
    },
    Lds {
        d: u8,
        k: u16,
    },
    Sts {
        k: u16,
        r: u8,
    },
    /// `lpm Rd, Z` / `lpm Rd, Z+`.
    Lpm {
        d: u8,
        inc: bool,
    },
    /// `lpm` (into r0).
    LpmR0,
    Pop {
        d: u8,
    },
    Push {
        r: u8,
    },
    One {
        op: Op1,
        d: u8,
    },
    /// Absolute jump or call to a word address (22 bits).
    Jmp {
        k: u32,
    },
    Call {
        k: u32,
    },
    Rjmp {
        k: i16,
    },
    Rcall {
        k: i16,
    },
    Ijmp,
    Icall,
    Ret,
    Reti,
    /// Set / clear SREG bit `s`.
    Bset {
        s: u8,
    },
    Bclr {
        s: u8,
    },
    Sleep,
    Break,
    Wdr,
    Spm,
    /// `adiw` / `sbiw` on r24, r26, r28 or r30, K in 0..=63.
    Adiw {
        d: u8,
        k: u8,
    },
    Sbiw {
        d: u8,
        k: u8,
    },
    Bit {
        op: OpBit,
        a: u8,
        b: u8,
    },
    In {
        d: u8,
        a: u8,
    },
    Out {
        a: u8,
        r: u8,
    },
    /// Branch if SREG bit `s` is set / clear; `k` in -64..=63 words.
    Brbs {
        s: u8,
        k: i8,
    },
    Brbc {
        s: u8,
        k: i8,
    },
    RegBit {
        op: OpRegBit,
        r: u8,
        b: u8,
    },
}

const OP2: [(u16, Op2); 11] = [
    (0x0400, Op2::Cpc),
    (0x0800, Op2::Sbc),
    (0x0C00, Op2::Add),
    (0x1000, Op2::Cpse),
    (0x1400, Op2::Cp),
    (0x1800, Op2::Sub),
    (0x1C00, Op2::Adc),
    (0x2000, Op2::And),
    (0x2400, Op2::Eor),
    (0x2800, Op2::Or),
    (0x2C00, Op2::Mov),
];

const OPI: [(u16, OpI); 6] = [
    (0x3000, OpI::Cpi),
    (0x4000, OpI::Sbci),
    (0x5000, OpI::Subi),
    (0x6000, OpI::Ori),
    (0x7000, OpI::Andi),
    (0xE000, OpI::Ldi),
];

const OP1: [(u16, Op1); 8] = [
    (0x0, Op1::Com),
    (0x1, Op1::Neg),
    (0x2, Op1::Swap),
    (0x3, Op1::Inc),
    (0x5, Op1::Asr),
    (0x6, Op1::Lsr),
    (0x7, Op1::Ror),
    (0xA, Op1::Dec),
];

/// Load/store low nibbles of `1001 00xd dddd nnnn`.
const LDST: [(u16, Ptr, Mode); 9] = [
    (0x1, Ptr::Z, Mode::PostInc),
    (0x2, Ptr::Z, Mode::PreDec),
    (0x9, Ptr::Y, Mode::PostInc),
    (0xA, Ptr::Y, Mode::PreDec),
    (0xC, Ptr::X, Mode::Plain),
    (0xD, Ptr::X, Mode::PostInc),
    (0xE, Ptr::X, Mode::PreDec),
    // LD/ST Y and Z without displacement are LDD/STD with q = 0.
    (0x8, Ptr::Y, Mode::Plain),
    (0x0, Ptr::Z, Mode::Plain),
];

fn d5(w: u16) -> u8 {
    ((w >> 4) & 0x1F) as u8
}

fn r5(w: u16) -> u8 {
    (((w >> 5) & 0x10) | (w & 0x0F)) as u8
}

fn k8(w: u16) -> u8 {
    (((w >> 4) & 0xF0) | (w & 0x0F)) as u8
}

fn sign_extend(v: u16, bits: u32) -> i16 {
    let shift = 16 - bits;
    ((v << shift) as i16) >> shift
}

impl Instr {
    /// Number of program words (1, or 2 for JMP, CALL, LDS and STS).
    pub fn words(&self) -> u16 {
        match self {
            Instr::Jmp { .. } | Instr::Call { .. } | Instr::Lds { .. } | Instr::Sts { .. } => 2,
            _ => 1,
        }
    }

    /// Whether `w` starts a two-word instruction (for skips).
    pub fn is_two_word(w: u16) -> bool {
        // JMP/CALL: 1001 010k kkkk 11xk; LDS/STS: 1001 00xd dddd 0000.
        w & 0xFE0C == 0x940C || w & 0xFC0F == 0x9000
    }

    /// Decodes the word `w`; `next` is the following word, used by
    /// two-word instructions. `None` for unused encodings.
    pub fn decode(w: u16, next: u16) -> Option<Instr> {
        let d = d5(w);
        let r = r5(w);
        match w >> 12 {
            0x0 => {
                if w == 0 {
                    return Some(Instr::Nop);
                }
                match w & 0xFF00 {
                    0x0100 => {
                        return Some(Instr::Movw {
                            d: (((w >> 4) & 0xF) * 2) as u8,
                            r: ((w & 0xF) * 2) as u8,
                        });
                    }
                    0x0200 => {
                        return Some(Instr::Mul2 {
                            op: OpMul::Muls,
                            d: 16 + ((w >> 4) & 0xF) as u8,
                            r: 16 + (w & 0xF) as u8,
                        });
                    }
                    0x0300 => {
                        let op = match w & 0x88 {
                            0x00 => OpMul::Mulsu,
                            0x08 => OpMul::Fmul,
                            0x80 => OpMul::Fmuls,
                            _ => OpMul::Fmulsu,
                        };
                        return Some(Instr::Mul2 {
                            op,
                            d: 16 + ((w >> 4) & 0x7) as u8,
                            r: 16 + (w & 0x7) as u8,
                        });
                    }
                    0x0000 => return None,
                    _ => {}
                }
                OP2.iter()
                    .find(|(c, _)| w & 0xFC00 == *c)
                    .map(|(_, op)| Instr::Alu { op: *op, d, r })
            }
            0x1 | 0x2 => OP2
                .iter()
                .find(|(c, _)| w & 0xFC00 == *c)
                .map(|(_, op)| Instr::Alu { op: *op, d, r }),
            0x3..=0x7 | 0xE => {
                OPI.iter()
                    .find(|(c, _)| w & 0xF000 == *c)
                    .map(|(_, op)| Instr::Imm {
                        op: *op,
                        d: 16 + ((w >> 4) & 0xF) as u8,
                        k: k8(w),
                    })
            }
            0x8 | 0xA => {
                let q = (((w >> 8) & 0x20) | ((w >> 7) & 0x18) | (w & 0x7)) as u8;
                let ptr = if w & 0x8 != 0 { Ptr::Y } else { Ptr::Z };
                Some(if w & 0x0200 != 0 {
                    Instr::Std { r: d, ptr, q }
                } else {
                    Instr::Ldd { d, ptr, q }
                })
            }
            0x9 => decode_9(w, next),
            0xB => {
                let a = (((w >> 5) & 0x30) | (w & 0xF)) as u8;
                Some(if w & 0x0800 != 0 {
                    Instr::Out { a, r: d }
                } else {
                    Instr::In { d, a }
                })
            }
            0xC => Some(Instr::Rjmp {
                k: sign_extend(w & 0x0FFF, 12),
            }),
            0xD => Some(Instr::Rcall {
                k: sign_extend(w & 0x0FFF, 12),
            }),
            0xF => {
                if w & 0x0800 == 0 {
                    let s = (w & 7) as u8;
                    let k = sign_extend((w >> 3) & 0x7F, 7) as i8;
                    Some(if w & 0x0400 == 0 {
                        Instr::Brbs { s, k }
                    } else {
                        Instr::Brbc { s, k }
                    })
                } else if w & 0x8 != 0 {
                    None
                } else {
                    let op = match (w >> 9) & 3 {
                        0 => OpRegBit::Bld,
                        1 => OpRegBit::Bst,
                        2 => OpRegBit::Sbrc,
                        _ => OpRegBit::Sbrs,
                    };
                    Some(Instr::RegBit {
                        op,
                        r: d,
                        b: (w & 7) as u8,
                    })
                }
            }
            _ => None,
        }
    }

    /// The program words of this instruction (inverse of [`decode`]).
    /// Operands out of range are masked; the assembler checks ranges.
    ///
    /// [`decode`]: Instr::decode
    pub fn encode(&self) -> Vec<u16> {
        let dr = |base: u16, d: u8, r: u8| {
            let (d, r) = (u16::from(d & 31), u16::from(r & 31));
            base | ((r & 0x10) << 5) | (d << 4) | (r & 0xF)
        };
        let dk = |base: u16, d: u8, k: u8| {
            let (d, k) = (u16::from(d.wrapping_sub(16) & 0xF), u16::from(k));
            base | ((k & 0xF0) << 4) | (d << 4) | (k & 0xF)
        };
        let one = |base: u16, d: u8| base | (u16::from(d & 31) << 4);
        match *self {
            Instr::Nop => vec![0],
            Instr::Movw { d, r } => {
                vec![0x0100 | (u16::from((d / 2) & 0xF) << 4) | u16::from((r / 2) & 0xF)]
            }
            Instr::Mul2 { op, d, r } => {
                let (d4, r4) = (
                    u16::from(d.wrapping_sub(16) & 0xF),
                    u16::from(r.wrapping_sub(16) & 0xF),
                );
                let (d3, r3) = (d4 & 7, r4 & 7);
                vec![match op {
                    OpMul::Muls => 0x0200 | (d4 << 4) | r4,
                    OpMul::Mulsu => 0x0300 | (d3 << 4) | r3,
                    OpMul::Fmul => 0x0308 | (d3 << 4) | r3,
                    OpMul::Fmuls => 0x0380 | (d3 << 4) | r3,
                    OpMul::Fmulsu => 0x0388 | (d3 << 4) | r3,
                }]
            }
            Instr::Alu { op, d, r } => {
                let base = if op == Op2::Mul {
                    0x9C00
                } else {
                    OP2.iter().find(|(_, o)| *o == op).map_or(0, |(c, _)| *c)
                };
                vec![dr(base, d, r)]
            }
            Instr::Imm { op, d, k } => {
                let base = OPI.iter().find(|(_, o)| *o == op).map_or(0, |(c, _)| *c);
                vec![dk(base, d, k)]
            }
            Instr::Ld { d, ptr, mode } | Instr::St { r: d, ptr, mode } => {
                let store = matches!(self, Instr::St { .. });
                let base = if store { 0x9200 } else { 0x9000 };
                let low = LDST
                    .iter()
                    .find(|(_, p, m)| *p == ptr && *m == mode)
                    .map_or(0, |(n, _, _)| *n);
                let w = one(base, d) | low;
                // Plain Y and Z are the q = 0 forms of LDD/STD (0x8xxx).
                if mode == Mode::Plain && ptr != Ptr::X {
                    vec![w & !0x1000]
                } else {
                    vec![w]
                }
            }
            Instr::Ldd { d, ptr, q } | Instr::Std { r: d, ptr, q } => {
                let q = u16::from(q & 63);
                let mut w = 0x8000 | (u16::from(d & 31) << 4);
                w |= ((q & 0x20) << 8) | ((q & 0x18) << 7) | (q & 7);
                if ptr == Ptr::Y {
                    w |= 0x8;
                }
                if matches!(self, Instr::Std { .. }) {
                    w |= 0x0200;
                }
                vec![w]
            }
            Instr::Lds { d, k } => vec![one(0x9000, d), k],
            Instr::Sts { k, r } => vec![one(0x9200, r), k],
            Instr::Lpm { d, inc } => vec![one(0x9004, d) | u16::from(inc)],
            Instr::LpmR0 => vec![0x95C8],
            Instr::Pop { d } => vec![one(0x900F, d)],
            Instr::Push { r } => vec![one(0x920F, r)],
            Instr::One { op, d } => {
                let low = OP1.iter().find(|(_, o)| *o == op).map_or(0, |(n, _)| *n);
                vec![one(0x9400, d) | low]
            }
            Instr::Jmp { k } | Instr::Call { k } => {
                let call = matches!(self, Instr::Call { .. });
                let hi = ((k >> 16) & 0x3F) as u16;
                let w = 0x940C | ((hi & 0x3E) << 3) | (hi & 1) | if call { 0x2 } else { 0 };
                vec![w, (k & 0xFFFF) as u16]
            }
            Instr::Rjmp { k } => vec![0xC000 | (k as u16 & 0x0FFF)],
            Instr::Rcall { k } => vec![0xD000 | (k as u16 & 0x0FFF)],
            Instr::Ijmp => vec![0x9409],
            Instr::Icall => vec![0x9509],
            Instr::Ret => vec![0x9508],
            Instr::Reti => vec![0x9518],
            Instr::Bset { s } => vec![0x9408 | (u16::from(s & 7) << 4)],
            Instr::Bclr { s } => vec![0x9488 | (u16::from(s & 7) << 4)],
            Instr::Sleep => vec![0x9588],
            Instr::Break => vec![0x9598],
            Instr::Wdr => vec![0x95A8],
            Instr::Spm => vec![0x95E8],
            Instr::Adiw { d, k } | Instr::Sbiw { d, k } => {
                let base = if matches!(self, Instr::Adiw { .. }) {
                    0x9600
                } else {
                    0x9700
                };
                let (d, k) = (u16::from((d.wrapping_sub(24) / 2) & 3), u16::from(k & 63));
                vec![base | ((k & 0x30) << 2) | (d << 4) | (k & 0xF)]
            }
            Instr::Bit { op, a, b } => {
                let base = match op {
                    OpBit::Cbi => 0x9800,
                    OpBit::Sbic => 0x9900,
                    OpBit::Sbi => 0x9A00,
                    OpBit::Sbis => 0x9B00,
                };
                vec![base | (u16::from(a & 31) << 3) | u16::from(b & 7)]
            }
            Instr::In { d, a } | Instr::Out { a, r: d } => {
                let base = if matches!(self, Instr::Out { .. }) {
                    0xB800
                } else {
                    0xB000
                };
                let a = u16::from(a & 63);
                vec![one(base, d) | ((a & 0x30) << 5) | (a & 0xF)]
            }
            Instr::Brbs { s, k } | Instr::Brbc { s, k } => {
                let base = if matches!(self, Instr::Brbs { .. }) {
                    0xF000
                } else {
                    0xF400
                };
                vec![base | ((k as u16 & 0x7F) << 3) | u16::from(s & 7)]
            }
            Instr::RegBit { op, r, b } => {
                let base = match op {
                    OpRegBit::Bld => 0xF800,
                    OpRegBit::Bst => 0xFA00,
                    OpRegBit::Sbrc => 0xFC00,
                    OpRegBit::Sbrs => 0xFE00,
                };
                vec![one(base, r) | u16::from(b & 7)]
            }
        }
    }
}

fn decode_9(w: u16, next: u16) -> Option<Instr> {
    let d = d5(w);
    match (w >> 9) & 7 {
        // 1001 000d dddd nnnn: loads.
        0 | 1 => {
            let store = w & 0x0200 != 0;
            let low = w & 0xF;
            if low == 0 {
                return Some(if store {
                    Instr::Sts { k: next, r: d }
                } else {
                    Instr::Lds { d, k: next }
                });
            }
            if low == 0xF {
                return Some(if store {
                    Instr::Push { r: d }
                } else {
                    Instr::Pop { d }
                });
            }
            if !store && (low == 4 || low == 5) {
                return Some(Instr::Lpm { d, inc: low == 5 });
            }
            LDST.iter()
                .take(7)
                .find(|(n, _, _)| *n == low)
                .map(|(_, ptr, mode)| {
                    if store {
                        Instr::St {
                            r: d,
                            ptr: *ptr,
                            mode: *mode,
                        }
                    } else {
                        Instr::Ld {
                            d,
                            ptr: *ptr,
                            mode: *mode,
                        }
                    }
                })
        }
        // 1001 010x xxxx xxxx: one-operand and misc.
        2 => {
            let low = w & 0xF;
            if low & 0xC == 0xC {
                let k = (u32::from((w >> 3) & 0x3E) | u32::from(w & 1)) << 16 | u32::from(next);
                return Some(if low & 2 != 0 {
                    Instr::Call { k }
                } else {
                    Instr::Jmp { k }
                });
            }
            if let Some((_, op)) = OP1.iter().find(|(n, _)| *n == low) {
                return Some(Instr::One { op: *op, d });
            }
            match w {
                0x9409 => return Some(Instr::Ijmp),
                0x9509 => return Some(Instr::Icall),
                0x9508 => return Some(Instr::Ret),
                0x9518 => return Some(Instr::Reti),
                0x9588 => return Some(Instr::Sleep),
                0x9598 => return Some(Instr::Break),
                0x95A8 => return Some(Instr::Wdr),
                0x95C8 => return Some(Instr::LpmR0),
                0x95E8 => return Some(Instr::Spm),
                _ => {}
            }
            if w & 0xFF0F == 0x9408 {
                let s = ((w >> 4) & 0xF) as u8;
                return Some(if s & 8 == 0 {
                    Instr::Bset { s }
                } else {
                    Instr::Bclr { s: s & 7 }
                });
            }
            None
        }
        3 => {
            let d = 24 + (((w >> 4) & 3) * 2) as u8;
            let k = (((w >> 2) & 0x30) | (w & 0xF)) as u8;
            Some(if w & 0x0100 == 0 {
                Instr::Adiw { d, k }
            } else {
                Instr::Sbiw { d, k }
            })
        }
        4 | 5 => {
            let op = match (w >> 8) & 3 {
                0 => OpBit::Cbi,
                1 => OpBit::Sbic,
                2 => OpBit::Sbi,
                _ => OpBit::Sbis,
            };
            Some(Instr::Bit {
                op,
                a: ((w >> 3) & 0x1F) as u8,
                b: (w & 7) as u8,
            })
        }
        _ => Some(Instr::Alu {
            op: Op2::Mul,
            d,
            r: r5(w),
        }),
    }
}

/// Branch mnemonics by SREG bit: (set, clear).
const BRANCH: [(&str, &str); 8] = [
    ("brcs", "brcc"),
    ("breq", "brne"),
    ("brmi", "brpl"),
    ("brvs", "brvc"),
    ("brlt", "brge"),
    ("brhs", "brhc"),
    ("brts", "brtc"),
    ("brie", "brid"),
];

/// Flag mnemonics by SREG bit: (set, clear).
const FLAG: [(&str, &str); 8] = [
    ("sec", "clc"),
    ("sez", "clz"),
    ("sen", "cln"),
    ("sev", "clv"),
    ("ses", "cls"),
    ("seh", "clh"),
    ("set", "clt"),
    ("sei", "cli"),
];

pub(crate) fn branch_names() -> &'static [(&'static str, &'static str); 8] {
    &BRANCH
}

pub(crate) fn flag_names() -> &'static [(&'static str, &'static str); 8] {
    &FLAG
}

fn op2_name(op: Op2) -> &'static str {
    match op {
        Op2::Cpc => "cpc",
        Op2::Sbc => "sbc",
        Op2::Add => "add",
        Op2::Cpse => "cpse",
        Op2::Cp => "cp",
        Op2::Sub => "sub",
        Op2::Adc => "adc",
        Op2::And => "and",
        Op2::Eor => "eor",
        Op2::Or => "or",
        Op2::Mov => "mov",
        Op2::Mul => "mul",
    }
}

pub(crate) fn op2_by_name(name: &str) -> Option<Op2> {
    [
        Op2::Cpc,
        Op2::Sbc,
        Op2::Add,
        Op2::Cpse,
        Op2::Cp,
        Op2::Sub,
        Op2::Adc,
        Op2::And,
        Op2::Eor,
        Op2::Or,
        Op2::Mov,
        Op2::Mul,
    ]
    .into_iter()
    .find(|o| op2_name(*o) == name)
}

fn opi_name(op: OpI) -> &'static str {
    match op {
        OpI::Cpi => "cpi",
        OpI::Sbci => "sbci",
        OpI::Subi => "subi",
        OpI::Ori => "ori",
        OpI::Andi => "andi",
        OpI::Ldi => "ldi",
    }
}

pub(crate) fn opi_by_name(name: &str) -> Option<OpI> {
    OPI.iter().map(|(_, o)| *o).find(|o| opi_name(*o) == name)
}

fn op1_name(op: Op1) -> &'static str {
    match op {
        Op1::Com => "com",
        Op1::Neg => "neg",
        Op1::Swap => "swap",
        Op1::Inc => "inc",
        Op1::Asr => "asr",
        Op1::Lsr => "lsr",
        Op1::Ror => "ror",
        Op1::Dec => "dec",
    }
}

pub(crate) fn op1_by_name(name: &str) -> Option<Op1> {
    OP1.iter().map(|(_, o)| *o).find(|o| op1_name(*o) == name)
}

fn mul_name(op: OpMul) -> &'static str {
    match op {
        OpMul::Muls => "muls",
        OpMul::Mulsu => "mulsu",
        OpMul::Fmul => "fmul",
        OpMul::Fmuls => "fmuls",
        OpMul::Fmulsu => "fmulsu",
    }
}

pub(crate) fn mul_by_name(name: &str) -> Option<OpMul> {
    [
        OpMul::Muls,
        OpMul::Mulsu,
        OpMul::Fmul,
        OpMul::Fmuls,
        OpMul::Fmulsu,
    ]
    .into_iter()
    .find(|o| mul_name(*o) == name)
}

fn bit_name(op: OpBit) -> &'static str {
    match op {
        OpBit::Cbi => "cbi",
        OpBit::Sbic => "sbic",
        OpBit::Sbi => "sbi",
        OpBit::Sbis => "sbis",
    }
}

pub(crate) fn bit_by_name(name: &str) -> Option<OpBit> {
    [OpBit::Cbi, OpBit::Sbic, OpBit::Sbi, OpBit::Sbis]
        .into_iter()
        .find(|o| bit_name(*o) == name)
}

fn regbit_name(op: OpRegBit) -> &'static str {
    match op {
        OpRegBit::Bld => "bld",
        OpRegBit::Bst => "bst",
        OpRegBit::Sbrc => "sbrc",
        OpRegBit::Sbrs => "sbrs",
    }
}

pub(crate) fn regbit_by_name(name: &str) -> Option<OpRegBit> {
    [OpRegBit::Bld, OpRegBit::Bst, OpRegBit::Sbrc, OpRegBit::Sbrs]
        .into_iter()
        .find(|o| regbit_name(*o) == name)
}

fn ptr_text(ptr: Ptr, mode: Mode) -> String {
    let c = ptr.letter();
    match mode {
        Mode::Plain => c.to_string(),
        Mode::PostInc => format!("{c}+"),
        Mode::PreDec => format!("-{c}"),
    }
}

/// A relative jump as `PC+n` / `PC-n`: n words from this instruction
/// (the target is `k + 1` words on).
fn rel(k: i32) -> String {
    let n = k + 1;
    match n {
        0 => "PC".to_owned(),
        n if n > 0 => format!("PC+{n}"),
        n => format!("PC{n}"),
    }
}

impl fmt::Display for Instr {
    /// Assembly text that the built-in assembler reads back to the same
    /// instruction.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let flag = |s: u8, set: bool| {
            FLAG.get(usize::from(s & 7))
                .map_or("?", |(a, b)| if set { a } else { b })
        };
        let branch = |s: u8, set: bool| {
            BRANCH
                .get(usize::from(s & 7))
                .map_or("?", |(a, b)| if set { a } else { b })
        };
        match *self {
            Instr::Nop => write!(f, "nop"),
            Instr::Movw { d, r } => write!(f, "movw r{d}, r{r}"),
            Instr::Mul2 { op, d, r } => write!(f, "{} r{d}, r{r}", mul_name(op)),
            Instr::Alu { op, d, r } => write!(f, "{} r{d}, r{r}", op2_name(op)),
            Instr::Imm { op, d, k } => write!(f, "{} r{d}, 0x{k:02x}", opi_name(op)),
            Instr::Ld { d, ptr, mode } => write!(f, "ld r{d}, {}", ptr_text(ptr, mode)),
            Instr::Ldd { d, ptr, q } => write!(f, "ldd r{d}, {}+{q}", ptr.letter()),
            Instr::St { r, ptr, mode } => write!(f, "st {}, r{r}", ptr_text(ptr, mode)),
            Instr::Std { r, ptr, q } => write!(f, "std {}+{q}, r{r}", ptr.letter()),
            Instr::Lds { d, k } => write!(f, "lds r{d}, 0x{k:04x}"),
            Instr::Sts { k, r } => write!(f, "sts 0x{k:04x}, r{r}"),
            Instr::Lpm { d, inc } => write!(f, "lpm r{d}, Z{}", if inc { "+" } else { "" }),
            Instr::LpmR0 => write!(f, "lpm"),
            Instr::Pop { d } => write!(f, "pop r{d}"),
            Instr::Push { r } => write!(f, "push r{r}"),
            Instr::One { op, d } => write!(f, "{} r{d}", op1_name(op)),
            Instr::Jmp { k } => write!(f, "jmp 0x{k:04x}"),
            Instr::Call { k } => write!(f, "call 0x{k:04x}"),
            Instr::Rjmp { k } => write!(f, "rjmp {}", rel(i32::from(k))),
            Instr::Rcall { k } => write!(f, "rcall {}", rel(i32::from(k))),
            Instr::Ijmp => write!(f, "ijmp"),
            Instr::Icall => write!(f, "icall"),
            Instr::Ret => write!(f, "ret"),
            Instr::Reti => write!(f, "reti"),
            Instr::Bset { s } => write!(f, "{}", flag(s, true)),
            Instr::Bclr { s } => write!(f, "{}", flag(s, false)),
            Instr::Sleep => write!(f, "sleep"),
            Instr::Break => write!(f, "break"),
            Instr::Wdr => write!(f, "wdr"),
            Instr::Spm => write!(f, "spm"),
            Instr::Adiw { d, k } => write!(f, "adiw r{d}, {k}"),
            Instr::Sbiw { d, k } => write!(f, "sbiw r{d}, {k}"),
            Instr::Bit { op, a, b } => write!(f, "{} 0x{a:02x}, {b}", bit_name(op)),
            Instr::In { d, a } => write!(f, "in r{d}, 0x{a:02x}"),
            Instr::Out { a, r } => write!(f, "out 0x{a:02x}, r{r}"),
            Instr::Brbs { s, k } => write!(f, "{} {}", branch(s, true), rel(i32::from(k))),
            Instr::Brbc { s, k } => write!(f, "{} {}", branch(s, false), rel(i32::from(k))),
            Instr::RegBit { op, r, b } => write!(f, "{} r{r}, {b}", regbit_name(op)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_used_encoding_round_trips() {
        let mut used = 0;
        for w in 0..=u16::MAX {
            let next = 0x1234;
            if let Some(i) = Instr::decode(w, next) {
                used += 1;
                let words = i.encode();
                assert_eq!(words.first().copied(), Some(w), "{w:#06x} {i}");
                assert_eq!(words.len(), usize::from(i.words()), "{i}");
                if i.words() == 2 {
                    assert_eq!(words.get(1).copied(), Some(next), "{i}");
                    assert!(Instr::is_two_word(w), "{i}");
                } else {
                    assert!(!Instr::is_two_word(w), "{w:#06x} {i}");
                }
            }
        }
        // The ATmega328P's instruction set leaves few encodings unused.
        assert!(used > 60_000, "{used}");
    }

    #[test]
    fn known_words_decode_as_the_manual_says() {
        let cases: [(u16, &str); 16] = [
            (0x0000, "nop"),
            (0xEF0F, "ldi r16, 0xff"),
            (0x9A25, "sbi 0x04, 5"),
            (0xCFFE, "rjmp PC-1"),
            (0x9508, "ret"),
            (0x9478, "sei"),
            (0x94F8, "cli"),
            (0xF7F1, "brne PC-1"),
            (0x0C00, "add r0, r0"),
            (0x9601, "adiw r24, 1"),
            (0x8180, "ldd r24, Z+0"),
            (0x8188, "ldd r24, Y+0"),
            (0x9020, "lds r2, 0x0100"),
            (0x2411, "eor r1, r1"),
            (0xB98A, "out 0x0a, r24"),
            (0x9F23, "mul r18, r19"),
        ];
        for (w, text) in cases {
            let i = Instr::decode(w, 0x0100).unwrap();
            assert_eq!(i.to_string(), text, "{w:#06x}");
        }
        assert_eq!(Instr::decode(0xFFFF, 0), None);
        assert_eq!(Instr::decode(0x9519, 0), None); // EICALL
        assert_eq!(Instr::decode(0x95D8, 0), None); // ELPM
    }
}
