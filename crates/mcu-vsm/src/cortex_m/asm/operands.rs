//! From a mnemonic with its operands to an instruction.

use super::*;

/// An operand as an address.
enum Place {
    Memory(u8, Addr),
    /// A distance from the instruction's aligned address + 4.
    Near(i64),
}

impl Assembler<'_> {
    pub(super) fn instruction(
        &mut self,
        k: usize,
        line: usize,
        m: &Mnemonic,
        ops: &[&str],
        guessed: &Cell<bool>,
    ) -> R<Built> {
        if let ("ldr", [rt, value]) = (m.base, ops)
            && let Some(text) = value.strip_prefix('=')
        {
            return self.load_value(k, line, m, reg(rt)?, text.trim(), guessed);
        }
        Reading {
            a: self,
            m,
            ops,
            guessed,
        }
        .instruction()
    }

    /// `ldr rt, =value`.
    fn load_value(
        &mut self,
        k: usize,
        line: usize,
        m: &Mnemonic,
        rt: u8,
        text: &str,
        guessed: &Cell<bool>,
    ) -> R<Built> {
        let (v, constant) = self.eval_with(text, true, guessed)?;
        let v = Self::word(v)?;
        if constant && !matches!(rt, SP | PC) && m.wide != Some(false) {
            let mov = |op2| Instr::Mov {
                s: false,
                rd: rt,
                op2,
            };
            if instr::thumb_imm(v).is_some() {
                return Ok(mov(Op2::Imm(v)).into());
            }
            if instr::thumb_imm(!v).is_some() {
                return Ok(Instr::Mvn {
                    s: false,
                    rd: rt,
                    op2: Op2::Imm(!v),
                }
                .into());
            }
            if let Ok(imm) = u16::try_from(v) {
                return Ok(Instr::MovW { rd: rt, imm }.into());
            }
        }
        self.pool.push(Literal {
            statement: k,
            line,
            value: v,
        });
        let pc = self.here().wrapping_add(4) & !3;
        let at = match self.old.literals.get(&k) {
            Some(at) => *at,
            None => {
                guessed.set(true);
                pc
            }
        };
        Ok(Instr::Mem {
            load: true,
            size: Size::Word,
            signed: false,
            user: false,
            rt,
            rn: PC,
            addr: near(i64::from(at) - i64::from(pc))?,
        }
        .into())
    }
}

fn reg(name: &str) -> R<u8> {
    register(name).ok_or_else(|| format!("expected a register, not `{}`", name.trim()))
}

/// A signed offset as an address.
fn near(d: i64) -> R<Addr> {
    let offset = u16::try_from(d.unsigned_abs())
        .ok()
        .filter(|d| *d <= 4095)
        .ok_or(
            "the address is more than 4095 bytes away (a `.ltorg` nearer by brings literals \
             closer)",
        )?;
    Ok(Addr::Imm {
        offset,
        add: d >= 0,
        index: Index::Offset,
    })
}

fn shift_by_name(name: &str) -> Option<Shift> {
    Some(match name.to_ascii_lowercase().as_str() {
        "lsl" | "asl" => Shift::Lsl,
        "lsr" => Shift::Lsr,
        "asr" => Shift::Asr,
        "ror" => Shift::Ror,
        _ => return None,
    })
}

/// A shift by a constant, in the form instructions hold.
fn shifted(rm: u8, shift: Shift, n: i64) -> R<Op2> {
    let (max, name) = match shift {
        Shift::Lsl => (31, "lsl"),
        Shift::Ror => (31, "ror"),
        Shift::Lsr => (32, "lsr"),
        Shift::Asr => (32, "asr"),
    };
    let n = u8::try_from(n)
        .ok()
        .filter(|n| *n <= max)
        .ok_or_else(|| format!("{name} by {n} is out of range (0 to {max})"))?;
    Ok(if n == 0 {
        Op2::Reg(rm, Shift::Lsl, 0)
    } else {
        Op2::Reg(rm, shift, n)
    })
}

/// A second operand, or a shift by a register.
enum Second {
    Op(Op2),
    ByReg(u8, Shift, u8),
}

/// One instruction being read.
struct Reading<'r, 't> {
    a: &'r Assembler<'t>,
    m: &'r Mnemonic,
    ops: &'r [&'r str],
    guessed: &'r Cell<bool>,
}

impl Reading<'_, '_> {
    fn op(&self, k: usize) -> R<&str> {
        self.ops
            .get(k)
            .copied()
            .ok_or_else(|| format!("`{}` needs more operands", self.m.base))
    }

    fn count(&self, n: std::ops::RangeInclusive<usize>) -> R<()> {
        if n.contains(&self.ops.len()) {
            return Ok(());
        }
        let want = if n.start() == n.end() {
            format!("{}", n.start())
        } else {
            format!("{} to {}", n.start(), n.end())
        };
        Err(format!(
            "`{}` takes {want} operands, not {}",
            self.m.base,
            self.ops.len()
        ))
    }

    fn reg(&self, k: usize) -> R<u8> {
        reg(self.op(k)?)
    }

    fn value(&self, text: &str, thumb: bool) -> R<i64> {
        Ok(self.a.eval_with(text, thumb, self.guessed)?.0)
    }

    /// A constant, with or without its `#`.
    fn constant(&self, text: &str) -> R<i64> {
        let t = text.trim();
        let t = t.strip_prefix(['#', '$']).unwrap_or(t);
        self.value(t, true)
    }

    /// Operand `k` as a constant from `lo` to `hi`.
    fn number(&self, k: usize, lo: i64, hi: i64) -> R<u16> {
        let v = self.constant(self.op(k)?)?;
        if !(lo..=hi).contains(&v) {
            return Err(format!("{v} is out of range ({lo} to {hi})"));
        }
        u16::try_from(v).map_err(|_| format!("{v} is out of range"))
    }

    /// `lsl #2`, `rrx` or `lsl r3` after a register.
    fn shift(&self, rm: u8, text: &str) -> R<Second> {
        let t = text.trim();
        if t.eq_ignore_ascii_case("rrx") {
            return Ok(Second::Op(Op2::Reg(rm, Shift::Ror, 0)));
        }
        let bad = || format!("expected a shift such as `lsl #2`, not `{t}`");
        let shift = t.get(..3).and_then(shift_by_name).ok_or_else(bad)?;
        let by = t.get(3..).unwrap_or("").trim();
        if by.is_empty() {
            return Err(bad());
        }
        if let Some(rs) = register(by) {
            return Ok(Second::ByReg(rm, shift, rs));
        }
        shifted(rm, shift, self.constant(by)?).map(Second::Op)
    }

    /// The operands from `k` on as the flexible second operand. The value
    /// tells whether a constant was written negative.
    fn second(&self, k: usize) -> R<(Second, bool)> {
        let text = self.op(k)?;
        if let Some(rm) = register(text) {
            return Ok((
                match self.ops.get(k + 1) {
                    Some(s) => self.shift(rm, s)?,
                    None => Second::Op(Op2::Reg(rm, Shift::Lsl, 0)),
                },
                false,
            ));
        }
        if self.ops.len() > k + 1 {
            return Err(format!("expected a register, not `{text}`"));
        }
        let v = self.constant(text)?;
        Ok((Second::Op(Op2::Imm(Assembler::word(v)?)), v < 0))
    }

    fn op2(&self, k: usize) -> R<(Op2, bool)> {
        match self.second(k)? {
            (Second::Op(o), negative) => Ok((o, negative)),
            (Second::ByReg(..), _) => Err(format!(
                "`{}` cannot shift by a register: shift with a separate instruction",
                self.m.base
            )),
        }
    }

    /// The distance of a branch.
    fn branch(&self, k: usize) -> R<i32> {
        let text = self.op(k)?;
        let t = text.trim();
        let from = i64::from(self.a.here()) + 4;
        let d = if let Some(t) = t.strip_prefix('#') {
            self.value(t, false)?
        } else {
            self.value(t, false)? - from
        };
        if d % 2 != 0 {
            return Err("a branch goes to an even address".into());
        }
        i32::try_from(d).map_err(|_| "the target is too far for this branch".into())
    }

    /// Operand `k` (and `k + 1` after a bracket) as an address.
    fn place(&self, k: usize) -> R<Place> {
        let text = self.op(k)?;
        let Some(rest) = text.strip_prefix('[') else {
            if self.ops.len() > k + 1 {
                return Err(format!("expected an address such as [r0], not `{text}`"));
            }
            let pc = i64::from(self.a.here().wrapping_add(4) & !3);
            return Ok(Place::Near(self.value(text, false)? - pc));
        };
        let (inside, pre) = if let Some(i) = rest.strip_suffix('!') {
            (i.trim_end(), true)
        } else {
            (rest, false)
        };
        let inside = inside
            .strip_suffix(']')
            .ok_or_else(|| format!("expected an address such as [r0, #4], not `{text}`"))?;
        let parts = split_operands(inside);
        let rn = reg(parts.first().copied().unwrap_or(""))?;
        if let Some(post) = self.ops.get(k + 1) {
            if self.ops.len() > k + 2 || parts.len() > 1 || pre {
                return Err("expected an address such as [r0], #4".into());
            }
            return Ok(Place::Memory(rn, self.offset(post, Index::Post)?));
        }
        let index = if pre { Index::Pre } else { Index::Offset };
        let addr = match parts.as_slice() {
            [_] => Addr::Imm {
                offset: 0,
                add: true,
                index,
            },
            [_, x] => match register(x) {
                Some(rm) if !pre => Addr::Reg { rm, shift: 0 },
                Some(_) => {
                    return Err("`!` goes with a constant offset only".into());
                }
                None if x.starts_with('-') && register(x.trim_start_matches('-')).is_some() => {
                    return Err("an index register can only be added".into());
                }
                None => self.offset(x, index)?,
            },
            [_, x, s] if !pre => match self.shift(reg(x)?, s)? {
                Second::Op(Op2::Reg(rm, Shift::Lsl, shift)) if shift <= 3 => {
                    Addr::Reg { rm, shift }
                }
                _ => return Err("an index register can be shifted by lsl #0 to #3 only".into()),
            },
            _ => return Err(format!("cannot read the address `{text}`")),
        };
        Ok(Place::Memory(rn, addr))
    }

    fn offset(&self, text: &str, index: Index) -> R<Addr> {
        let v = self.constant(text)?;
        let minus = text
            .trim()
            .trim_start_matches('#')
            .trim_start()
            .starts_with('-');
        let offset = u16::try_from(v.unsigned_abs())
            .map_err(|_| format!("the offset {v} is out of range"))?;
        Ok(Addr::Imm {
            offset,
            add: v > 0 || v == 0 && !minus,
            index,
        })
    }

    /// An address, with a nearby one relative to PC.
    fn address(&self, k: usize) -> R<(u8, Addr)> {
        Ok(match self.place(k)? {
            Place::Memory(rn, addr) => (rn, addr),
            Place::Near(d) => (PC, near(d)?),
        })
    }

    /// `{r0-r3, lr}`
    fn list(&self, k: usize) -> R<u16> {
        let text = self.op(k)?;
        let inside = text
            .strip_prefix('{')
            .and_then(|t| t.strip_suffix('}'))
            .ok_or_else(|| format!("expected registers such as {{r0-r3, lr}}, not `{text}`"))?;
        let mut list = 0u16;
        for part in inside.split(',') {
            let (a, b) = match part.split_once('-') {
                Some((a, b)) => (reg(a)?, reg(b)?),
                None => (reg(part)?, reg(part)?),
            };
            if b < a {
                return Err(format!("`{}` runs backwards", part.trim()));
            }
            for r in a..=b {
                if list >> r & 1 != 0 {
                    return Err(format!("{} is in the list twice", instr::reg_name(r)));
                }
                list |= 1 << r;
            }
        }
        Ok(list)
    }

    /// Registers for an operation of two or three operands: rd, rn and
    /// where the second operand starts.
    fn three(&self) -> R<(u8, u8, usize)> {
        let rd = self.reg(0)?;
        // `add r0, r1, r2` against `add r0, r1` and `add r0, r1, lsl #2`.
        let long = self.ops.len() >= 3
            && !(self.ops.len() == 3
                && self.ops.get(2).is_some_and(|t| {
                    register(t).is_none()
                        && (t.eq_ignore_ascii_case("rrx")
                            || t.get(..3).and_then(shift_by_name).is_some()
                                && t.get(3..).is_some_and(|r| r.starts_with([' ', '\t', '#'])))
                }));
        if long {
            Ok((rd, self.reg(1)?, 2))
        } else {
            self.op(1)?;
            Ok((rd, rd, 1))
        }
    }

    fn data(&self, op: Dp) -> R<Built> {
        self.count(2..=4)?;
        let s = self.m.s;
        let (rd, rn, k) = self.three()?;
        let (op2, negative) = self.op2(k)?;
        let two = k == 1;
        let make = |op, op2| Built {
            instr: Instr::Dp { op, s, rd, rn, op2 },
            two,
        };
        let Op2::Imm(v) = op2 else {
            return Ok(make(op, op2));
        };
        let fits = |v| instr::thumb_imm(v).is_some();
        // The operation that does the same with another constant.
        let other = match op {
            Dp::Add => Some((Dp::Sub, v.wrapping_neg())),
            Dp::Sub => Some((Dp::Add, v.wrapping_neg())),
            Dp::Adc => Some((Dp::Sbc, !v)),
            Dp::Sbc => Some((Dp::Adc, !v)),
            Dp::And => Some((Dp::Bic, !v)),
            Dp::Bic => Some((Dp::And, !v)),
            Dp::Orr => Some((Dp::Orn, !v)),
            Dp::Orn => Some((Dp::Orr, !v)),
            Dp::Eor | Dp::Rsb => None,
        };
        let adds = matches!(op, Dp::Add | Dp::Sub);
        if adds && rn == PC && !s {
            let sub = (op == Dp::Sub) != negative;
            let imm = if negative { v.wrapping_neg() } else { v };
            let imm = u16::try_from(imm)
                .ok()
                .filter(|v| *v <= 4095)
                .ok_or("an offset from pc is 4095 at most")?;
            return Ok(Instr::AddWide { sub, rd, rn, imm }.into());
        }
        if adds && negative && v != 0x8000_0000 {
            if let Some((op, v)) = other {
                return Ok(self.plain(op, v, rd, rn, two));
            }
        } else if adds {
            return Ok(match other {
                Some((o, w)) if !fits(v) && v > 4095 && (fits(w) || !s && w <= 4095) => {
                    self.plain(o, w, rd, rn, two)
                }
                _ => self.plain(op, v, rd, rn, two),
            });
        }
        Ok(match other {
            Some((o, w)) if !fits(v) && fits(w) => make(o, Op2::Imm(w)),
            _ => make(op, op2),
        })
    }

    /// ADD or SUB of a constant, as ADDW or SUBW where only that fits.
    fn plain(&self, op: Dp, v: u32, rd: u8, rn: u8, two: bool) -> Built {
        let s = self.m.s;
        match u16::try_from(v) {
            Ok(imm) if !s && imm <= 4095 && instr::thumb_imm(v).is_none() => {
                let i = Instr::Dp {
                    op,
                    s,
                    rd,
                    rn,
                    op2: Op2::Imm(v),
                };
                // `add sp, #508` has a 16-bit form of its own.
                if self.m.wide != Some(true) && instr::narrow(&i, false).is_some() {
                    return Built { instr: i, two };
                }
                Instr::AddWide {
                    sub: op == Dp::Sub,
                    rd,
                    rn,
                    imm,
                }
                .into()
            }
            _ => Built {
                instr: Instr::Dp {
                    op,
                    s,
                    rd,
                    rn,
                    op2: Op2::Imm(v),
                },
                two,
            },
        }
    }

    fn moves(&self) -> R<Built> {
        self.count(2..=3)?;
        let s = self.m.s;
        let rd = self.reg(0)?;
        let not = self.m.base == "mvn";
        let op2 = match self.second(1)?.0 {
            Second::ByReg(rn, op, rm) if !not => {
                return Ok(Instr::ShiftReg { op, s, rd, rn, rm }.into());
            }
            Second::ByReg(..) => return Err("`mvn` cannot shift by a register".into()),
            Second::Op(o) => o,
        };
        if let Op2::Imm(v) = op2
            && instr::thumb_imm(v).is_none()
        {
            if instr::thumb_imm(!v).is_some() {
                let op2 = Op2::Imm(!v);
                return Ok(if not {
                    Instr::Mov { s, rd, op2 }
                } else {
                    Instr::Mvn { s, rd, op2 }
                }
                .into());
            }
            let direct = if not { !v } else { v };
            if !s && let Ok(imm) = u16::try_from(direct) {
                return Ok(Instr::MovW { rd, imm }.into());
            }
        }
        Ok(if not {
            Instr::Mvn { s, rd, op2 }
        } else {
            Instr::Mov { s, rd, op2 }
        }
        .into())
    }

    fn compare(&self, op: CmpOp) -> R<Built> {
        self.count(2..=3)?;
        let rn = self.reg(0)?;
        let (op2, _) = self.op2(1)?;
        if let Op2::Imm(v) = op2 {
            let other = match op {
                CmpOp::Cmp => Some(CmpOp::Cmn),
                CmpOp::Cmn => Some(CmpOp::Cmp),
                _ => None,
            };
            let w = v.wrapping_neg();
            if let Some(op) = other
                && instr::thumb_imm(v).is_none()
                && instr::thumb_imm(w).is_some()
            {
                return Ok(Instr::Cmp {
                    op,
                    rn,
                    op2: Op2::Imm(w),
                }
                .into());
            }
        }
        Ok(Instr::Cmp { op, rn, op2 }.into())
    }

    fn shifts(&self, op: Shift) -> R<Built> {
        self.count(2..=3)?;
        let s = self.m.s;
        let rd = self.reg(0)?;
        let (rn, by) = if self.ops.len() == 3 {
            (self.reg(1)?, self.op(2)?)
        } else {
            (rd, self.op(1)?)
        };
        if let Some(rm) = register(by) {
            return Ok(Instr::ShiftReg { op, s, rd, rn, rm }.into());
        }
        let op2 = shifted(rn, op, self.constant(by)?)?;
        Ok(Instr::Mov { s, rd, op2 }.into())
    }

    fn memory(&self, load: bool, size: Size, signed: bool, user: bool) -> R<Built> {
        self.count(2..=3)?;
        let rt = self.reg(0)?;
        let (rn, addr) = self.address(1)?;
        if !load && rn == PC {
            return Err("a store cannot use an address relative to pc".into());
        }
        if user
            && !matches!(
                addr,
                Addr::Imm {
                    index: Index::Offset,
                    ..
                }
            )
        {
            return Err(format!(
                "`{}` takes an address such as [r0, #4]",
                self.m.base
            ));
        }
        Ok(Instr::Mem {
            load,
            size,
            signed,
            user,
            rt,
            rn,
            addr,
        }
        .into())
    }

    fn block(&self, load: bool, before: bool) -> R<Built> {
        self.count(2..=2)?;
        let base = self.op(0)?;
        let (base, wback) = match base.strip_suffix('!') {
            Some(b) => (b, true),
            None => (base, false),
        };
        self.registers(load, before, wback, reg(base)?, self.list(1)?)
    }

    fn registers(&self, load: bool, before: bool, wback: bool, rn: u8, list: u16) -> R<Built> {
        let i = Instr::Block {
            load,
            before,
            wback,
            rn,
            list,
        };
        // A single register has no 32-bit form but that of LDR and STR.
        if list.count_ones() == 1
            && (self.m.wide == Some(true) || instr::narrow(&i, false).is_none())
        {
            return Ok(Instr::Mem {
                load,
                size: Size::Word,
                signed: false,
                user: false,
                rt: list.trailing_zeros() as u8,
                rn,
                addr: Addr::Imm {
                    offset: if before || wback { 4 } else { 0 },
                    add: !before,
                    index: match (before, wback) {
                        (true, true) => Index::Pre,
                        (false, true) => Index::Post,
                        _ => Index::Offset,
                    },
                },
            }
            .into());
        }
        Ok(i.into())
    }

    fn exclusive(&self, load: bool, size: Size) -> R<Built> {
        let first = usize::from(!load);
        self.count(2 + first..=2 + first)?;
        let rt = self.reg(first)?;
        let Place::Memory(
            rn,
            Addr::Imm {
                offset,
                add: true,
                index: Index::Offset,
            },
        ) = self.place(1 + first)?
        else {
            return Err(format!("`{}` takes an address such as [r0]", self.m.base));
        };
        if size != Size::Word && offset != 0 {
            return Err(format!("`{}` takes no offset", self.m.base));
        }
        Ok(if load {
            Instr::LoadEx {
                size,
                rt,
                rn,
                offset,
            }
        } else {
            Instr::StoreEx {
                size,
                rd: self.reg(0)?,
                rt,
                rn,
                offset,
            }
        }
        .into())
    }

    fn special(&self, k: usize) -> R<u8> {
        let name = self.op(k)?;
        instr::sysm_by_name(name).ok_or_else(|| format!("unknown special register `{name}`"))
    }

    fn instruction(&self) -> R<Built> {
        use Instr as I;
        let m = self.m;
        let none = |i: Instr| self.count(0..=0).map(|()| Built::from(i));
        let i = match m.base {
            "and" => return self.data(Dp::And),
            "bic" => return self.data(Dp::Bic),
            "orr" => return self.data(Dp::Orr),
            "orn" => return self.data(Dp::Orn),
            "eor" => return self.data(Dp::Eor),
            "add" => return self.data(Dp::Add),
            "adc" => return self.data(Dp::Adc),
            "sbc" => return self.data(Dp::Sbc),
            "sub" => return self.data(Dp::Sub),
            "rsb" => return self.data(Dp::Rsb),
            "addw" | "subw" => {
                self.count(2..=3)?;
                let (rd, rn, k) = self.three()?;
                I::AddWide {
                    sub: m.base == "subw",
                    rd,
                    rn,
                    imm: self.number(k, 0, 4095)?,
                }
            }
            "neg" => {
                self.count(2..=2)?;
                I::Dp {
                    op: Dp::Rsb,
                    s: m.s,
                    rd: self.reg(0)?,
                    rn: self.reg(1)?,
                    op2: Op2::Imm(0),
                }
            }
            "adr" => {
                self.count(2..=2)?;
                let Place::Near(d) = self.place(1)? else {
                    return Err("`adr` takes a label".into());
                };
                let imm = u16::try_from(d.unsigned_abs())
                    .ok()
                    .filter(|d| *d <= 4095)
                    .ok_or("the label is more than 4095 bytes away: use `ldr rX, =label`")?;
                I::AddWide {
                    sub: d < 0,
                    rd: self.reg(0)?,
                    rn: PC,
                    imm,
                }
            }
            "mov" | "mvn" | "cpy" => return self.moves(),
            "movw" | "movt" => {
                self.count(2..=2)?;
                let (rd, imm) = (self.reg(0)?, self.number(1, 0, 0xFFFF)?);
                if m.base == "movw" {
                    I::MovW { rd, imm }
                } else {
                    I::MovT { rd, imm }
                }
            }
            "tst" => return self.compare(CmpOp::Tst),
            "teq" => return self.compare(CmpOp::Teq),
            "cmp" => return self.compare(CmpOp::Cmp),
            "cmn" => return self.compare(CmpOp::Cmn),
            "lsl" => return self.shifts(Shift::Lsl),
            "lsr" => return self.shifts(Shift::Lsr),
            "asr" => return self.shifts(Shift::Asr),
            "ror" => return self.shifts(Shift::Ror),
            "rrx" => {
                self.count(1..=2)?;
                I::Mov {
                    s: m.s,
                    rd: self.reg(0)?,
                    op2: Op2::Reg(self.reg(self.ops.len() - 1)?, Shift::Ror, 0),
                }
            }
            "bfc" => {
                self.count(3..=3)?;
                self.field(1, |lsb, width| {
                    Ok(I::Bfi {
                        rd: self.reg(0)?,
                        rn: PC,
                        lsb,
                        width,
                    })
                })?
            }
            "bfi" => {
                self.count(4..=4)?;
                let rn = self.reg(1)?;
                if rn == PC {
                    return Err("`bfi` cannot use pc".into());
                }
                self.field(2, |lsb, width| {
                    Ok(I::Bfi {
                        rd: self.reg(0)?,
                        rn,
                        lsb,
                        width,
                    })
                })?
            }
            "sbfx" | "ubfx" => {
                self.count(4..=4)?;
                self.field(2, |lsb, width| {
                    Ok(I::Bfx {
                        signed: m.base == "sbfx",
                        rd: self.reg(0)?,
                        rn: self.reg(1)?,
                        lsb,
                        width,
                    })
                })?
            }
            "ssat" | "usat" => {
                self.count(3..=4)?;
                let signed = m.base == "ssat";
                let (lo, hi) = if signed { (1, 32) } else { (0, 31) };
                let rn = self.reg(2)?;
                let (asr, amount) = match self.ops.get(3) {
                    None => (false, 0),
                    Some(s) => match self.shift(rn, s)? {
                        Second::Op(Op2::Reg(_, Shift::Lsl, n)) => (false, n),
                        Second::Op(Op2::Reg(_, Shift::Asr, n)) if n < 32 => (true, n),
                        _ => return Err(format!("`{}` shifts by lsl or asr #0 to #31", m.base)),
                    },
                };
                I::Sat {
                    signed,
                    rd: self.reg(0)?,
                    bits: self.number(1, lo, hi)? as u8,
                    rn,
                    asr,
                    amount,
                }
            }
            "clz" | "rbit" | "rev" | "rev16" | "revsh" => {
                self.count(2..=2)?;
                I::Un {
                    op: match m.base {
                        "clz" => UnOp::Clz,
                        "rbit" => UnOp::Rbit,
                        "rev" => UnOp::Rev,
                        "rev16" => UnOp::Rev16,
                        _ => UnOp::Revsh,
                    },
                    rd: self.reg(0)?,
                    rm: self.reg(1)?,
                }
            }
            "sxtb" | "sxth" | "uxtb" | "uxth" => {
                self.count(2..=3)?;
                let rm = self.reg(1)?;
                let rot = match self.ops.get(2) {
                    None => 0,
                    Some(s) => match self.shift(rm, s)? {
                        Second::Op(Op2::Reg(_, Shift::Ror, n)) if n > 0 && n % 8 == 0 => n,
                        Second::Op(Op2::Reg(_, Shift::Lsl, 0)) => 0,
                        _ => return Err(format!("`{}` rotates by ror #8, #16 or #24", m.base)),
                    },
                };
                I::Ext {
                    op: match m.base {
                        "sxtb" => Extend::Sxtb,
                        "sxth" => Extend::Sxth,
                        "uxtb" => Extend::Uxtb,
                        _ => Extend::Uxth,
                    },
                    rd: self.reg(0)?,
                    rm,
                    rot,
                }
            }
            "mul" => {
                self.count(2..=3)?;
                let rd = self.reg(0)?;
                let rn = self.reg(1)?;
                I::Mul {
                    s: m.s,
                    rd,
                    rn,
                    rm: if self.ops.len() == 3 {
                        self.reg(2)?
                    } else {
                        rd
                    },
                }
            }
            "mla" | "mls" => {
                self.count(4..=4)?;
                I::Mla {
                    sub: m.base == "mls",
                    rd: self.reg(0)?,
                    rn: self.reg(1)?,
                    rm: self.reg(2)?,
                    ra: self.reg(3)?,
                }
            }
            "smull" | "umull" | "smlal" | "umlal" => {
                self.count(4..=4)?;
                I::Long {
                    op: match m.base {
                        "smull" => LongOp::Smull,
                        "umull" => LongOp::Umull,
                        "smlal" => LongOp::Smlal,
                        _ => LongOp::Umlal,
                    },
                    lo: self.reg(0)?,
                    hi: self.reg(1)?,
                    rn: self.reg(2)?,
                    rm: self.reg(3)?,
                }
            }
            "sdiv" | "udiv" => {
                self.count(2..=3)?;
                let last = self.ops.len() - 1;
                I::Div {
                    signed: m.base == "sdiv",
                    rd: self.reg(0)?,
                    rn: self.reg(last - 1)?,
                    rm: self.reg(last)?,
                }
            }
            "ldr" => return self.memory(true, Size::Word, false, false),
            "ldrb" => return self.memory(true, Size::Byte, false, false),
            "ldrh" => return self.memory(true, Size::Half, false, false),
            "ldrsb" => return self.memory(true, Size::Byte, true, false),
            "ldrsh" => return self.memory(true, Size::Half, true, false),
            "ldrt" => return self.memory(true, Size::Word, false, true),
            "ldrbt" => return self.memory(true, Size::Byte, false, true),
            "ldrht" => return self.memory(true, Size::Half, false, true),
            "ldrsbt" => return self.memory(true, Size::Byte, true, true),
            "ldrsht" => return self.memory(true, Size::Half, true, true),
            "str" => return self.memory(false, Size::Word, false, false),
            "strb" => return self.memory(false, Size::Byte, false, false),
            "strh" => return self.memory(false, Size::Half, false, false),
            "strt" => return self.memory(false, Size::Word, false, true),
            "strbt" => return self.memory(false, Size::Byte, false, true),
            "strht" => return self.memory(false, Size::Half, false, true),
            "ldrd" | "strd" => {
                self.count(3..=4)?;
                let (rn, addr) = self.address(2)?;
                let Addr::Imm { offset, add, index } = addr else {
                    return Err(format!("`{}` takes a constant offset only", m.base));
                };
                I::Dual {
                    load: m.base == "ldrd",
                    rt: self.reg(0)?,
                    rt2: self.reg(1)?,
                    rn,
                    offset,
                    add,
                    index,
                }
            }
            "ldrex" => return self.exclusive(true, Size::Word),
            "ldrexb" => return self.exclusive(true, Size::Byte),
            "ldrexh" => return self.exclusive(true, Size::Half),
            "strex" => return self.exclusive(false, Size::Word),
            "strexb" => return self.exclusive(false, Size::Byte),
            "strexh" => return self.exclusive(false, Size::Half),
            "clrex" => return none(I::Clrex),
            "pld" | "pli" => {
                self.count(1..=1)?;
                let (rn, addr) = self.address(0)?;
                I::Preload {
                    data: m.base == "pld",
                    rn,
                    addr,
                }
            }
            "ldm" | "ldmia" | "ldmfd" => return self.block(true, false),
            "ldmdb" | "ldmea" => return self.block(true, true),
            "stm" | "stmia" | "stmea" => return self.block(false, false),
            "stmdb" | "stmfd" => return self.block(false, true),
            "push" | "pop" => {
                self.count(1..=1)?;
                let pop = m.base == "pop";
                return self.registers(pop, !pop, true, SP, self.list(0)?);
            }
            "b" => {
                self.count(1..=1)?;
                I::B {
                    cond: if self.in_it() {
                        AL
                    } else {
                        m.cond.unwrap_or(AL)
                    },
                    offset: self.branch(0)?,
                }
            }
            "bl" => {
                self.count(1..=1)?;
                I::Bl {
                    offset: self.branch(0)?,
                }
            }
            "bx" => {
                self.count(1..=1)?;
                I::Bx { rm: self.reg(0)? }
            }
            "blx" => {
                self.count(1..=1)?;
                I::Blx {
                    rm: register(self.op(0)?)
                        .ok_or("`blx` takes a register: call a label with `bl`")?,
                }
            }
            "cbz" | "cbnz" => {
                self.count(2..=2)?;
                let far = "CBZ and CBNZ only jump forwards, by 126 bytes at most; use CMP and a \
                           branch";
                let d = self.branch(1)?;
                I::Cbz {
                    nonzero: m.base == "cbnz",
                    rn: self.reg(0)?,
                    offset: if self.guessed.get() {
                        0
                    } else {
                        u8::try_from(d).ok().filter(|d| *d <= 126).ok_or(far)?
                    },
                }
            }
            "tbb" | "tbh" => {
                self.count(1..=1)?;
                let half = m.base == "tbh";
                match self.place(0)? {
                    Place::Memory(rn, Addr::Reg { rm, shift }) if shift == u8::from(half) => {
                        I::Table { half, rn, rm }
                    }
                    _ if half => return Err("`tbh` takes [rn, rm, lsl #1]".into()),
                    _ => return Err("`tbb` takes [rn, rm]".into()),
                }
            }
            "nop" => return none(I::Hint(Hint::Nop)),
            "yield" => return none(I::Hint(Hint::Yield)),
            "wfe" => return none(I::Hint(Hint::Wfe)),
            "wfi" => return none(I::Hint(Hint::Wfi)),
            "sev" => return none(I::Hint(Hint::Sev)),
            "dbg" => {
                self.count(1..=1)?;
                I::Hint(Hint::Dbg(self.number(0, 0, 15)? as u8))
            }
            "cpsid" | "cpsie" => {
                self.count(1..=1)?;
                let which = self.op(0)?.to_ascii_lowercase();
                let (i, f) = (which.contains('i'), which.contains('f'));
                if !matches!(which.as_str(), "i" | "f" | "if" | "fi") {
                    return Err(format!("`{}` takes i, f or if", m.base));
                }
                I::Cps {
                    disable: m.base == "cpsid",
                    i,
                    f,
                }
            }
            "mrs" => {
                self.count(2..=2)?;
                I::Mrs {
                    rd: self.reg(0)?,
                    sysm: self.special(1)?,
                }
            }
            "msr" => {
                self.count(2..=2)?;
                I::Msr {
                    sysm: self.special(0)?,
                    rn: self.reg(1)?,
                }
            }
            "dsb" | "dmb" | "isb" => {
                self.count(0..=1)?;
                let option = match self.ops.first() {
                    None => 15,
                    Some(o) if o.eq_ignore_ascii_case("sy") => 15,
                    Some(_) => self.number(0, 0, 15)? as u8,
                };
                I::Barrier {
                    op: match m.base {
                        "dsb" => Barrier::Dsb,
                        "dmb" => Barrier::Dmb,
                        _ => Barrier::Isb,
                    },
                    option,
                }
            }
            "svc" => {
                self.count(1..=1)?;
                I::Svc(self.number(0, 0, 255)? as u8)
            }
            "bkpt" => {
                self.count(0..=1)?;
                I::Bkpt(if self.ops.is_empty() {
                    0
                } else {
                    self.number(0, 0, 255)? as u8
                })
            }
            "udf" => {
                self.count(1..=1)?;
                I::Udf(self.number(0, 0, 0xFFFF)?)
            }
            other => return Err(format!("not yet supported: `{other}`")),
        };
        Ok(i.into())
    }

    /// Whether this instruction stands in an IT block.
    fn in_it(&self) -> bool {
        self.a.inside
    }

    /// Bit field operands `#lsb, #width` from operand `k` on.
    fn field(&self, k: usize, make: impl Fn(u8, u8) -> R<Instr>) -> R<Instr> {
        let lsb = self.number(k, 0, 31)?;
        let width = self.number(k + 1, 1, 32)?;
        if lsb + width > 32 {
            return Err(format!(
                "a field of {width} bits from bit {lsb} goes past bit 31"
            ));
        }
        make(lsb as u8, width as u8)
    }
}
