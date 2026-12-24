//! The Cortex-M3 instruction set (Thumb and Thumb-2, ARMv7-M without the
//! DSP and floating-point extensions): decoding, encoding and printing, from
//! the public ARMv7-M Architecture Reference Manual (ARM DDI 0403).
//!
//! An instruction is one or two halfwords. [`decode`] accepts exactly the
//! encodings the manual defines: register combinations it calls
//! UNPREDICTABLE, and instructions the Cortex-M3 lacks, give `None`.
//! Most operations have a 16-bit and a 32-bit form; [`Width`] says which
//! one was found, and [`encode`] writes the form asked for.
//!
//! The 16-bit data-processing instructions set the flags outside an IT
//! block and leave them alone inside one. They decode with `s: true`; the
//! processor and [`text`] know whether they are in an IT block.

use std::fmt::Write as _;

pub const SP: u8 = 13;
pub const LR: u8 = 14;
pub const PC: u8 = 15;
/// The condition "always".
pub const AL: u8 = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    Lsl,
    Lsr,
    Asr,
    Ror,
}

/// The flexible second operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op2 {
    /// A constant (as a 32-bit instruction can hold it: see [`thumb_imm`]).
    Imm(u32),
    /// A register shifted by a constant. `Lsl` 0 is the plain register,
    /// `Lsr` and `Asr` take 1..=32, `Ror` 0 is RRX.
    Reg(u8, Shift, u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dp {
    And,
    Bic,
    Orr,
    Orn,
    Eor,
    Add,
    Adc,
    Sbc,
    Sub,
    Rsb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Tst,
    Teq,
    Cmp,
    Cmn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Clz,
    Rbit,
    Rev,
    Rev16,
    Revsh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extend {
    Sxtb,
    Sxth,
    Uxtb,
    Uxth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LongOp {
    Smull,
    Umull,
    Smlal,
    Umlal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Byte,
    Half,
    Word,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Index {
    /// `[rn, #x]`
    Offset,
    /// `[rn, #x]!`
    Pre,
    /// `[rn], #x`
    Post,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Addr {
    /// A constant offset, added or subtracted (`#-0` is its own encoding).
    Imm {
        offset: u16,
        add: bool,
        index: Index,
    },
    /// `[rn, rm, lsl #shift]`
    Reg { rm: u8, shift: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    Nop,
    Yield,
    Wfe,
    Wfi,
    Sev,
    Dbg(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Barrier {
    Dsb,
    Dmb,
    Isb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Instr {
    Dp {
        op: Dp,
        s: bool,
        rd: u8,
        rn: u8,
        op2: Op2,
    },
    /// MOV, and the shifts by a constant.
    Mov {
        s: bool,
        rd: u8,
        op2: Op2,
    },
    Mvn {
        s: bool,
        rd: u8,
        op2: Op2,
    },
    Cmp {
        op: CmpOp,
        rn: u8,
        op2: Op2,
    },
    /// A shift by a register.
    ShiftReg {
        op: Shift,
        s: bool,
        rd: u8,
        rn: u8,
        rm: u8,
    },
    /// ADDW and SUBW with a 12-bit constant; `rn` 15 is ADR.
    AddWide {
        sub: bool,
        rd: u8,
        rn: u8,
        imm: u16,
    },
    MovW {
        rd: u8,
        imm: u16,
    },
    MovT {
        rd: u8,
        imm: u16,
    },
    /// BFI, and BFC when `rn` is 15.
    Bfi {
        rd: u8,
        rn: u8,
        lsb: u8,
        width: u8,
    },
    Bfx {
        signed: bool,
        rd: u8,
        rn: u8,
        lsb: u8,
        width: u8,
    },
    /// SSAT (to 1..=32 bits) and USAT (to 0..=31 bits).
    Sat {
        signed: bool,
        rd: u8,
        bits: u8,
        rn: u8,
        asr: bool,
        amount: u8,
    },
    Un {
        op: UnOp,
        rd: u8,
        rm: u8,
    },
    /// Sign or zero extension after rotating right by `rot` (0, 8, 16, 24).
    Ext {
        op: Extend,
        rd: u8,
        rm: u8,
        rot: u8,
    },
    Mul {
        s: bool,
        rd: u8,
        rn: u8,
        rm: u8,
    },
    /// MLA, or MLS when `sub`.
    Mla {
        sub: bool,
        rd: u8,
        rn: u8,
        rm: u8,
        ra: u8,
    },
    Long {
        op: LongOp,
        lo: u8,
        hi: u8,
        rn: u8,
        rm: u8,
    },
    Div {
        signed: bool,
        rd: u8,
        rn: u8,
        rm: u8,
    },
    /// LDR/STR of a byte, halfword or word; `rn` 15 is PC-relative.
    Mem {
        load: bool,
        size: Size,
        signed: bool,
        /// LDRT and friends: access as unprivileged code.
        user: bool,
        rt: u8,
        rn: u8,
        addr: Addr,
    },
    Dual {
        load: bool,
        rt: u8,
        rt2: u8,
        rn: u8,
        offset: u16,
        add: bool,
        index: Index,
    },
    LoadEx {
        size: Size,
        rt: u8,
        rn: u8,
        offset: u16,
    },
    StoreEx {
        size: Size,
        rd: u8,
        rt: u8,
        rn: u8,
        offset: u16,
    },
    Clrex,
    /// PLD (`data`) and PLI: hints that do nothing on the Cortex-M3.
    Preload {
        data: bool,
        rn: u8,
        addr: Addr,
    },
    /// LDM/STM, PUSH and POP. `before`: decrement before (DB).
    Block {
        load: bool,
        before: bool,
        wback: bool,
        rn: u8,
        list: u16,
    },
    /// A branch; the offset counts from the instruction's address + 4.
    B {
        cond: u8,
        offset: i32,
    },
    Bl {
        offset: i32,
    },
    Bx {
        rm: u8,
    },
    Blx {
        rm: u8,
    },
    Cbz {
        nonzero: bool,
        rn: u8,
        offset: u8,
    },
    /// TBB and TBH.
    Table {
        half: bool,
        rn: u8,
        rm: u8,
    },
    It {
        cond: u8,
        mask: u8,
    },
    Hint(Hint),
    Cps {
        disable: bool,
        i: bool,
        f: bool,
    },
    Mrs {
        rd: u8,
        sysm: u8,
    },
    Msr {
        sysm: u8,
        rn: u8,
    },
    Barrier {
        op: Barrier,
        option: u8,
    },
    Svc(u8),
    Bkpt(u8),
    Udf(u16),
}

/// The form of an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    /// One halfword.
    Narrow,
    /// One halfword, `adds rdn, #imm8` where `adds rd, rn, #imm3` could
    /// say the same (both exist; the two-operand form is this one).
    NarrowTwo,
    /// Two halfwords.
    Wide,
}

/// A decoded instruction with its form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Op {
    pub instr: Instr,
    pub width: Width,
}

impl Op {
    /// Length in bytes.
    pub fn len(&self) -> u32 {
        if self.width == Width::Wide { 4 } else { 2 }
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn is_wide(&self) -> bool {
        self.width == Width::Wide
    }
}

/// Whether a first halfword starts a 32-bit instruction.
pub fn is_wide(first: u16) -> bool {
    first >> 11 >= 0b11101
}

/// The constant of a 12-bit modified immediate field, `None` for the
/// encodings the manual calls UNPREDICTABLE.
pub fn expand_imm(field: u16) -> Option<u32> {
    let low = u32::from(field & 0xFF);
    if field >> 10 & 3 != 0 {
        let rot = u32::from(field >> 7 & 0x1F);
        return Some((low & 0x7F | 0x80).rotate_right(rot));
    }
    let kind = field >> 8 & 3;
    if kind != 0 && low == 0 {
        return None;
    }
    Some(match kind {
        0 => low,
        1 => low * 0x0001_0001,
        2 => low * 0x0100_0100,
        _ => low * 0x0101_0101,
    })
}

/// The 12-bit field for a constant, when a 32-bit instruction can hold it:
/// 0..=255, a byte repeated as `00XY00XY`, `XY00XY00` or `XYXYXYXY`, or
/// eight bits anywhere in the word.
pub fn thumb_imm(v: u32) -> Option<u16> {
    let low = v & 0xFF;
    if v == low {
        return Some(v as u16);
    }
    if low != 0 && v == low * 0x0001_0001 {
        return Some(0x100 | low as u16);
    }
    let second = v >> 8 & 0xFF;
    if low == 0 && second != 0 && v == second * 0x0100_0100 {
        return Some(0x200 | second as u16);
    }
    if v == low * 0x0101_0101 {
        return Some(0x300 | low as u16);
    }
    // Eight bits with the top one set, rotated right by 8..=31.
    let rot = v.leading_zeros() + 8;
    let bits = v.rotate_left(rot);
    (rot < 32 && bits & !0xFF == 0).then_some((rot as u16) << 7 | (bits & 0x7F) as u16)
}

/// The carry out of a modified immediate: bit 31 when the constant is a
/// rotated one, `None` (carry unchanged) otherwise.
pub fn imm_carry(v: u32) -> Option<bool> {
    match thumb_imm(v) {
        Some(f) if f >> 10 != 0 => Some(v >> 31 != 0),
        _ => None,
    }
}

fn bad(r: u8) -> bool {
    r == SP || r == PC
}

fn bits(v: u16, at: u32, n: u32) -> u16 {
    v >> at & ((1 << n) - 1)
}

fn reg(v: u16, at: u32) -> u8 {
    bits(v, at, 4) as u8
}

fn low(v: u16, at: u32) -> u8 {
    bits(v, at, 3) as u8
}

fn plain(rm: u8) -> Op2 {
    Op2::Reg(rm, Shift::Lsl, 0)
}

fn sign_extend(v: u32, bits: u32) -> i32 {
    let k = 32 - bits;
    ((v << k) as i32) >> k
}

/// Decodes the instruction starting with `first`; `second` is the halfword
/// after it (ignored by the 16-bit instructions).
pub fn decode(first: u16, second: u16) -> Option<Op> {
    if is_wide(first) {
        decode_wide(first, second).map(|instr| Op {
            instr,
            width: Width::Wide,
        })
    } else {
        let instr = decode_narrow(first)?;
        let two = match instr {
            Instr::Dp {
                s: true,
                rd,
                rn,
                op2: Op2::Imm(v),
                ..
            } => first >> 13 == 1 && rd == rn && v < 8,
            _ => false,
        };
        Some(Op {
            instr,
            width: if two { Width::NarrowTwo } else { Width::Narrow },
        })
    }
}

fn decode_narrow(w: u16) -> Option<Instr> {
    let imm8 = w & 0xFF;
    let mem = |load, size, signed, rn, addr| Instr::Mem {
        load,
        size,
        signed,
        user: false,
        rt: 0,
        rn,
        addr,
    };
    let with_rt = |i: Instr, r: u8| match i {
        Instr::Mem {
            load,
            size,
            signed,
            user,
            rn,
            addr,
            ..
        } => Instr::Mem {
            load,
            size,
            signed,
            user,
            rt: r,
            rn,
            addr,
        },
        other => other,
    };
    let at = |offset: u16| Addr::Imm {
        offset,
        add: true,
        index: Index::Offset,
    };
    Some(match w >> 11 {
        k @ 0..=2 => {
            let n = bits(w, 6, 5) as u8;
            let (shift, n) = match k {
                0 => (Shift::Lsl, n),
                1 => (Shift::Lsr, if n == 0 { 32 } else { n }),
                _ => (Shift::Asr, if n == 0 { 32 } else { n }),
            };
            Instr::Mov {
                s: true,
                rd: low(w, 0),
                op2: Op2::Reg(low(w, 3), shift, n),
            }
        }
        3 => Instr::Dp {
            op: if bits(w, 9, 1) == 0 { Dp::Add } else { Dp::Sub },
            s: true,
            rd: low(w, 0),
            rn: low(w, 3),
            op2: if bits(w, 10, 1) == 0 {
                plain(low(w, 6))
            } else {
                Op2::Imm(u32::from(bits(w, 6, 3)))
            },
        },
        4 => Instr::Mov {
            s: true,
            rd: low(w, 8),
            op2: Op2::Imm(u32::from(imm8)),
        },
        5 => Instr::Cmp {
            op: CmpOp::Cmp,
            rn: low(w, 8),
            op2: Op2::Imm(u32::from(imm8)),
        },
        k @ (6 | 7) => Instr::Dp {
            op: if k == 6 { Dp::Add } else { Dp::Sub },
            s: true,
            rd: low(w, 8),
            rn: low(w, 8),
            op2: Op2::Imm(u32::from(imm8)),
        },
        8 if bits(w, 10, 1) == 0 => return Some(decode_alu(w)),
        8 => {
            let rm = reg(w, 3);
            let rdn = low(w, 0) | (bits(w, 7, 1) as u8) << 3;
            match bits(w, 8, 2) {
                0 if rdn == PC && rm == PC => return None,
                0 => Instr::Dp {
                    op: Dp::Add,
                    s: false,
                    rd: rdn,
                    rn: rdn,
                    op2: plain(rm),
                },
                1 if (rdn < 8 && rm < 8) || rdn == PC || rm == PC => return None,
                1 => Instr::Cmp {
                    op: CmpOp::Cmp,
                    rn: rdn,
                    op2: plain(rm),
                },
                2 => Instr::Mov {
                    s: false,
                    rd: rdn,
                    op2: plain(rm),
                },
                _ if w & 7 != 0 => return None,
                _ if bits(w, 7, 1) == 0 => Instr::Bx { rm },
                _ if rm == PC => return None,
                _ => Instr::Blx { rm },
            }
        }
        9 => with_rt(mem(true, Size::Word, false, PC, at(imm8 * 4)), low(w, 8)),
        10 | 11 => {
            let (load, size, signed) = match bits(w, 9, 3) {
                0 => (false, Size::Word, false),
                1 => (false, Size::Half, false),
                2 => (false, Size::Byte, false),
                3 => (true, Size::Byte, true),
                4 => (true, Size::Word, false),
                5 => (true, Size::Half, false),
                6 => (true, Size::Byte, false),
                _ => (true, Size::Half, true),
            };
            let addr = Addr::Reg {
                rm: low(w, 6),
                shift: 0,
            };
            with_rt(mem(load, size, signed, low(w, 3), addr), low(w, 0))
        }
        k @ 12..=17 => {
            let n = bits(w, 6, 5);
            let (size, n) = match k {
                12 | 13 => (Size::Word, n * 4),
                14 | 15 => (Size::Byte, n),
                _ => (Size::Half, n * 2),
            };
            with_rt(mem(k & 1 == 1, size, false, low(w, 3), at(n)), low(w, 0))
        }
        k @ (18 | 19) => with_rt(mem(k == 19, Size::Word, false, SP, at(imm8 * 4)), low(w, 8)),
        20 => Instr::AddWide {
            sub: false,
            rd: low(w, 8),
            rn: PC,
            imm: imm8 * 4,
        },
        21 => Instr::Dp {
            op: Dp::Add,
            s: false,
            rd: low(w, 8),
            rn: SP,
            op2: Op2::Imm(u32::from(imm8) * 4),
        },
        22 | 23 => return decode_misc(w),
        k @ (24 | 25) => {
            let rn = low(w, 8);
            if imm8 == 0 {
                return None;
            }
            let load = k == 25;
            let in_list = imm8 >> rn & 1 != 0;
            // A stored base must be the lowest register of the list.
            if !load && in_list && imm8.trailing_zeros() != u32::from(rn) {
                return None;
            }
            Instr::Block {
                load,
                before: false,
                wback: !(load && in_list),
                rn,
                list: imm8,
            }
        }
        26 | 27 => match bits(w, 8, 4) as u8 {
            14 => Instr::Udf(imm8),
            15 => Instr::Svc(imm8 as u8),
            cond => Instr::B {
                cond,
                offset: sign_extend(u32::from(imm8) << 1, 9),
            },
        },
        28 => Instr::B {
            cond: AL,
            offset: sign_extend(u32::from(w & 0x7FF) << 1, 12),
        },
        _ => return None,
    })
}

fn decode_alu(w: u16) -> Instr {
    let (rd, rm) = (low(w, 0), low(w, 3));
    let dp = |op| Instr::Dp {
        op,
        s: true,
        rd,
        rn: rd,
        op2: plain(rm),
    };
    let shift = |op| Instr::ShiftReg {
        op,
        s: true,
        rd,
        rn: rd,
        rm,
    };
    let cmp = |op| Instr::Cmp {
        op,
        rn: rd,
        op2: plain(rm),
    };
    match bits(w, 6, 4) {
        0 => dp(Dp::And),
        1 => dp(Dp::Eor),
        2 => shift(Shift::Lsl),
        3 => shift(Shift::Lsr),
        4 => shift(Shift::Asr),
        5 => dp(Dp::Adc),
        6 => dp(Dp::Sbc),
        7 => shift(Shift::Ror),
        8 => cmp(CmpOp::Tst),
        9 => Instr::Dp {
            op: Dp::Rsb,
            s: true,
            rd,
            rn: rm,
            op2: Op2::Imm(0),
        },
        10 => cmp(CmpOp::Cmp),
        11 => cmp(CmpOp::Cmn),
        12 => dp(Dp::Orr),
        13 => Instr::Mul {
            s: true,
            rd,
            rn: rm,
            rm: rd,
        },
        14 => dp(Dp::Bic),
        _ => Instr::Mvn {
            s: true,
            rd,
            op2: plain(rm),
        },
    }
}

fn decode_misc(w: u16) -> Option<Instr> {
    let list = w & 0xFF;
    Some(match bits(w, 8, 4) {
        0 => Instr::Dp {
            op: if bits(w, 7, 1) == 0 { Dp::Add } else { Dp::Sub },
            s: false,
            rd: SP,
            rn: SP,
            op2: Op2::Imm(u32::from(w & 0x7F) * 4),
        },
        1 | 3 | 9 | 11 => Instr::Cbz {
            nonzero: bits(w, 11, 1) != 0,
            rn: low(w, 0),
            offset: (bits(w, 9, 1) << 6 | bits(w, 3, 5) << 1) as u8,
        },
        2 => Instr::Ext {
            op: match bits(w, 6, 2) {
                0 => Extend::Sxth,
                1 => Extend::Sxtb,
                2 => Extend::Uxth,
                _ => Extend::Uxtb,
            },
            rd: low(w, 0),
            rm: low(w, 3),
            rot: 0,
        },
        k @ (4 | 5) => {
            let list = list | (k & 1) << 14;
            if list == 0 {
                return None;
            }
            Instr::Block {
                load: false,
                before: true,
                wback: true,
                rn: SP,
                list,
            }
        }
        k @ (12 | 13) => {
            let list = list | (k & 1) << 15;
            if list == 0 {
                return None;
            }
            Instr::Block {
                load: true,
                before: false,
                wback: true,
                rn: SP,
                list,
            }
        }
        6 if w & 0xEC == 0x60 && w & 3 != 0 => Instr::Cps {
            disable: bits(w, 4, 1) != 0,
            i: bits(w, 1, 1) != 0,
            f: bits(w, 0, 1) != 0,
        },
        10 => Instr::Un {
            op: match bits(w, 6, 2) {
                0 => UnOp::Rev,
                1 => UnOp::Rev16,
                3 => UnOp::Revsh,
                _ => return None,
            },
            rd: low(w, 0),
            rm: low(w, 3),
        },
        14 => Instr::Bkpt(list as u8),
        15 => {
            let (cond, mask) = (reg(w, 4), reg(w, 0));
            if mask == 0 {
                Instr::Hint(hint(u16::from(cond))?)
            } else if cond == 15 || (cond == AL && mask.count_ones() != 1) {
                return None;
            } else {
                Instr::It { cond, mask }
            }
        }
        _ => return None,
    })
}

fn hint(n: u16) -> Option<Hint> {
    Some(match n {
        0 => Hint::Nop,
        1 => Hint::Yield,
        2 => Hint::Wfe,
        3 => Hint::Wfi,
        4 => Hint::Sev,
        0xF0..=0xFF => Hint::Dbg((n & 15) as u8),
        _ => return None,
    })
}

fn decode_wide(a: u16, b: u16) -> Option<Instr> {
    match a >> 11 & 3 {
        1 if a >> 9 & 3 == 0 => {
            if a >> 6 & 1 == 0 {
                decode_block(a, b)
            } else {
                decode_dual(a, b)
            }
        }
        1 if a >> 9 & 3 == 1 => decode_dp_reg(a, b),
        2 if b >> 15 == 0 => {
            if a >> 9 & 1 == 0 {
                decode_dp_imm(a, b)
            } else {
                decode_plain_imm(a, b)
            }
        }
        2 => decode_branch(a, b),
        3 if a >> 9 & 3 == 0 => decode_mem(a, b),
        3 if a >> 8 & 7 == 2 => decode_reg(a, b),
        3 if a >> 7 & 15 == 6 => decode_mul(a, b),
        3 if a >> 7 & 15 == 7 => decode_long(a, b),
        _ => None,
    }
}

fn decode_block(a: u16, b: u16) -> Option<Instr> {
    let before = match a >> 7 & 3 {
        1 => false,
        2 => true,
        _ => return None,
    };
    let (load, wback, rn) = (a >> 4 & 1 != 0, a >> 5 & 1 != 0, reg(a, 0));
    let has = |r: u8| b >> r & 1 != 0;
    if rn == PC || b.count_ones() < 2 || has(SP) || (wback && has(rn)) {
        return None;
    }
    if if load { has(PC) && has(LR) } else { has(PC) } {
        return None;
    }
    Some(Instr::Block {
        load,
        before,
        wback,
        rn,
        list: b,
    })
}

fn decode_dual(a: u16, b: u16) -> Option<Instr> {
    let (p, u, w, load) = (
        a >> 8 & 1 != 0,
        a >> 7 & 1 != 0,
        a >> 5 & 1 != 0,
        a >> 4 & 1 != 0,
    );
    let (rn, rt, rt2) = (reg(a, 0), reg(b, 12), reg(b, 8));
    let imm8 = b & 0xFF;
    if p || w {
        let index = match (p, w) {
            (true, false) => Index::Offset,
            (true, true) => Index::Pre,
            _ => Index::Post,
        };
        if bad(rt) || bad(rt2) || (load && rt == rt2) {
            return None;
        }
        if (w && (rn == rt || rn == rt2 || rn == PC)) || (!load && rn == PC) {
            return None;
        }
        return Some(Instr::Dual {
            load,
            rt,
            rt2,
            rn,
            offset: imm8 * 4,
            add: u,
            index,
        });
    }
    if !u {
        if bad(rt) || rn == PC {
            return None;
        }
        return if load {
            (rt2 == 15).then_some(Instr::LoadEx {
                size: Size::Word,
                rt,
                rn,
                offset: imm8 * 4,
            })
        } else {
            let rd = rt2;
            (!bad(rd) && rd != rn && rd != rt).then_some(Instr::StoreEx {
                size: Size::Word,
                rd,
                rt,
                rn,
                offset: imm8 * 4,
            })
        };
    }
    let size = match b >> 4 & 15 {
        k @ (0 | 1) if load => {
            let rm = reg(b, 0);
            return (b >> 8 == 0xF0 && rn != SP && !bad(rm)).then_some(Instr::Table {
                half: k == 1,
                rn,
                rm,
            });
        }
        4 => Size::Byte,
        5 => Size::Half,
        _ => return None,
    };
    if bad(rt) || rn == PC || rt2 != 15 {
        return None;
    }
    let rd = reg(b, 0);
    if load {
        (rd == 15).then_some(Instr::LoadEx {
            size,
            rt,
            rn,
            offset: 0,
        })
    } else {
        (!bad(rd) && rd != rn && rd != rt).then_some(Instr::StoreEx {
            size,
            rd,
            rt,
            rn,
            offset: 0,
        })
    }
}

fn dp_op(k: u16) -> Option<Dp> {
    Some(match k {
        0 => Dp::And,
        1 => Dp::Bic,
        2 => Dp::Orr,
        3 => Dp::Orn,
        4 => Dp::Eor,
        8 => Dp::Add,
        10 => Dp::Adc,
        11 => Dp::Sbc,
        13 => Dp::Sub,
        14 => Dp::Rsb,
        _ => return None,
    })
}

fn dp_code(op: Dp) -> u16 {
    match op {
        Dp::And => 0,
        Dp::Bic => 1,
        Dp::Orr => 2,
        Dp::Orn => 3,
        Dp::Eor => 4,
        Dp::Add => 8,
        Dp::Adc => 10,
        Dp::Sbc => 11,
        Dp::Sub => 13,
        Dp::Rsb => 14,
    }
}

/// The instruction of a 32-bit data-processing encoding, register or
/// constant second operand alike.
fn dp_instr(op: Dp, s: bool, rd: u8, rn: u8, op2: Op2) -> Option<Instr> {
    let shifted = match op2 {
        Op2::Imm(_) => false,
        Op2::Reg(rm, sh, n) => {
            let is_plain = sh == Shift::Lsl && n == 0;
            // MOV between registers may name SP, once, without flags.
            if op == Dp::Orr && rn == PC && is_plain && !s {
                if rd == PC || rm == PC || (rd == SP && rm == SP) {
                    return None;
                }
                return Some(Instr::Mov { s, rd, op2 });
            }
            if bad(rm) {
                return None;
            }
            !(sh == Shift::Lsl && n < 4)
        }
    };
    if rd == PC && s {
        let cmp = match op {
            Dp::And => Some(CmpOp::Tst),
            Dp::Eor => Some(CmpOp::Teq),
            Dp::Add => Some(CmpOp::Cmn),
            Dp::Sub => Some(CmpOp::Cmp),
            _ => None,
        };
        if let Some(op) = cmp {
            let sp_ok = matches!(op, CmpOp::Cmp | CmpOp::Cmn);
            if rn == PC || (rn == SP && !sp_ok) {
                return None;
            }
            return Some(Instr::Cmp { op, rn, op2 });
        }
    }
    if rn == PC && matches!(op, Dp::Orr | Dp::Orn) {
        if bad(rd) {
            return None;
        }
        return Some(if op == Dp::Orr {
            Instr::Mov { s, rd, op2 }
        } else {
            Instr::Mvn { s, rd, op2 }
        });
    }
    let sp_ok = matches!(op, Dp::Add | Dp::Sub) && rn == SP;
    if rd == PC || (rd == SP && !(sp_ok && !shifted)) || rn == PC || (rn == SP && !sp_ok) {
        return None;
    }
    Some(Instr::Dp { op, s, rd, rn, op2 })
}

fn decode_dp_reg(a: u16, b: u16) -> Option<Instr> {
    if b >> 15 != 0 {
        return None;
    }
    let n = (bits(b, 12, 3) << 2 | bits(b, 6, 2)) as u8;
    let (shift, n) = match (bits(b, 4, 2), n) {
        (0, n) => (Shift::Lsl, n),
        (1, 0) => (Shift::Lsr, 32),
        (1, n) => (Shift::Lsr, n),
        (2, 0) => (Shift::Asr, 32),
        (2, n) => (Shift::Asr, n),
        (_, n) => (Shift::Ror, n),
    };
    let op = dp_op(bits(a, 5, 4))?;
    dp_instr(
        op,
        a >> 4 & 1 != 0,
        reg(b, 8),
        reg(a, 0),
        Op2::Reg(reg(b, 0), shift, n),
    )
}

fn decode_dp_imm(a: u16, b: u16) -> Option<Instr> {
    let field = bits(a, 10, 1) << 11 | bits(b, 12, 3) << 8 | b & 0xFF;
    let op = dp_op(bits(a, 5, 4))?;
    dp_instr(
        op,
        a >> 4 & 1 != 0,
        reg(b, 8),
        reg(a, 0),
        Op2::Imm(expand_imm(field)?),
    )
}

fn decode_plain_imm(a: u16, b: u16) -> Option<Instr> {
    let (rn, rd) = (reg(a, 0), reg(b, 8));
    let imm12 = bits(a, 10, 1) << 11 | bits(b, 12, 3) << 8 | b & 0xFF;
    let imm16 = u16::from(rn) << 12 | imm12;
    let lsb = (bits(b, 12, 3) << 2 | bits(b, 6, 2)) as u8;
    let low5 = (b & 0x1F) as u8;
    let op = bits(a, 4, 5);
    // The bit fields leave bit 10 of the first and bit 5 of the second
    // halfword zero.
    let clean = a >> 10 & 1 == 0 && b >> 5 & 1 == 0;
    Some(match op {
        0 | 10 => {
            let sp_ok = rd == SP && rn == SP;
            if rd == PC || (rd == SP && !sp_ok) {
                return None;
            }
            Instr::AddWide {
                sub: op == 10,
                rd,
                rn,
                imm: imm12,
            }
        }
        4 if !bad(rd) => Instr::MovW { rd, imm: imm16 },
        12 if !bad(rd) => Instr::MovT { rd, imm: imm16 },
        16 | 18 | 24 | 26 if clean && !bad(rd) && !bad(rn) => {
            let asr = op & 2 != 0;
            if asr && lsb == 0 {
                return None;
            }
            let signed = op < 20;
            Instr::Sat {
                signed,
                rd,
                bits: if signed { low5 + 1 } else { low5 },
                rn,
                asr,
                amount: lsb,
            }
        }
        20 | 28 if clean && !bad(rd) && !bad(rn) && lsb + low5 < 32 => Instr::Bfx {
            signed: op == 20,
            rd,
            rn,
            lsb,
            width: low5 + 1,
        },
        22 if clean && !bad(rd) && rn != SP && low5 >= lsb => Instr::Bfi {
            rd,
            rn,
            lsb,
            width: low5 - lsb + 1,
        },
        _ => return None,
    })
}

/// Special registers MRS and MSR know.
const SYSM: [(&str, u8); 18] = [
    ("apsr", 0),
    ("iapsr", 1),
    ("eapsr", 2),
    ("xpsr", 3),
    ("ipsr", 5),
    ("epsr", 6),
    ("iepsr", 7),
    ("msp", 8),
    ("psp", 9),
    ("primask", 16),
    ("basepri", 17),
    ("basepri_max", 18),
    ("faultmask", 19),
    ("control", 20),
    // Other spellings the assembler takes.
    ("apsr_nzcvq", 0),
    ("iapsr_nzcvq", 1),
    ("eapsr_nzcvq", 2),
    ("xpsr_nzcvq", 3),
];

/// The number of a special register.
pub fn sysm_by_name(name: &str) -> Option<u8> {
    SYSM.iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, k)| *k)
}

fn sysm_name(k: u8) -> &'static str {
    SYSM.iter().find(|(_, n)| *n == k).map_or("?", |(n, _)| n)
}

fn known_sysm(k: u8) -> bool {
    SYSM.iter().any(|(_, n)| *n == k)
}

fn decode_branch(a: u16, b: u16) -> Option<Instr> {
    let s = u32::from(bits(a, 10, 1));
    let (j1, j2) = (u32::from(bits(b, 13, 1)), u32::from(bits(b, 11, 1)));
    let imm11 = u32::from(b & 0x7FF);
    if b >> 12 & 1 != 0 {
        let (i1, i2) = (1 ^ j1 ^ s, 1 ^ j2 ^ s);
        let v = s << 24 | i1 << 23 | i2 << 22 | u32::from(a & 0x3FF) << 12 | imm11 << 1;
        let offset = sign_extend(v, 25);
        return Some(if b >> 14 & 1 != 0 {
            Instr::Bl { offset }
        } else {
            Instr::B { cond: AL, offset }
        });
    }
    if b >> 14 & 1 != 0 {
        return None;
    }
    let cond = bits(a, 6, 4) as u8;
    if cond < 14 {
        let v = s << 20 | j2 << 19 | j1 << 18 | u32::from(a & 0x3F) << 12 | imm11 << 1;
        return Some(Instr::B {
            cond,
            offset: sign_extend(v, 21),
        });
    }
    let sysm = (b & 0xFF) as u8;
    Some(match a {
        0xF380..=0xF38F if b >> 8 == 0x88 && known_sysm(sysm) && !bad(reg(a, 0)) => Instr::Msr {
            sysm,
            rn: reg(a, 0),
        },
        0xF3EF if b >> 12 == 8 && known_sysm(sysm) && !bad(reg(b, 8)) => Instr::Mrs {
            rd: reg(b, 8),
            sysm,
        },
        0xF3AF if b >> 8 == 0x80 => Instr::Hint(hint(b & 0xFF)?),
        0xF3BF if b >> 8 == 0x8F => {
            let option = (b & 15) as u8;
            let op = match b >> 4 & 15 {
                2 if option == 15 => return Some(Instr::Clrex),
                4 => Barrier::Dsb,
                5 => Barrier::Dmb,
                6 => Barrier::Isb,
                _ => return None,
            };
            Instr::Barrier { op, option }
        }
        0xF7F0..=0xF7FF if b >> 12 == 10 => Instr::Udf((a & 15) << 12 | b & 0xFFF),
        _ => return None,
    })
}

fn decode_mem(a: u16, b: u16) -> Option<Instr> {
    let (rn, rt) = (reg(a, 0), reg(b, 12));
    let (load, signed, up) = (a >> 4 & 1 != 0, a >> 8 & 1 != 0, a >> 7 & 1 != 0);
    let size = match bits(a, 5, 2) {
        0 => Size::Byte,
        1 => Size::Half,
        2 => Size::Word,
        _ => return None,
    };
    if signed && (!load || size == Size::Word) {
        return None;
    }
    let imm12 = b & 0xFFF;
    let mut user = false;
    let addr = if rn == PC {
        if !load {
            return None;
        }
        Addr::Imm {
            offset: imm12,
            add: up,
            index: Index::Offset,
        }
    } else if up {
        Addr::Imm {
            offset: imm12,
            add: true,
            index: Index::Offset,
        }
    } else if b >> 11 & 1 != 0 {
        let (p, u, w) = (b >> 10 & 1 != 0, b >> 9 & 1 != 0, b >> 8 & 1 != 0);
        user = p && u && !w;
        Addr::Imm {
            offset: b & 0xFF,
            add: u,
            index: match (p, w) {
                (true, false) => Index::Offset,
                (true, true) => Index::Pre,
                (false, true) => Index::Post,
                (false, false) => return None,
            },
        }
    } else if b >> 6 & 0x1F == 0 {
        let rm = reg(b, 0);
        if bad(rm) {
            return None;
        }
        Addr::Reg {
            rm,
            shift: bits(b, 4, 2) as u8,
        }
    } else {
        return None;
    };
    let wback = matches!(
        addr,
        Addr::Imm {
            index: Index::Pre | Index::Post,
            ..
        }
    );
    if rt == PC && load && size == Size::Byte && !wback && !user {
        return Some(Instr::Preload {
            data: !signed,
            rn,
            addr,
        });
    }
    let rt_bad = match (load, size) {
        (true, Size::Word) => user && bad(rt),
        (false, Size::Word) => rt == PC || (user && bad(rt)),
        _ => bad(rt),
    };
    if rt_bad || (wback && rn == rt) {
        return None;
    }
    Some(Instr::Mem {
        load,
        size,
        signed,
        user,
        rt,
        rn,
        addr,
    })
}

fn decode_reg(a: u16, b: u16) -> Option<Instr> {
    if b >> 12 != 15 {
        return None;
    }
    let (rn, rd, rm) = (reg(a, 0), reg(b, 8), reg(b, 0));
    if bad(rd) || bad(rm) {
        return None;
    }
    if a >> 7 & 1 == 0 {
        if b >> 4 & 15 == 0 {
            return (!bad(rn)).then_some(Instr::ShiftReg {
                op: match bits(a, 5, 2) {
                    0 => Shift::Lsl,
                    1 => Shift::Lsr,
                    2 => Shift::Asr,
                    _ => Shift::Ror,
                },
                s: a >> 4 & 1 != 0,
                rd,
                rn,
                rm,
            });
        }
        if b >> 6 & 3 != 2 || rn != 15 {
            return None;
        }
        return Some(Instr::Ext {
            op: match bits(a, 4, 3) {
                0 => Extend::Sxth,
                1 => Extend::Uxth,
                4 => Extend::Sxtb,
                5 => Extend::Uxtb,
                _ => return None,
            },
            rd,
            rm,
            rot: bits(b, 4, 2) as u8 * 8,
        });
    }
    if rn != rm {
        return None;
    }
    let op = match (bits(a, 4, 3), b >> 4 & 15) {
        (1, 8) => UnOp::Rev,
        (1, 9) => UnOp::Rev16,
        (1, 10) => UnOp::Rbit,
        (1, 11) => UnOp::Revsh,
        (3, 8) => UnOp::Clz,
        _ => return None,
    };
    Some(Instr::Un { op, rd, rm })
}

fn decode_mul(a: u16, b: u16) -> Option<Instr> {
    let (rn, ra, rd, rm) = (reg(a, 0), reg(b, 12), reg(b, 8), reg(b, 0));
    if a >> 4 & 7 != 0 || bad(rn) || bad(rd) || bad(rm) || ra == SP {
        return None;
    }
    match b >> 4 & 15 {
        0 if ra == 15 => Some(Instr::Mul {
            s: false,
            rd,
            rn,
            rm,
        }),
        0 => Some(Instr::Mla {
            sub: false,
            rd,
            rn,
            rm,
            ra,
        }),
        1 if ra != 15 => Some(Instr::Mla {
            sub: true,
            rd,
            rn,
            rm,
            ra,
        }),
        _ => None,
    }
}

fn decode_long(a: u16, b: u16) -> Option<Instr> {
    let (rn, lo, hi, rm) = (reg(a, 0), reg(b, 12), reg(b, 8), reg(b, 0));
    if bad(rn) || bad(hi) || bad(rm) {
        return None;
    }
    let op2 = b >> 4 & 15;
    let op = match (a >> 4 & 7, op2) {
        (k @ (1 | 3), 15) if lo == 15 => {
            return Some(Instr::Div {
                signed: k == 1,
                rd: hi,
                rn,
                rm,
            });
        }
        (0, 0) => LongOp::Smull,
        (2, 0) => LongOp::Umull,
        (4, 0) => LongOp::Smlal,
        (6, 0) => LongOp::Umlal,
        _ => return None,
    };
    (!bad(lo) && lo != hi).then_some(Instr::Long { op, lo, hi, rn, rm })
}

// --- encoding ----------------------------------------------------------------

/// Encodes an instruction in the form asked for, `None` when that form does
/// not exist for it. Inside an IT block (`in_it`) the 16-bit
/// data-processing instructions stand for the ones that leave the flags
/// alone.
pub fn encode(i: &Instr, width: Width, in_it: bool) -> Option<Vec<u16>> {
    match width {
        Width::Narrow => narrow(i, in_it).map(|w| vec![w]),
        Width::NarrowTwo => narrow_two(i, in_it).map(|w| vec![w]),
        Width::Wide => wide(i).map(|(a, b)| vec![a, b]),
    }
}

fn lo(r: u8) -> Option<u16> {
    (r < 8).then_some(u16::from(r))
}

fn r16(r: u8) -> u16 {
    u16::from(r & 15)
}

/// A multiple of `step` up to `max`, divided by `step`.
fn scaled(v: u32, step: u32, max: u32) -> Option<u16> {
    (v <= max && v.is_multiple_of(step)).then_some((v / step) as u16)
}

/// `adds rdn, #imm8` / `subs rdn, #imm8`, and `add rdn, rm` inside an IT
/// block.
pub fn narrow_two(i: &Instr, in_it: bool) -> Option<u16> {
    match *i {
        Instr::Dp {
            op: op @ (Dp::Add | Dp::Sub),
            s,
            rd,
            rn,
            op2: Op2::Imm(v),
        } if s != in_it && rd == rn && v < 256 => {
            Some(if op == Dp::Add { 0x3000 } else { 0x3800 } | lo(rd)? << 8 | v as u16)
        }
        Instr::Dp {
            op: Dp::Add,
            s: false,
            rd,
            rn,
            op2: Op2::Reg(rm, Shift::Lsl, 0),
        } if in_it && rd == rn => Some(0x4400 | lo(rm)? << 3 | lo(rd)?),
        _ => None,
    }
}

/// The 16-bit encoding.
pub fn narrow(i: &Instr, in_it: bool) -> Option<u16> {
    // The flag-setting forms of data processing.
    let flags = !in_it;
    Some(match *i {
        Instr::Mov { s, rd, op2 } => match op2 {
            Op2::Imm(v) if s == flags && v < 256 => 0x2000 | lo(rd)? << 8 | v as u16,
            Op2::Reg(rm, Shift::Lsl, 0) if !s => {
                0x4600 | r16(rd >> 3) << 7 | r16(rm) << 3 | r16(rd & 7)
            }
            Op2::Reg(rm, sh, n) if s == flags => {
                let k = match sh {
                    Shift::Lsl => 0,
                    Shift::Lsr => 0x0800,
                    Shift::Asr => 0x1000,
                    Shift::Ror => return None,
                };
                k | u16::from(n & 31) << 6 | lo(rm)? << 3 | lo(rd)?
            }
            _ => return None,
        },
        Instr::Mvn {
            s,
            rd,
            op2: Op2::Reg(rm, Shift::Lsl, 0),
        } if s == flags => 0x43C0 | lo(rm)? << 3 | lo(rd)?,
        Instr::Dp { op, s, rd, rn, op2 } => return narrow_dp(op, s, rd, rn, op2, flags, in_it),
        Instr::ShiftReg { op, s, rd, rn, rm } if s == flags && rd == rn => {
            let k = match op {
                Shift::Lsl => 0x4080,
                Shift::Lsr => 0x40C0,
                Shift::Asr => 0x4100,
                Shift::Ror => 0x41C0,
            };
            k | lo(rm)? << 3 | lo(rd)?
        }
        Instr::Cmp { op, rn, op2 } => match (op, op2) {
            (CmpOp::Cmp, Op2::Imm(v)) if v < 256 => 0x2800 | lo(rn)? << 8 | v as u16,
            (_, Op2::Reg(rm, Shift::Lsl, 0)) => {
                let k = match op {
                    CmpOp::Tst => 0x4200,
                    CmpOp::Cmn => 0x42C0,
                    CmpOp::Cmp if rn < 8 && rm < 8 => 0x4280,
                    CmpOp::Cmp if rn != PC && rm != PC => {
                        return Some(0x4500 | r16(rn >> 3) << 7 | r16(rm) << 3 | r16(rn & 7));
                    }
                    _ => return None,
                };
                k | lo(rm)? << 3 | lo(rn)?
            }
            _ => return None,
        },
        Instr::AddWide {
            sub: false,
            rd,
            rn: PC,
            imm,
        } => 0xA000 | lo(rd)? << 8 | scaled(u32::from(imm), 4, 1020)?,
        Instr::Un { op, rd, rm } => {
            let k = match op {
                UnOp::Rev => 0xBA00,
                UnOp::Rev16 => 0xBA40,
                UnOp::Revsh => 0xBAC0,
                UnOp::Clz | UnOp::Rbit => return None,
            };
            k | lo(rm)? << 3 | lo(rd)?
        }
        Instr::Ext { op, rd, rm, rot: 0 } => {
            let k = match op {
                Extend::Sxth => 0xB200,
                Extend::Sxtb => 0xB240,
                Extend::Uxth => 0xB280,
                Extend::Uxtb => 0xB2C0,
            };
            k | lo(rm)? << 3 | lo(rd)?
        }
        Instr::Mul { s, rd, rn, rm } if s == flags && (rd == rm || rd == rn) => {
            let other = if rd == rm { rn } else { rm };
            0x4340 | lo(other)? << 3 | lo(rd)?
        }
        Instr::Mem {
            load,
            size,
            signed,
            user: false,
            rt,
            rn,
            addr,
        } => return narrow_mem(load, size, signed, rt, rn, addr),
        Instr::Block {
            load,
            before,
            wback,
            rn,
            list,
        } => return narrow_block(load, before, wback, rn, list),
        Instr::B { cond, offset } if offset & 1 == 0 => {
            if cond == AL {
                if !(-2048..=2046).contains(&offset) {
                    return None;
                }
                0xE000 | (offset >> 1) as u16 & 0x7FF
            } else {
                if !(-256..=254).contains(&offset) {
                    return None;
                }
                0xD000 | r16(cond) << 8 | (offset >> 1) as u16 & 0xFF
            }
        }
        Instr::Bx { rm } => 0x4700 | r16(rm) << 3,
        Instr::Blx { rm } => 0x4780 | r16(rm) << 3,
        Instr::Cbz {
            nonzero,
            rn,
            offset,
        } => {
            let n = scaled(u32::from(offset), 2, 126)?;
            0xB100 | u16::from(nonzero) << 11 | (n >> 5) << 9 | (n & 31) << 3 | lo(rn)?
        }
        Instr::It { cond, mask } => 0xBF00 | r16(cond) << 4 | r16(mask),
        Instr::Hint(h) => {
            let n = match h {
                Hint::Nop => 0,
                Hint::Yield => 1,
                Hint::Wfe => 2,
                Hint::Wfi => 3,
                Hint::Sev => 4,
                Hint::Dbg(_) => return None,
            };
            0xBF00 | n << 4
        }
        Instr::Cps { disable, i, f } => {
            0xB660 | u16::from(disable) << 4 | u16::from(i) << 1 | u16::from(f)
        }
        Instr::Svc(n) => 0xDF00 | u16::from(n),
        Instr::Bkpt(n) => 0xBE00 | u16::from(n),
        Instr::Udf(n) if n < 256 => 0xDE00 | n,
        _ => return None,
    })
}

fn narrow_dp(op: Dp, s: bool, rd: u8, rn: u8, op2: Op2, flags: bool, in_it: bool) -> Option<u16> {
    match op2 {
        Op2::Imm(v) => match op {
            Dp::Add | Dp::Sub if s == flags && rn != SP => {
                if v < 8 {
                    let k = if op == Dp::Add { 0x1C00 } else { 0x1E00 };
                    return Some(k | (v as u16) << 6 | lo(rn)? << 3 | lo(rd)?);
                }
                narrow_two(&Instr::Dp { op, s, rd, rn, op2 }, in_it)
            }
            Dp::Add | Dp::Sub if !s && rn == SP && rd == SP => {
                let k = if op == Dp::Add { 0xB000 } else { 0xB080 };
                Some(k | scaled(v, 4, 508)?)
            }
            Dp::Add if !s && rn == SP => Some(0xA800 | lo(rd)? << 8 | scaled(v, 4, 1020)?),
            Dp::Rsb if s == flags && v == 0 => Some(0x4240 | lo(rn)? << 3 | lo(rd)?),
            _ => None,
        },
        Op2::Reg(rm, Shift::Lsl, 0) => {
            // Inside an IT block three low registers have the form of ADDS.
            let three = in_it && rd < 8 && rn < 8 && rm < 8;
            if op == Dp::Add && !s && !three && (rd == rn || rd == rm) {
                // Any registers; ADD to PC branches.
                let other = if rd == rn { rm } else { rn };
                if rd == PC && other == PC {
                    return None;
                }
                return Some(0x4400 | r16(rd >> 3) << 7 | r16(other) << 3 | r16(rd & 7));
            }
            if s != flags {
                return None;
            }
            if matches!(op, Dp::Add | Dp::Sub) {
                let k = if op == Dp::Add { 0x1800 } else { 0x1A00 };
                return Some(k | lo(rm)? << 6 | lo(rn)? << 3 | lo(rd)?);
            }
            let k = match op {
                Dp::And => 0x4000,
                Dp::Eor => 0x4040,
                Dp::Adc => 0x4140,
                Dp::Sbc => 0x4180,
                Dp::Orr => 0x4300,
                Dp::Bic => 0x4380,
                _ => return None,
            };
            let commutes = !matches!(op, Dp::Sbc | Dp::Bic);
            let other = if rd == rn {
                rm
            } else if commutes && rd == rm {
                rn
            } else {
                return None;
            };
            Some(k | lo(other)? << 3 | lo(rd)?)
        }
        Op2::Reg(..) => None,
    }
}

fn narrow_mem(load: bool, size: Size, signed: bool, rt: u8, rn: u8, addr: Addr) -> Option<u16> {
    let l = u16::from(load) << 11;
    match addr {
        Addr::Imm {
            offset,
            add: true,
            index: Index::Offset,
        } if !signed => {
            let v = u32::from(offset);
            if size == Size::Word && rn == SP {
                return Some(0x9000 | l | lo(rt)? << 8 | scaled(v, 4, 1020)?);
            }
            if size == Size::Word && rn == PC && load {
                return Some(0x4800 | lo(rt)? << 8 | scaled(v, 4, 1020)?);
            }
            let (k, n) = match size {
                Size::Word => (0x6000, scaled(v, 4, 124)?),
                Size::Byte => (0x7000, scaled(v, 1, 31)?),
                Size::Half => (0x8000, scaled(v, 2, 62)?),
            };
            Some(k | l | n << 6 | lo(rn)? << 3 | lo(rt)?)
        }
        Addr::Reg { rm, shift: 0 } => {
            let k = match (load, size, signed) {
                (false, Size::Word, _) => 0,
                (false, Size::Half, _) => 1,
                (false, Size::Byte, _) => 2,
                (true, Size::Byte, true) => 3,
                (true, Size::Word, _) => 4,
                (true, Size::Half, false) => 5,
                (true, Size::Byte, false) => 6,
                (true, Size::Half, true) => 7,
            };
            Some(0x5000 | k << 9 | lo(rm)? << 6 | lo(rn)? << 3 | lo(rt)?)
        }
        _ => None,
    }
}

fn narrow_block(load: bool, before: bool, wback: bool, rn: u8, list: u16) -> Option<u16> {
    if rn == SP && wback && load != before && list != 0 {
        let extra = if load { 1 << PC } else { 1 << LR };
        if list & !(0xFF | extra) == 0 {
            let k = if load { 0xBC00 } else { 0xB400 };
            return Some(k | u16::from(list & extra != 0) << 8 | list & 0xFF);
        }
    }
    let r = lo(rn)?;
    let in_list = list >> rn & 1 != 0;
    if before || list == 0 || list > 0xFF {
        return None;
    }
    let ok = if load {
        wback != in_list
    } else {
        wback && (!in_list || list.trailing_zeros() == u32::from(rn))
    };
    ok.then_some(0xC000 | u16::from(load) << 11 | r << 8 | list)
}

/// The 32-bit encoding. What it returns decodes back to the instruction:
/// operand combinations the manual forbids give `None`.
pub fn wide(i: &Instr) -> Option<(u16, u16)> {
    let (a, b) = wide_raw(i)?;
    (is_wide(a) && decode_wide(a, b).as_ref() == Some(i)).then_some((a, b))
}

fn split12(field: u16) -> (u16, u16) {
    (
        (field >> 11 & 1) << 10,
        (field >> 8 & 7) << 12 | field & 0xFF,
    )
}

fn dp_wide(op: Dp, s: bool, rd: u8, rn: u8, op2: Op2) -> Option<(u16, u16)> {
    let k = dp_code(op) << 5 | u16::from(s) << 4 | r16(rn);
    let rd = r16(rd) << 8;
    Some(match op2 {
        Op2::Imm(v) => {
            let (i, rest) = split12(thumb_imm(v)?);
            (0xF000 | i | k, rest | rd)
        }
        Op2::Reg(rm, sh, n) => {
            let t = match sh {
                Shift::Lsl => 0,
                Shift::Lsr => 1,
                Shift::Asr => 2,
                Shift::Ror => 3,
            };
            let n = u16::from(n & 31);
            (
                0xEA00 | k,
                (n >> 2) << 12 | rd | (n & 3) << 6 | t << 4 | r16(rm),
            )
        }
    })
}

fn mem_wide(base: u16, rt: u8, rn: u8, addr: Addr, user: bool) -> Option<(u16, u16)> {
    let a = base | r16(rn);
    let t = r16(rt) << 12;
    Some(match addr {
        Addr::Reg { rm, shift } => (a, t | u16::from(shift & 3) << 4 | r16(rm)),
        Addr::Imm { offset, add, .. } if rn == PC => (
            a | u16::from(add) << 7,
            t | (offset <= 4095).then_some(offset)?,
        ),
        Addr::Imm {
            offset,
            add: true,
            index: Index::Offset,
        } if !user => (a | 0x80, t | (offset <= 4095).then_some(offset)?),
        Addr::Imm { offset, add, index } => {
            let puw = match index {
                Index::Offset if user => 0x600,
                Index::Offset => 0x400 | u16::from(add) << 9,
                Index::Pre => 0x500 | u16::from(add) << 9,
                Index::Post => 0x100 | u16::from(add) << 9,
            };
            (a, t | 0x800 | puw | (offset <= 255).then_some(offset)?)
        }
    })
}

fn wide_raw(i: &Instr) -> Option<(u16, u16)> {
    Some(match *i {
        Instr::Dp { op, s, rd, rn, op2 } => return dp_wide(op, s, rd, rn, op2),
        Instr::Mov { s, rd, op2 } => return dp_wide(Dp::Orr, s, rd, PC, op2),
        Instr::Mvn { s, rd, op2 } => return dp_wide(Dp::Orn, s, rd, PC, op2),
        Instr::Cmp { op, rn, op2 } => {
            let op = match op {
                CmpOp::Tst => Dp::And,
                CmpOp::Teq => Dp::Eor,
                CmpOp::Cmp => Dp::Sub,
                CmpOp::Cmn => Dp::Add,
            };
            return dp_wide(op, true, PC, rn, op2);
        }
        Instr::ShiftReg { op, s, rd, rn, rm } => {
            let t = match op {
                Shift::Lsl => 0,
                Shift::Lsr => 0x20,
                Shift::Asr => 0x40,
                Shift::Ror => 0x60,
            };
            (
                0xFA00 | t | u16::from(s) << 4 | r16(rn),
                0xF000 | r16(rd) << 8 | r16(rm),
            )
        }
        Instr::AddWide { sub, rd, rn, imm } => {
            let (i, rest) = split12((imm < 4096).then_some(imm)?);
            let k = if sub { 0xF2A0 } else { 0xF200 };
            (k | i | r16(rn), rest | r16(rd) << 8)
        }
        Instr::MovW { rd, imm } => movw(0xF240, rd, imm),
        Instr::MovT { rd, imm } => movw(0xF2C0, rd, imm),
        Instr::Bfi { rd, rn, lsb, width } => {
            bit_field(0xF360, rd, rn, lsb, (lsb + width).checked_sub(1)?)
        }
        Instr::Bfx {
            signed,
            rd,
            rn,
            lsb,
            width,
        } => bit_field(
            if signed { 0xF340 } else { 0xF3C0 },
            rd,
            rn,
            lsb,
            width.checked_sub(1)?,
        ),
        Instr::Sat {
            signed,
            rd,
            bits,
            rn,
            asr,
            amount,
        } => bit_field(
            if signed { 0xF300 } else { 0xF380 } | u16::from(asr) << 5,
            rd,
            rn,
            amount,
            if signed { bits.checked_sub(1)? } else { bits },
        ),
        Instr::Un { op, rd, rm } => {
            let (a, k) = match op {
                UnOp::Rev => (0xFA90, 0xF080),
                UnOp::Rev16 => (0xFA90, 0xF090),
                UnOp::Rbit => (0xFA90, 0xF0A0),
                UnOp::Revsh => (0xFA90, 0xF0B0),
                UnOp::Clz => (0xFAB0, 0xF080),
            };
            (a | r16(rm), k | r16(rd) << 8 | r16(rm))
        }
        Instr::Ext { op, rd, rm, rot } => {
            let a = match op {
                Extend::Sxth => 0xFA0F,
                Extend::Uxth => 0xFA1F,
                Extend::Sxtb => 0xFA4F,
                Extend::Uxtb => 0xFA5F,
            };
            (a, 0xF080 | r16(rd) << 8 | u16::from(rot / 8) << 4 | r16(rm))
        }
        Instr::Mul {
            s: false,
            rd,
            rn,
            rm,
        } => (0xFB00 | r16(rn), 0xF000 | r16(rd) << 8 | r16(rm)),
        Instr::Mla {
            sub,
            rd,
            rn,
            rm,
            ra,
        } => (
            0xFB00 | r16(rn),
            r16(ra) << 12 | r16(rd) << 8 | u16::from(sub) << 4 | r16(rm),
        ),
        Instr::Long { op, lo, hi, rn, rm } => {
            let a = match op {
                LongOp::Smull => 0xFB80,
                LongOp::Umull => 0xFBA0,
                LongOp::Smlal => 0xFBC0,
                LongOp::Umlal => 0xFBE0,
            };
            (a | r16(rn), r16(lo) << 12 | r16(hi) << 8 | r16(rm))
        }
        Instr::Div { signed, rd, rn, rm } => (
            if signed { 0xFB90 } else { 0xFBB0 } | r16(rn),
            0xF0F0 | r16(rd) << 8 | r16(rm),
        ),
        Instr::Mem {
            load,
            size,
            signed,
            user,
            rt,
            rn,
            addr,
        } => {
            let size = match size {
                Size::Byte => 0,
                Size::Half => 0x20,
                Size::Word => 0x40,
            };
            let base = 0xF800 | u16::from(signed) << 8 | size | u16::from(load) << 4;
            return mem_wide(base, rt, rn, addr, user);
        }
        Instr::Preload { data, rn, addr } => {
            let base = if data { 0xF810 } else { 0xF910 };
            return mem_wide(base, PC, rn, addr, false);
        }
        Instr::Dual {
            load,
            rt,
            rt2,
            rn,
            offset,
            add,
            index,
        } => {
            let pw = match index {
                Index::Offset => 0x100,
                Index::Pre => 0x120,
                Index::Post => 0x020,
            };
            (
                0xE840 | pw | u16::from(add) << 7 | u16::from(load) << 4 | r16(rn),
                r16(rt) << 12 | r16(rt2) << 8 | scaled(u32::from(offset), 4, 1020)?,
            )
        }
        Instr::LoadEx {
            size,
            rt,
            rn,
            offset,
        } => match size {
            Size::Word => (
                0xE850 | r16(rn),
                r16(rt) << 12 | 0xF00 | scaled(u32::from(offset), 4, 1020)?,
            ),
            _ if offset != 0 => return None,
            Size::Byte => (0xE8D0 | r16(rn), r16(rt) << 12 | 0xF4F),
            Size::Half => (0xE8D0 | r16(rn), r16(rt) << 12 | 0xF5F),
        },
        Instr::StoreEx {
            size,
            rd,
            rt,
            rn,
            offset,
        } => match size {
            Size::Word => (
                0xE840 | r16(rn),
                r16(rt) << 12 | r16(rd) << 8 | scaled(u32::from(offset), 4, 1020)?,
            ),
            _ if offset != 0 => return None,
            Size::Byte => (0xE8C0 | r16(rn), r16(rt) << 12 | 0xF40 | r16(rd)),
            Size::Half => (0xE8C0 | r16(rn), r16(rt) << 12 | 0xF50 | r16(rd)),
        },
        Instr::Clrex => (0xF3BF, 0x8F2F),
        Instr::Block {
            load,
            before,
            wback,
            rn,
            list,
        } => (
            0xE800
                | if before { 0x100 } else { 0x080 }
                | u16::from(wback) << 5
                | u16::from(load) << 4
                | r16(rn),
            list,
        ),
        Instr::B { cond, offset } if offset & 1 == 0 => {
            if cond == AL {
                return long_branch(offset, 0x9000);
            }
            if !(-(1 << 20)..1 << 20).contains(&offset) {
                return None;
            }
            let v = offset as u32;
            let (s, j2, j1) = (v >> 20 & 1, v >> 19 & 1, v >> 18 & 1);
            (
                0xF000 | (s << 10) as u16 | r16(cond) << 6 | (v >> 12 & 0x3F) as u16,
                0x8000 | (j1 << 13 | j2 << 11) as u16 | (v >> 1 & 0x7FF) as u16,
            )
        }
        Instr::Bl { offset } if offset & 1 == 0 => return long_branch(offset, 0xD000),
        Instr::Table { half, rn, rm } => {
            (0xE8D0 | r16(rn), 0xF000 | u16::from(half) << 4 | r16(rm))
        }
        Instr::Hint(h) => {
            let n = match h {
                Hint::Nop => 0,
                Hint::Yield => 1,
                Hint::Wfe => 2,
                Hint::Wfi => 3,
                Hint::Sev => 4,
                Hint::Dbg(n) => 0xF0 | r16(n),
            };
            (0xF3AF, 0x8000 | n)
        }
        Instr::Mrs { rd, sysm } => (0xF3EF, 0x8000 | r16(rd) << 8 | u16::from(sysm)),
        Instr::Msr { sysm, rn } => (0xF380 | r16(rn), 0x8800 | u16::from(sysm)),
        Instr::Barrier { op, option } => {
            let k = match op {
                Barrier::Dsb => 0x40,
                Barrier::Dmb => 0x50,
                Barrier::Isb => 0x60,
            };
            (0xF3BF, 0x8F00 | k | r16(option))
        }
        Instr::Udf(n) => (0xF7F0 | n >> 12, 0xA000 | n & 0xFFF),
        _ => return None,
    })
}

fn movw(k: u16, rd: u8, imm: u16) -> (u16, u16) {
    let (i, rest) = split12(imm & 0xFFF);
    (k | i | imm >> 12, rest | r16(rd) << 8)
}

fn bit_field(k: u16, rd: u8, rn: u8, n: u8, low5: u8) -> (u16, u16) {
    let n = u16::from(n & 31);
    (
        k | r16(rn),
        (n >> 2) << 12 | r16(rd) << 8 | (n & 3) << 6 | u16::from(low5 & 31),
    )
}

fn long_branch(offset: i32, k: u16) -> Option<(u16, u16)> {
    if !(-(1 << 24)..1 << 24).contains(&offset) {
        return None;
    }
    let v = offset as u32;
    let (s, i1, i2) = (v >> 24 & 1, v >> 23 & 1, v >> 22 & 1);
    let (j1, j2) = (1 ^ i1 ^ s, 1 ^ i2 ^ s);
    Some((
        0xF000 | (s << 10) as u16 | (v >> 12 & 0x3FF) as u16,
        k | (j1 << 13 | j2 << 11) as u16 | (v >> 1 & 0x7FF) as u16,
    ))
}

// --- text --------------------------------------------------------------------

const CONDS: [&str; 15] = [
    "eq", "ne", "cs", "cc", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le", "",
];

/// The suffix of a condition code (`eq`, `ne`…; empty for "always").
pub fn cond_name(cond: u8) -> &'static str {
    CONDS.get(usize::from(cond)).copied().unwrap_or("")
}

/// A condition by its suffix; `hs` and `lo` are `cs` and `cc`.
pub fn cond_by_name(name: &str) -> Option<u8> {
    match name {
        "hs" => Some(2),
        "lo" => Some(3),
        "al" => Some(AL),
        "" => None,
        _ => CONDS.iter().position(|c| *c == name).map(|k| k as u8),
    }
}

pub fn reg_name(r: u8) -> String {
    match r {
        SP => "sp".into(),
        LR => "lr".into(),
        PC => "pc".into(),
        _ => format!("r{r}"),
    }
}

fn shift_name(s: Shift) -> &'static str {
    match s {
        Shift::Lsl => "lsl",
        Shift::Lsr => "lsr",
        Shift::Asr => "asr",
        Shift::Ror => "ror",
    }
}

fn op2_text(o: Op2) -> String {
    match o {
        Op2::Imm(v) if v < 1024 => format!("#{v}"),
        Op2::Imm(v) => format!("#{v:#x}"),
        Op2::Reg(rm, Shift::Lsl, 0) => reg_name(rm),
        Op2::Reg(rm, Shift::Ror, 0) => format!("{}, rrx", reg_name(rm)),
        Op2::Reg(rm, sh, n) => format!("{}, {} #{n}", reg_name(rm), shift_name(sh)),
    }
}

fn addr_text(rn: u8, a: Addr, address: u32) -> String {
    if let (
        PC,
        Addr::Imm {
            offset,
            add,
            index: Index::Offset,
        },
    ) = (rn, a)
        && (add || offset > 0)
    {
        let base = address.wrapping_add(4) & !3;
        let offset = u32::from(offset);
        let to = if add {
            base.wrapping_add(offset)
        } else {
            base.wrapping_sub(offset)
        };
        return format!("{to:#010x}");
    }
    let rn = reg_name(rn);
    match a {
        Addr::Reg { rm, shift: 0 } => format!("[{rn}, {}]", reg_name(rm)),
        Addr::Reg { rm, shift } => format!("[{rn}, {}, lsl #{shift}]", reg_name(rm)),
        Addr::Imm { offset, add, index } => {
            let sign = if add { "" } else { "-" };
            match index {
                Index::Offset if offset == 0 && add => format!("[{rn}]"),
                Index::Offset => format!("[{rn}, #{sign}{offset}]"),
                Index::Pre => format!("[{rn}, #{sign}{offset}]!"),
                Index::Post => format!("[{rn}], #{sign}{offset}"),
            }
        }
    }
}

fn list_text(list: u16) -> String {
    let mut out = String::from("{");
    let mut r = 0u8;
    while r < 16 {
        if list >> r & 1 == 0 {
            r += 1;
            continue;
        }
        let mut end = r;
        while end < 12 && list >> (end + 1) & 1 != 0 {
            end += 1;
        }
        if out.len() > 1 {
            out.push_str(", ");
        }
        out.push_str(&reg_name(r));
        if end > r {
            let _ = write!(
                out,
                "{}{}",
                if end == r + 1 { ", " } else { "-" },
                reg_name(end)
            );
        }
        r = end + 1;
    }
    out.push('}');
    out
}

fn size_name(size: Size) -> &'static str {
    match size {
        Size::Byte => "b",
        Size::Half => "h",
        Size::Word => "",
    }
}

/// The instruction in assembly language, at `address` (branch targets are
/// absolute). `it` is the condition it runs under inside an IT block.
/// A 32-bit form that a 16-bit one could replace is marked `.w`, so the
/// text assembles back to the same halfwords.
pub fn text(op: &Op, address: u32, it: Option<u8>) -> String {
    let in_it = it.is_some();
    let r = reg_name;
    // `s` of a 16-bit data-processing instruction is off inside IT.
    let fl = |s: bool| {
        if s && (op.is_wide() || !in_it) {
            "s"
        } else {
            ""
        }
    };
    let target = |offset: i32| address.wrapping_add(4).wrapping_add(offset as u32);
    let two = op.width == Width::NarrowTwo
        || !op.is_wide()
            && matches!(op.instr, Instr::Dp { s: false, .. })
            && in_it
            && narrow_two(&op.instr, true).is_some();
    let (name, args): (String, String) = match op.instr {
        Instr::Dp {
            op: d,
            s,
            rd,
            rn,
            op2,
        } => {
            let name = match d {
                Dp::And => "and",
                Dp::Bic => "bic",
                Dp::Orr => "orr",
                Dp::Orn => "orn",
                Dp::Eor => "eor",
                Dp::Add => "add",
                Dp::Adc => "adc",
                Dp::Sbc => "sbc",
                Dp::Sub => "sub",
                Dp::Rsb => "rsb",
            };
            let args = if two {
                format!("{}, {}", r(rd), op2_text(op2))
            } else {
                format!("{}, {}, {}", r(rd), r(rn), op2_text(op2))
            };
            (format!("{name}{}", fl(s)), args)
        }
        Instr::Mov { s, rd, op2 } => match op2 {
            Op2::Reg(rm, Shift::Ror, 0) => {
                (format!("rrx{}", fl(s)), format!("{}, {}", r(rd), r(rm)))
            }
            Op2::Reg(rm, sh, n) if n != 0 => (
                format!("{}{}", shift_name(sh), fl(s)),
                format!("{}, {}, #{n}", r(rd), r(rm)),
            ),
            _ => (
                format!("mov{}", fl(s)),
                format!("{}, {}", r(rd), op2_text(op2)),
            ),
        },
        Instr::Mvn { s, rd, op2 } => (
            format!("mvn{}", fl(s)),
            format!("{}, {}", r(rd), op2_text(op2)),
        ),
        Instr::Cmp { op: c, rn, op2 } => {
            let name = match c {
                CmpOp::Tst => "tst",
                CmpOp::Teq => "teq",
                CmpOp::Cmp => "cmp",
                CmpOp::Cmn => "cmn",
            };
            (name.into(), format!("{}, {}", r(rn), op2_text(op2)))
        }
        Instr::ShiftReg {
            op: sh,
            s,
            rd,
            rn,
            rm,
        } => (
            format!("{}{}", shift_name(sh), fl(s)),
            format!("{}, {}, {}", r(rd), r(rn), r(rm)),
        ),
        Instr::AddWide {
            sub,
            rd,
            rn: PC,
            imm,
        } => {
            let base = address.wrapping_add(4) & !3;
            let to = if sub {
                base.wrapping_sub(u32::from(imm))
            } else {
                base.wrapping_add(u32::from(imm))
            };
            if sub && imm == 0 {
                // `adr` would pick the encoding that adds.
                ("subw".into(), format!("{}, pc, #0", r(rd)))
            } else {
                ("adr".into(), format!("{}, {to:#010x}", r(rd)))
            }
        }
        Instr::AddWide { sub, rd, rn, imm } => (
            if sub { "subw" } else { "addw" }.into(),
            format!("{}, {}, #{imm}", r(rd), r(rn)),
        ),
        Instr::MovW { rd, imm } => ("movw".into(), format!("{}, #{imm:#x}", r(rd))),
        Instr::MovT { rd, imm } => ("movt".into(), format!("{}, #{imm:#x}", r(rd))),
        Instr::Bfi {
            rd,
            rn: PC,
            lsb,
            width,
        } => ("bfc".into(), format!("{}, #{lsb}, #{width}", r(rd))),
        Instr::Bfi { rd, rn, lsb, width } => (
            "bfi".into(),
            format!("{}, {}, #{lsb}, #{width}", r(rd), r(rn)),
        ),
        Instr::Bfx {
            signed,
            rd,
            rn,
            lsb,
            width,
        } => (
            if signed { "sbfx" } else { "ubfx" }.into(),
            format!("{}, {}, #{lsb}, #{width}", r(rd), r(rn)),
        ),
        Instr::Sat {
            signed,
            rd,
            bits,
            rn,
            asr,
            amount,
        } => {
            let mut args = format!("{}, #{bits}, {}", r(rd), r(rn));
            if amount != 0 {
                let _ = write!(args, ", {} #{amount}", if asr { "asr" } else { "lsl" });
            }
            (if signed { "ssat" } else { "usat" }.into(), args)
        }
        Instr::Un { op: u, rd, rm } => {
            let name = match u {
                UnOp::Clz => "clz",
                UnOp::Rbit => "rbit",
                UnOp::Rev => "rev",
                UnOp::Rev16 => "rev16",
                UnOp::Revsh => "revsh",
            };
            (name.into(), format!("{}, {}", r(rd), r(rm)))
        }
        Instr::Ext { op: e, rd, rm, rot } => {
            let name = match e {
                Extend::Sxtb => "sxtb",
                Extend::Sxth => "sxth",
                Extend::Uxtb => "uxtb",
                Extend::Uxth => "uxth",
            };
            let mut args = format!("{}, {}", r(rd), r(rm));
            if rot != 0 {
                let _ = write!(args, ", ror #{rot}");
            }
            (name.into(), args)
        }
        Instr::Mul { s, rd, rn, rm } => (
            format!("mul{}", fl(s)),
            format!("{}, {}, {}", r(rd), r(rn), r(rm)),
        ),
        Instr::Mla {
            sub,
            rd,
            rn,
            rm,
            ra,
        } => (
            if sub { "mls" } else { "mla" }.into(),
            format!("{}, {}, {}, {}", r(rd), r(rn), r(rm), r(ra)),
        ),
        Instr::Long {
            op: l,
            lo,
            hi,
            rn,
            rm,
        } => {
            let name = match l {
                LongOp::Smull => "smull",
                LongOp::Umull => "umull",
                LongOp::Smlal => "smlal",
                LongOp::Umlal => "umlal",
            };
            (
                name.into(),
                format!("{}, {}, {}, {}", r(lo), r(hi), r(rn), r(rm)),
            )
        }
        Instr::Div { signed, rd, rn, rm } => (
            if signed { "sdiv" } else { "udiv" }.into(),
            format!("{}, {}, {}", r(rd), r(rn), r(rm)),
        ),
        Instr::Mem {
            load,
            size,
            signed,
            user,
            rt,
            rn,
            addr,
        } => (
            format!(
                "{}{}{}{}",
                if load { "ldr" } else { "str" },
                if signed { "s" } else { "" },
                size_name(size),
                if user { "t" } else { "" }
            ),
            format!("{}, {}", r(rt), addr_text(rn, addr, address)),
        ),
        Instr::Dual {
            load,
            rt,
            rt2,
            rn,
            offset,
            add,
            index,
        } => (
            if load { "ldrd" } else { "strd" }.into(),
            format!(
                "{}, {}, {}",
                r(rt),
                r(rt2),
                addr_text(rn, Addr::Imm { offset, add, index }, address)
            ),
        ),
        Instr::LoadEx {
            size,
            rt,
            rn,
            offset,
        } => (
            format!("ldrex{}", size_name(size)),
            format!("{}, {}", r(rt), ex_addr(rn, offset)),
        ),
        Instr::StoreEx {
            size,
            rd,
            rt,
            rn,
            offset,
        } => (
            format!("strex{}", size_name(size)),
            format!("{}, {}, {}", r(rd), r(rt), ex_addr(rn, offset)),
        ),
        Instr::Clrex => ("clrex".into(), String::new()),
        Instr::Preload { data, rn, addr } => (
            if data { "pld" } else { "pli" }.into(),
            addr_text(rn, addr, address),
        ),
        Instr::Block {
            load,
            before,
            wback,
            rn,
            list,
        } => {
            if rn == SP && wback && load != before {
                (if load { "pop" } else { "push" }.into(), list_text(list))
            } else {
                (
                    format!(
                        "{}{}",
                        if load { "ldm" } else { "stm" },
                        if before { "db" } else { "ia" }
                    ),
                    format!(
                        "{}{}, {}",
                        r(rn),
                        if wback { "!" } else { "" },
                        list_text(list)
                    ),
                )
            }
        }
        Instr::B { cond, offset } => (
            format!("b{}", if in_it { "" } else { cond_name(cond) }),
            format!("{:#010x}", target(offset)),
        ),
        Instr::Bl { offset } => ("bl".into(), format!("{:#010x}", target(offset))),
        Instr::Bx { rm } => ("bx".into(), r(rm)),
        Instr::Blx { rm } => ("blx".into(), r(rm)),
        Instr::Cbz {
            nonzero,
            rn,
            offset,
        } => (
            if nonzero { "cbnz" } else { "cbz" }.into(),
            format!("{}, {:#010x}", r(rn), target(i32::from(offset))),
        ),
        Instr::Table { half, rn, rm } => {
            if half {
                ("tbh".into(), format!("[{}, {}, lsl #1]", r(rn), r(rm)))
            } else {
                ("tbb".into(), format!("[{}, {}]", r(rn), r(rm)))
            }
        }
        Instr::It { cond, mask } => {
            let n = 3 - mask.trailing_zeros().min(3);
            let mut name = String::from("it");
            for k in 0..n {
                let same = mask >> (3 - k) & 1 == cond & 1;
                name.push(if same { 't' } else { 'e' });
            }
            let c = if cond == AL { "al" } else { cond_name(cond) };
            (name, c.into())
        }
        Instr::Hint(h) => match h {
            Hint::Nop => ("nop".into(), String::new()),
            Hint::Yield => ("yield".into(), String::new()),
            Hint::Wfe => ("wfe".into(), String::new()),
            Hint::Wfi => ("wfi".into(), String::new()),
            Hint::Sev => ("sev".into(), String::new()),
            Hint::Dbg(n) => ("dbg".into(), format!("#{n}")),
        },
        Instr::Cps { disable, i, f } => (
            if disable { "cpsid" } else { "cpsie" }.into(),
            format!("{}{}", if i { "i" } else { "" }, if f { "f" } else { "" }),
        ),
        Instr::Mrs { rd, sysm } => ("mrs".into(), format!("{}, {}", r(rd), sysm_name(sysm))),
        Instr::Msr { sysm, rn } => ("msr".into(), format!("{}, {}", sysm_name(sysm), r(rn))),
        Instr::Barrier { op: b, option } => (
            match b {
                Barrier::Dsb => "dsb",
                Barrier::Dmb => "dmb",
                Barrier::Isb => "isb",
            }
            .into(),
            if option == 15 {
                "sy".into()
            } else {
                format!("#{option}")
            },
        ),
        Instr::Svc(n) => ("svc".into(), format!("#{n}")),
        Instr::Bkpt(n) => ("bkpt".into(), format!("#{n}")),
        Instr::Udf(n) => ("udf".into(), format!("#{n}")),
    };
    let mut out = name;
    if let Some(c) = it {
        out.push_str(cond_name(c));
    }
    let short = narrow(&op.instr, in_it).is_some() || narrow_two(&op.instr, in_it).is_some();
    if op.is_wide() && short {
        out.push_str(".w");
    }
    if !args.is_empty() {
        out.push(' ');
        out.push_str(&args);
    }
    out
}

fn ex_addr(rn: u8, offset: u16) -> String {
    addr_text(
        rn,
        Addr::Imm {
            offset,
            add: true,
            index: Index::Offset,
        },
        0,
    )
}

/// Whether an instruction may stand inside an IT block. Instructions that
/// change the program counter may only be the last one.
pub fn allowed_in_it(i: &Instr, last: bool) -> bool {
    match i {
        Instr::It { .. } | Instr::Cbz { .. } | Instr::Cps { .. } => false,
        Instr::B { cond, .. } => last && *cond == AL,
        _ => last || !changes_pc(i),
    }
}

/// A 16-bit instruction as it is written inside an IT block, where the
/// flag-setting forms leave the flags alone.
pub fn quiet(i: &Instr) -> Instr {
    let mut i = *i;
    if let Instr::Dp { s, .. }
    | Instr::Mov { s, .. }
    | Instr::Mvn { s, .. }
    | Instr::ShiftReg { s, .. }
    | Instr::Mul { s, .. } = &mut i
    {
        *s = false;
    }
    i
}

/// Whether an instruction may continue somewhere else than after itself.
pub fn changes_pc(i: &Instr) -> bool {
    match *i {
        Instr::B { .. }
        | Instr::Bl { .. }
        | Instr::Bx { .. }
        | Instr::Blx { .. }
        | Instr::Cbz { .. }
        | Instr::Table { .. } => true,
        Instr::Dp { rd, .. } | Instr::Mov { rd, .. } => rd == PC,
        Instr::Mem { load, rt, .. } => load && rt == PC,
        Instr::Block { load, list, .. } => load && list >> PC & 1 != 0,
        _ => false,
    }
}
