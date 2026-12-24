//! The ARM Cortex-M3 processor core (ARMv7-M).
//!
//! [`Core`] runs the complete Thumb-2 instruction set of the Cortex-M3
//! ([`instr`]) with its flags, IT blocks, two stack pointers, privileged
//! and unprivileged code, exclusive accesses and bit-banding, and its
//! exceptions ([`nvic`]): stacking, priorities, preemption, tail-chaining,
//! SysTick, SVC, PendSV and the sleep instructions. What surrounds the core
//! (flash, SRAM, peripherals) is a [`System`]; [`crate::stm32f1`] is one.
//!
//! Sources: the public ARMv7-M Architecture Reference Manual (ARM DDI 0403)
//! and the Cortex-M3 Technical Reference Manual (ARM DDI 0337), whose
//! instruction timing table gives the cycle counts, for memory without wait
//! states. Where that table gives a range, one rule is used:
//! * a pipeline refill (P, 1 to 3) takes 1 cycle after a branch to a fixed
//!   place, 2 after a branch through a register or memory, and 1 more when
//!   the target is a 32-bit instruction that is not word-aligned;
//! * a load right after another load or store takes 1 cycle instead of 2,
//!   unless its address comes from the load before it;
//! * a division takes 2 to 12 cycles, growing with the size of the result;
//! * a 64-bit product takes 3 cycles when both factors fit in 16 bits, else
//!   5, and 1 more when it accumulates.
//!
//! A fault (a bad address, an undefined instruction, a missing Thumb bit…)
//! stops the program with a message that says what happened and where. The
//! real chip would enter its HardFault handler; that is not modelled.

pub mod asm;
pub mod instr;
pub mod nvic;

use crate::{PinBus, Result, VsmError};
use instr::{
    AL, Addr, Barrier, CmpOp, Dp, Extend, Hint, Index, Instr, LR, LongOp, Op, Op2, PC, SP, Shift,
    Size, UnOp,
};
use nvic::{Effect, HARD_FAULT, Nvic, PPB_END, PPB_START, SVCALL};

/// Flag bits of the program status register.
pub const N: u32 = 1 << 31;
pub const Z: u32 = 1 << 30;
pub const C: u32 = 1 << 29;
pub const V: u32 = 1 << 28;
/// Saturation (sticky).
pub const Q: u32 = 1 << 27;

/// Cycles to enter an exception, to return from one, and to go straight
/// from one to the next.
const ENTRY_CYCLES: u32 = 12;
const RETURN_CYCLES: u32 = 10;
const TAIL_CYCLES: u32 = 6;

/// Why an access or a fetch failed. The core adds where it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trap {
    /// Nothing answers at the address, or not to this kind of access.
    Bus(String),
    /// No valid instruction.
    Usage(String),
    /// A setting that would make the real chip misbehave.
    Setting(String),
    /// Fine on the chip, but not modelled.
    Unsupported(String),
}

/// What the core needs of the chip around it: everything outside the
/// private peripheral bus.
pub trait System {
    /// The instruction at an even address.
    fn op(&self, address: u32) -> std::result::Result<Op, Trap>;
    fn read(
        &mut self,
        address: u32,
        size: Size,
        now: u64,
        pins: &mut dyn PinBus,
    ) -> std::result::Result<u32, Trap>;
    fn write(
        &mut self,
        address: u32,
        size: Size,
        value: u32,
        now: u64,
        pins: &mut dyn PinBus,
    ) -> std::result::Result<(), Trap>;
    /// The interrupt request lines that are high (bit k = IRQ k).
    fn irq_lines(&self) -> u64;
    /// Takes an event for WFE, if a peripheral signalled one.
    fn take_event(&mut self) -> bool;
    /// The names of the interrupt requests, by number.
    fn irq_names(&self) -> &'static [&'static str];
}

/// Why the processor sleeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sleep {
    No,
    /// WFI, or the end of the last handler with SLEEPONEXIT.
    Interrupt,
    /// WFE.
    Event,
}

#[derive(Debug, Clone)]
pub struct Core {
    /// r0..r12, the stack pointer in use, LR; the last entry is unused.
    r: [u32; 16],
    /// The stack pointer not in use.
    other_sp: u32,
    /// Address of the next instruction.
    pc: u32,
    /// N, Z, C, V, Q.
    flags: u32,
    /// The rest of the IT block (ITSTATE), 0 outside one.
    it: u8,
    /// The exception being served, 0 in thread mode.
    ipsr: u8,
    /// CONTROL: unprivileged thread mode, process stack in thread mode.
    npriv: bool,
    spsel: bool,
    /// The exclusive monitor of LDREX.
    exclusive: bool,
    sleep: Sleep,
    pub nvic: Nvic,
    cycles: u64,
    instructions: u64,
    resets: u64,
    /// A BKPT ran.
    stopped: bool,
    /// The program wrote SCB_AIRCR.SYSRESETREQ.
    reset_wanted: bool,
    /// The last instruction was a load or store the next can overlap, and
    /// the register it loaded (16: none).
    overlap: Option<u8>,
    /// The fault that stopped the program, told at every step.
    fault_met: Option<VsmError>,
}

/// Where execution goes after an instruction.
enum Flow {
    Next,
    /// To an address in the same code.
    Jump(u32),
    /// To an address with a Thumb bit, or an exception return.
    Interwork(u32),
}

fn slot(n: u8) -> usize {
    usize::from(n & 15)
}

/// `a + b + carry` with the carry and overflow out.
fn add_with_carry(a: u32, b: u32, carry: bool) -> (u32, bool, bool) {
    let (s, c1) = a.overflowing_add(b);
    let (s, c2) = s.overflowing_add(u32::from(carry));
    let v = (a ^ s) & (b ^ s) & 0x8000_0000 != 0;
    (s, c1 || c2, v)
}

/// A shift by `n` (0..=255) with the carry out.
fn shift_c(v: u32, kind: Shift, n: u32, carry: bool) -> (u32, bool) {
    if n == 0 {
        return (v, carry);
    }
    match kind {
        Shift::Lsl => match n {
            1..=31 => (v << n, v >> (32 - n) & 1 != 0),
            32 => (0, v & 1 != 0),
            _ => (0, false),
        },
        Shift::Lsr => match n {
            1..=31 => (v >> n, v >> (n - 1) & 1 != 0),
            32 => (0, v >> 31 != 0),
            _ => (0, false),
        },
        Shift::Asr => {
            let s = v as i32;
            if n < 32 {
                ((s >> n) as u32, v >> (n - 1) & 1 != 0)
            } else {
                ((s >> 31) as u32, s < 0)
            }
        }
        Shift::Ror => {
            let r = v.rotate_right(n & 31);
            (r, r >> 31 != 0)
        }
    }
}

impl Core {
    /// A core whose interrupt controller has `irqs` request lines.
    pub fn new(irqs: u8) -> Self {
        Self {
            r: [0; 16],
            other_sp: 0,
            pc: 0,
            flags: 0,
            it: 0,
            ipsr: 0,
            npriv: false,
            spsel: false,
            exclusive: false,
            sleep: Sleep::No,
            nvic: Nvic::new(irqs),
            cycles: 0,
            instructions: 0,
            resets: 0,
            stopped: false,
            reset_wanted: false,
            overlap: None,
            fault_met: None,
        }
    }

    /// Reset, with the first two words of the vector table: the stack
    /// pointer and the address of the first instruction. The cycle count
    /// goes on.
    pub fn reset(&mut self, sp: u32, start: u32) {
        let mut core = Self::new(0);
        core.nvic = Nvic::new(self.nvic.irqs());
        core.cycles = self.cycles;
        core.instructions = self.instructions;
        core.resets = self.resets;
        *self = core;
        self.set(SP, sp);
        self.set(LR, 0xFFFF_FFFF);
        self.pc = start & !1;
        if start == 0xFFFF_FFFF && sp == 0xFFFF_FFFF {
            self.fault_met = Some(self.fault(
                "no program",
                "the flash is erased: it must start with the vector table (the first stack \
                 pointer, then the address of the reset handler)",
            ));
        } else if start & 1 == 0 {
            self.fault_met = Some(self.fault(
                "UsageFault",
                &format!(
                    "the reset vector {start:#010x} has no Thumb bit (bit 0): mark the handler \
                     with .thumb_func, or add 1 to its address in the vector table"
                ),
            ));
        }
    }

    // --- looking in --------------------------------------------------------

    /// Address of the next instruction.
    pub fn pc(&self) -> u32 {
        self.pc
    }

    /// Register r0..r12, SP (13), LR (14) or the next address (15).
    pub fn register(&self, n: u8) -> u32 {
        if n == PC { self.pc } else { self.get(n) }
    }

    /// N, Z, C, V and Q in bits 31..27.
    pub fn flags(&self) -> u32 {
        self.flags
    }

    /// The exception being served (0: thread mode).
    pub fn exception(&self) -> u8 {
        self.ipsr
    }

    /// Main and process stack pointers.
    pub fn stack_pointers(&self) -> (u32, u32) {
        let now = self.get(SP);
        if self.on_process_stack() {
            (self.other_sp, now)
        } else {
            (now, self.other_sp)
        }
    }

    pub fn is_unprivileged(&self) -> bool {
        self.npriv && self.ipsr == 0
    }

    /// The condition the next instruction runs under, inside an IT block.
    pub fn it_condition(&self) -> Option<u8> {
        (self.it & 15 != 0).then_some(self.it >> 4)
    }

    pub fn cycles(&self) -> u64 {
        self.cycles
    }

    pub fn instructions(&self) -> u64 {
        self.instructions
    }

    /// Resets the program asked for.
    pub fn resets(&self) -> u64 {
        self.resets
    }

    pub fn is_sleeping(&self) -> bool {
        self.sleep != Sleep::No
    }

    /// Takes the stop a BKPT instruction asked for.
    pub fn take_stop(&mut self) -> bool {
        std::mem::take(&mut self.stopped)
    }

    // --- registers -----------------------------------------------------------

    fn on_process_stack(&self) -> bool {
        self.spsel && self.ipsr == 0
    }

    #[inline]
    fn get(&self, n: u8) -> u32 {
        self.r.get(slot(n)).copied().unwrap_or(0)
    }

    /// A register as an operand: the PC reads as the instruction + 4.
    #[inline]
    fn read_reg(&self, n: u8) -> u32 {
        if n == PC {
            self.pc.wrapping_add(4)
        } else {
            self.get(n)
        }
    }

    #[inline]
    fn set(&mut self, n: u8, v: u32) {
        let v = if n == SP { v & !3 } else { v };
        if let Some(r) = self.r.get_mut(slot(n)) {
            *r = v;
        }
    }

    fn set_flag(&mut self, f: u32, on: bool) {
        if on {
            self.flags |= f;
        } else {
            self.flags &= !f;
        }
    }

    #[inline]
    fn carry(&self) -> bool {
        self.flags & C != 0
    }

    #[inline]
    fn set_nz(&mut self, v: u32) {
        self.flags = self.flags & !(N | Z) | v & N | if v == 0 { Z } else { 0 };
    }

    /// Sets N, Z, C and leaves V.
    fn set_nzc(&mut self, v: u32, c: bool) {
        self.set_nz(v);
        self.set_flag(C, c);
    }

    fn set_nzcv(&mut self, v: u32, c: bool, o: bool) {
        self.set_nzc(v, c);
        self.set_flag(V, o);
    }

    fn holds(&self, cond: u8) -> bool {
        let f = |b: u32| self.flags & b != 0;
        let base = match cond >> 1 {
            0 => f(Z),
            1 => f(C),
            2 => f(N),
            3 => f(V),
            4 => f(C) && !f(Z),
            5 => f(N) == f(V),
            6 => f(N) == f(V) && !f(Z),
            _ => return true,
        };
        base != (cond & 1 != 0)
    }

    fn operand(&self, o: Op2) -> u32 {
        match o {
            Op2::Imm(v) => v,
            Op2::Reg(rm, Shift::Lsl, 0) => self.read_reg(rm),
            Op2::Reg(rm, sh, n) => self.shifted(self.read_reg(rm), sh, n).0,
        }
    }

    /// The second operand with the shifter's carry out.
    fn operand_c(&self, o: Op2) -> (u32, bool) {
        match o {
            Op2::Imm(v) => (v, instr::imm_carry(v).unwrap_or(self.carry())),
            Op2::Reg(rm, sh, n) => self.shifted(self.read_reg(rm), sh, n),
        }
    }

    fn shifted(&self, v: u32, sh: Shift, n: u8) -> (u32, bool) {
        if sh == Shift::Ror && n == 0 {
            // RRX: through the carry.
            return (v >> 1 | u32::from(self.carry()) << 31, v & 1 != 0);
        }
        shift_c(v, sh, u32::from(n), self.carry())
    }

    // --- errors --------------------------------------------------------------

    fn fault(&self, kind: &'static str, message: &str) -> VsmError {
        VsmError::Fault {
            kind,
            pc: self.pc,
            message: message.to_owned(),
        }
    }

    /// The error of an access to `address`.
    fn access_error(&self, address: u32, what: &str, trap: Trap) -> VsmError {
        match trap {
            Trap::Bus(m) => self.fault("BusFault", &format!("{what} {address:#010x}: {m}")),
            Trap::Usage(m) => self.fault("UsageFault", &m),
            Trap::Setting(m) => self.fault("wrong setting", &m),
            Trap::Unsupported(m) => {
                VsmError::Unsupported(format!("{m} (at program address {:#010x})", self.pc))
            }
        }
    }

    // --- memory ----------------------------------------------------------------

    /// The word behind a bit-band alias address, and its bit.
    fn bit_band(address: u32) -> Option<(u32, u32)> {
        let (base, off) = match address >> 25 {
            0x11 => (0x2000_0000, address - 0x2200_0000),
            0x21 => (0x4000_0000, address - 0x4200_0000),
            _ => return None,
        };
        let bit = off >> 2;
        Some((base + (bit >> 5) * 4, bit & 31))
    }

    fn load<S: System>(
        &mut self,
        sys: &mut S,
        pins: &mut dyn PinBus,
        address: u32,
        size: Size,
        user: bool,
    ) -> Result<u32> {
        if (PPB_START..PPB_END).contains(&address) {
            if user || self.is_unprivileged() {
                return Err(self.access_error(
                    address,
                    "read of",
                    Trap::Bus("system registers need privileged code".into()),
                ));
            }
            self.align(address, size)?;
            let r = self.nvic.read(address, size, self.ipsr, self.cycles);
            return r.map_err(|m| self.access_error(address, "read of", m));
        }
        if let Some((word, bit)) = Self::bit_band(address) {
            let r = sys.read(word, Size::Word, self.cycles, pins);
            return r
                .map(|v| v >> bit & 1)
                .map_err(|m| self.access_error(word, "read of", m));
        }
        if self.nvic.ccr & nvic::UNALIGN_TRP != 0 {
            self.align(address, size)?;
        }
        sys.read(address, size, self.cycles, pins)
            .map_err(|m| self.access_error(address, "read of", m))
    }

    #[allow(clippy::too_many_arguments)]
    fn store<S: System>(
        &mut self,
        sys: &mut S,
        pins: &mut dyn PinBus,
        address: u32,
        size: Size,
        value: u32,
        user: bool,
    ) -> Result<()> {
        if (PPB_START..PPB_END).contains(&address) {
            if user || self.is_unprivileged() {
                return Err(self.access_error(
                    address,
                    "write to",
                    Trap::Bus("system registers need privileged code".into()),
                ));
            }
            self.align(address, size)?;
            let r = self.nvic.write(address, size, value, self.cycles);
            if r.map_err(|m| self.access_error(address, "write to", m))? == Effect::Reset {
                self.reset_wanted = true;
            }
            return Ok(());
        }
        if let Some((word, bit)) = Self::bit_band(address) {
            let now = self.cycles;
            let old = sys
                .read(word, Size::Word, now, pins)
                .map_err(|m| self.access_error(word, "write to", m))?;
            let v = old & !(1 << bit) | (value & 1) << bit;
            return sys
                .write(word, Size::Word, v, now, pins)
                .map_err(|m| self.access_error(word, "write to", m));
        }
        if self.nvic.ccr & nvic::UNALIGN_TRP != 0 {
            self.align(address, size)?;
        }
        sys.write(address, size, value, self.cycles, pins)
            .map_err(|m| self.access_error(address, "write to", m))
    }

    /// The fault of an address that is no multiple of the size.
    fn align(&self, address: u32, size: Size) -> Result<()> {
        let mask = match size {
            Size::Byte => 0,
            Size::Half => 1,
            Size::Word => 3,
        };
        if address & mask != 0 {
            return Err(self.fault(
                "UsageFault",
                &format!(
                    "the address {address:#010x} is not a multiple of {}",
                    mask + 1
                ),
            ));
        }
        Ok(())
    }

    // --- exceptions --------------------------------------------------------------

    fn swap_stacks(&mut self, was_process: bool) {
        if was_process != self.on_process_stack() {
            let now = self.get(SP);
            let other = self.other_sp;
            self.set(SP, other);
            self.other_sp = now;
        }
    }

    fn vector<S: System>(&mut self, sys: &mut S, pins: &mut dyn PinBus, n: u8) -> Result<()> {
        let at = self.nvic.vtor.wrapping_add(u32::from(n) * 4);
        let to = sys
            .read(at, Size::Word, self.cycles, pins)
            .map_err(|m| self.access_error(at, "vector table read of", m))?;
        if to & 1 == 0 || to == 0xFFFF_FFFF {
            return Err(self.fault(
                "UsageFault",
                &format!(
                    "{} has no handler: its vector at {at:#010x} is {to:#010x} (a handler \
                     address with bit 0 set is needed there)",
                    exception_name(n, sys.irq_names())
                ),
            ));
        }
        self.pc = to & !1;
        self.it = 0;
        self.exclusive = false;
        self.nvic.event = true;
        self.overlap = None;
        Ok(())
    }

    /// Enters exception `n`: eight registers go to the stack.
    fn enter<S: System>(&mut self, sys: &mut S, pins: &mut dyn PinBus, n: u8) -> Result<u32> {
        let process = self.on_process_stack();
        let sp = self.get(SP);
        let pad = self.nvic.ccr & nvic::STKALIGN != 0 && sp & 4 != 0;
        let frame = sp.wrapping_sub(0x20) & !if pad { 4 } else { 0 };
        let it = u32::from(self.it);
        let xpsr = self.flags
            | 1 << 24
            | (it & 3) << 25
            | (it >> 2) << 10
            | u32::from(pad) << 9
            | u32::from(self.ipsr);
        let words = [
            self.get(0),
            self.get(1),
            self.get(2),
            self.get(3),
            self.get(12),
            self.get(LR),
            self.pc,
            xpsr,
        ];
        for (k, w) in words.into_iter().enumerate() {
            let at = frame.wrapping_add(4 * k as u32);
            if sys.write(at, Size::Word, w, self.cycles, pins).is_err() {
                return Err(self.fault(
                    "BusFault",
                    &format!(
                        "no room on the stack to enter {}: SP is {sp:#010x}",
                        exception_name(n, sys.irq_names())
                    ),
                ));
            }
        }
        self.set(SP, frame);
        let ret = match (self.ipsr != 0, process) {
            (true, _) => 0xFFFF_FFF1,
            (false, false) => 0xFFFF_FFF9,
            (false, true) => 0xFFFF_FFFD,
        };
        self.ipsr = n;
        self.swap_stacks(process);
        self.set(LR, ret);
        self.nvic.activate(n);
        self.vector(sys, pins, n)?;
        Ok(ENTRY_CYCLES)
    }

    /// Returns from an exception; `code` is the EXC_RETURN value.
    fn leave<S: System>(&mut self, sys: &mut S, pins: &mut dyn PinBus, code: u32) -> Result<u32> {
        let from = self.ipsr;
        if !matches!(code & 0xF, 1 | 9 | 0xD) || code >> 4 != 0xFFF_FFFF {
            return Err(self.fault(
                "UsageFault",
                &format!("{code:#010x} is no valid exception return value"),
            ));
        }
        if !self.nvic.deactivate(from) {
            return Err(self.fault(
                "UsageFault",
                "exception return from an exception that is not active",
            ));
        }
        self.nvic.set_lines(sys.irq_lines());
        self.nvic.event = true;
        if let Some(next) = self.nvic.next() {
            // Tail-chaining: the stacked registers stay where they are.
            self.ipsr = next;
            self.set(LR, code);
            self.nvic.activate(next);
            self.vector(sys, pins, next)?;
            return Ok(TAIL_CYCLES);
        }
        let to_handler = code & 0xF == 1;
        let process = code & 0xF == 0xD;
        let sp = if process { self.other_sp } else { self.get(SP) };
        let mut w = [0u32; 8];
        for (k, w) in w.iter_mut().enumerate() {
            let at = sp.wrapping_add(4 * k as u32);
            *w = sys
                .read(at, Size::Word, self.cycles, pins)
                .map_err(|m| self.access_error(at, "exception return: read of", m))?;
        }
        let [r0, r1, r2, r3, r12, lr, pc, xpsr] = w;
        let back = (xpsr & 0xFF) as u8;
        if xpsr >> 24 & 1 == 0 || pc & 1 != 0 || (back != 0) != to_handler {
            return Err(self.fault(
                "UsageFault",
                &format!(
                    "the registers saved on the stack at {sp:#010x} are damaged (PC {pc:#010x}, \
                     xPSR {xpsr:#010x})"
                ),
            ));
        }
        let mut after = sp.wrapping_add(0x20);
        if self.nvic.ccr & nvic::STKALIGN != 0 && xpsr >> 9 & 1 != 0 {
            after |= 4;
        }
        for (n, v) in [(0, r0), (1, r1), (2, r2), (3, r3), (12, r12), (LR, lr)] {
            self.set(n, v);
        }
        if process {
            self.other_sp = after & !3;
        } else {
            self.set(SP, after);
        }
        // Handlers use the main stack; now the one the code names.
        self.ipsr = back;
        if !to_handler {
            self.spsel = process;
            self.swap_stacks(false);
        }
        self.pc = pc;
        self.flags = xpsr & (N | Z | C | V | Q);
        self.it = ((xpsr >> 25 & 3) | (xpsr >> 10 & 0x3F) << 2) as u8;
        self.exclusive = false;
        self.overlap = None;
        if !to_handler && self.nvic.scr & nvic::SLEEPONEXIT != 0 {
            self.go_to_sleep(Sleep::Interrupt)?;
        }
        Ok(RETURN_CYCLES)
    }

    fn go_to_sleep(&mut self, how: Sleep) -> Result<()> {
        if self.nvic.scr & nvic::SLEEPDEEP != 0 {
            return Err(VsmError::Unsupported(format!(
                "the stop and standby modes (SCB_SCR.SLEEPDEEP, at program address {:#010x})",
                self.pc
            )));
        }
        self.sleep = how;
        Ok(())
    }

    // --- running -------------------------------------------------------------------

    /// Adds cycles (also for a sleeping processor) and brings SysTick up to
    /// date.
    pub fn advance(&mut self, n: u64) {
        self.cycles = self.cycles.saturating_add(n);
        if self.cycles >= self.nvic.next_event() {
            self.nvic.advance(self.cycles);
        }
    }

    /// Whether an interrupt could still end the sleep.
    pub fn may_wake(&self) -> bool {
        self.sleep == Sleep::Event || self.nvic.may_wake()
    }

    /// Stops the program for something that went wrong in a peripheral, not
    /// in an instruction. The next [`Self::step`] tells.
    pub fn fail(&mut self, trap: Trap) {
        if self.fault_met.is_none() {
            self.fault_met = Some(self.access_error(self.pc, "at", trap));
        }
    }

    /// Runs one instruction, enters one exception, or sleeps one cycle.
    /// Returns the cycles it took. When the program asked for a reset, the
    /// chip finds out with [`Self::take_reset`].
    ///
    /// After an error the processor stays stopped, with the same error, until
    /// it is reset.
    pub fn step<S: System>(&mut self, sys: &mut S, pins: &mut dyn PinBus) -> Result<u32> {
        if let Some(e) = &self.fault_met {
            return Err(e.clone());
        }
        let result = self.advance_program(sys, pins);
        if let Err(e) = &result {
            self.fault_met = Some(e.clone());
        }
        result
    }

    fn advance_program<S: System>(&mut self, sys: &mut S, pins: &mut dyn PinBus) -> Result<u32> {
        let lines = sys.irq_lines();
        self.nvic.set_lines(lines);
        if sys.take_event() {
            self.nvic.event = true;
        }
        if self.nvic.check || self.sleep != Sleep::No {
            if self.sleep == Sleep::Event && self.nvic.event {
                self.nvic.event = false;
                self.sleep = Sleep::No;
            }
            if self.sleep != Sleep::No && self.nvic.wakes() {
                self.sleep = Sleep::No;
            }
            if self.sleep == Sleep::No
                && let Some(n) = self.nvic.next()
            {
                let cycles = self.enter(sys, pins, n)?;
                self.advance(u64::from(cycles));
                return Ok(cycles);
            }
            self.nvic.check = false;
            if self.sleep != Sleep::No {
                self.advance(1);
                return Ok(1);
            }
        }
        let op = sys
            .op(self.pc)
            .map_err(|m| self.access_error(self.pc, "instruction fetch from", m))?;
        let cycles = self.execute(sys, pins, &op)?;
        self.instructions += 1;
        self.advance(u64::from(cycles));
        Ok(cycles)
    }

    /// Cycles to refill the pipeline at `target`.
    fn refill<S: System>(sys: &S, target: u32, known: bool) -> u32 {
        let split = target & 2 != 0 && sys.op(target).is_ok_and(|o| o.is_wide());
        1 + u32::from(!known) + u32::from(split)
    }

    fn execute<S: System>(&mut self, sys: &mut S, pins: &mut dyn PinBus, op: &Op) -> Result<u32> {
        let len = op.len();
        let overlap = self.overlap.take();
        let in_it = self.it & 15 != 0;
        if in_it {
            let run = self.holds(self.it >> 4);
            // The IT block moves on before the instruction runs, so an
            // exception it causes returns to the right place.
            self.it = if self.it & 7 == 0 {
                0
            } else {
                self.it & 0xE0 | (self.it & 0x1F) << 1 & 0x1F
            };
            if !run {
                self.pc = self.pc.wrapping_add(len);
                return Ok(1);
            }
        }
        let quiet = in_it && !op.is_wide();
        let (mut cycles, flow) = self.run(sys, pins, op, quiet, overlap)?;
        match flow {
            Flow::Next => self.pc = self.pc.wrapping_add(len),
            Flow::Jump(to) => {
                self.pc = to & !1;
                self.overlap = None;
            }
            Flow::Interwork(to) => {
                self.overlap = None;
                if self.ipsr != 0 && to >> 28 == 0xF {
                    return self.leave(sys, pins, to);
                }
                if to & 1 == 0 {
                    return Err(self.fault(
                        "UsageFault",
                        &format!(
                            "a jump to {to:#010x}, an address without the Thumb bit (bit 0): the \
                             Cortex-M3 only runs Thumb code"
                        ),
                    ));
                }
                self.pc = to & !1;
            }
        }
        cycles += match flow {
            Flow::Next => 0,
            Flow::Jump(_) => Self::refill(sys, self.pc, !matches!(op.instr, Instr::Table { .. })),
            Flow::Interwork(_) => Self::refill(sys, self.pc, false),
        };
        Ok(cycles)
    }

    /// Carries out one instruction: its cycles without a refill, and where
    /// to go on. `quiet`: a 16-bit instruction inside an IT block, which
    /// leaves the flags alone.
    fn run<S: System>(
        &mut self,
        sys: &mut S,
        pins: &mut dyn PinBus,
        op: &Op,
        quiet: bool,
        overlap: Option<u8>,
    ) -> Result<(u32, Flow)> {
        let next = self.pc.wrapping_add(op.len());
        match op.instr {
            Instr::Dp {
                op: d,
                s,
                rd,
                rn,
                op2,
            } => {
                let a = self.read_reg(rn);
                let s = s && !quiet;
                let logic = |b: u32| match d {
                    Dp::And => a & b,
                    Dp::Bic => a & !b,
                    Dp::Orr => a | b,
                    Dp::Orn => a | !b,
                    _ => a ^ b,
                };
                let v = match d {
                    Dp::And | Dp::Bic | Dp::Orr | Dp::Orn | Dp::Eor => {
                        if s {
                            let (b, c) = self.operand_c(op2);
                            let v = logic(b);
                            self.set_nzc(v, c);
                            v
                        } else {
                            logic(self.operand(op2))
                        }
                    }
                    Dp::Add | Dp::Adc | Dp::Sub | Dp::Sbc | Dp::Rsb => {
                        let b = self.operand(op2);
                        let (v, c, o) = match d {
                            Dp::Add => add_with_carry(a, b, false),
                            Dp::Adc => add_with_carry(a, b, self.carry()),
                            Dp::Sub => add_with_carry(a, !b, true),
                            Dp::Sbc => add_with_carry(a, !b, self.carry()),
                            _ => add_with_carry(!a, b, true),
                        };
                        if s {
                            self.set_nzcv(v, c, o);
                        }
                        v
                    }
                };
                if rd == PC {
                    return Ok((1, Flow::Jump(v)));
                }
                self.set(rd, v);
                Ok((1, Flow::Next))
            }
            Instr::Mov { s, rd, op2 } => {
                let v = if s && !quiet {
                    let (v, c) = self.operand_c(op2);
                    self.set_nzc(v, c);
                    v
                } else {
                    self.operand(op2)
                };
                if rd == PC {
                    return Ok((1, Flow::Jump(v)));
                }
                self.set(rd, v);
                Ok((1, Flow::Next))
            }
            Instr::Mvn { s, rd, op2 } => {
                let (v, c) = self.operand_c(op2);
                if s && !quiet {
                    self.set_nzc(!v, c);
                }
                self.set(rd, !v);
                Ok((1, Flow::Next))
            }
            Instr::Cmp { op: c, rn, op2 } => {
                let a = self.read_reg(rn);
                match c {
                    CmpOp::Tst | CmpOp::Teq => {
                        let (b, carry) = self.operand_c(op2);
                        let v = if c == CmpOp::Tst { a & b } else { a ^ b };
                        self.set_nzc(v, carry);
                    }
                    CmpOp::Cmp | CmpOp::Cmn => {
                        let b = self.operand(op2);
                        let (v, carry, o) = if c == CmpOp::Cmp {
                            add_with_carry(a, !b, true)
                        } else {
                            add_with_carry(a, b, false)
                        };
                        self.set_nzcv(v, carry, o);
                    }
                }
                Ok((1, Flow::Next))
            }
            Instr::ShiftReg {
                op: sh,
                s,
                rd,
                rn,
                rm,
            } => {
                let n = self.get(rm) & 0xFF;
                let (v, c) = shift_c(self.get(rn), sh, n, self.carry());
                if s && !quiet {
                    self.set_nzc(v, c);
                }
                self.set(rd, v);
                Ok((1, Flow::Next))
            }
            Instr::AddWide { sub, rd, rn, imm } => {
                let a = if rn == PC {
                    self.read_reg(PC) & !3
                } else {
                    self.get(rn)
                };
                let b = u32::from(imm);
                self.set(
                    rd,
                    if sub {
                        a.wrapping_sub(b)
                    } else {
                        a.wrapping_add(b)
                    },
                );
                Ok((1, Flow::Next))
            }
            Instr::MovW { rd, imm } => {
                self.set(rd, u32::from(imm));
                Ok((1, Flow::Next))
            }
            Instr::MovT { rd, imm } => {
                self.set(rd, self.get(rd) & 0xFFFF | u32::from(imm) << 16);
                Ok((1, Flow::Next))
            }
            Instr::Bfi { rd, rn, lsb, width } => {
                let mask = u32::MAX.checked_shr(32 - u32::from(width)).unwrap_or(0) << lsb;
                let v = if rn == PC { 0 } else { self.get(rn) << lsb };
                self.set(rd, self.get(rd) & !mask | v & mask);
                Ok((1, Flow::Next))
            }
            Instr::Bfx {
                signed,
                rd,
                rn,
                lsb,
                width,
            } => {
                let up = self.get(rn) << (32 - u32::from(lsb) - u32::from(width));
                let k = 32 - u32::from(width);
                self.set(
                    rd,
                    if signed {
                        (up as i32 >> k) as u32
                    } else {
                        up >> k
                    },
                );
                Ok((1, Flow::Next))
            }
            Instr::Sat {
                signed,
                rd,
                bits,
                rn,
                asr,
                amount,
            } => {
                let sh = if asr { Shift::Asr } else { Shift::Lsl };
                let v = i64::from(shift_c(self.get(rn), sh, u32::from(amount), false).0 as i32);
                let (lo, hi) = if signed {
                    let h = 1i64 << (bits.max(1) - 1);
                    (-h, h - 1)
                } else {
                    (0, (1i64 << bits) - 1)
                };
                let r = v.clamp(lo, hi);
                if r != v {
                    self.flags |= Q;
                }
                self.set(rd, r as u32);
                Ok((1, Flow::Next))
            }
            Instr::Un { op: u, rd, rm } => {
                let v = self.get(rm);
                self.set(
                    rd,
                    match u {
                        UnOp::Clz => v.leading_zeros(),
                        UnOp::Rbit => v.reverse_bits(),
                        UnOp::Rev => v.swap_bytes(),
                        UnOp::Rev16 => v.swap_bytes().rotate_right(16),
                        UnOp::Revsh => i32::from((v as u16).swap_bytes() as i16) as u32,
                    },
                );
                Ok((1, Flow::Next))
            }
            Instr::Ext { op: e, rd, rm, rot } => {
                let v = self.get(rm).rotate_right(u32::from(rot));
                self.set(
                    rd,
                    match e {
                        Extend::Sxtb => i32::from(v as i8) as u32,
                        Extend::Sxth => i32::from(v as i16) as u32,
                        Extend::Uxtb => v & 0xFF,
                        Extend::Uxth => v & 0xFFFF,
                    },
                );
                Ok((1, Flow::Next))
            }
            Instr::Mul { s, rd, rn, rm } => {
                let v = self.get(rn).wrapping_mul(self.get(rm));
                if s && !quiet {
                    self.set_nz(v);
                }
                self.set(rd, v);
                Ok((1, Flow::Next))
            }
            Instr::Mla {
                sub,
                rd,
                rn,
                rm,
                ra,
            } => {
                let p = self.get(rn).wrapping_mul(self.get(rm));
                let a = self.get(ra);
                self.set(
                    rd,
                    if sub {
                        a.wrapping_sub(p)
                    } else {
                        a.wrapping_add(p)
                    },
                );
                Ok((2, Flow::Next))
            }
            Instr::Long {
                op: l,
                lo,
                hi,
                rn,
                rm,
            } => {
                let (a, b) = (self.get(rn), self.get(rm));
                let signed = matches!(l, LongOp::Smull | LongOp::Smlal);
                let (p, small) = if signed {
                    let (x, y) = (a as i32, b as i32);
                    let fits = |v: i32| i16::try_from(v).is_ok();
                    ((i64::from(x) * i64::from(y)) as u64, fits(x) && fits(y))
                } else {
                    (u64::from(a) * u64::from(b), a >> 16 == 0 && b >> 16 == 0)
                };
                let sum = matches!(l, LongOp::Smlal | LongOp::Umlal);
                let v = if sum {
                    p.wrapping_add(u64::from(self.get(hi)) << 32 | u64::from(self.get(lo)))
                } else {
                    p
                };
                self.set(lo, v as u32);
                self.set(hi, (v >> 32) as u32);
                Ok((if small { 3 } else { 5 } + u32::from(sum), Flow::Next))
            }
            Instr::Div { signed, rd, rn, rm } => {
                let (a, b) = (self.get(rn), self.get(rm));
                if b == 0 && self.nvic.ccr & nvic::DIV_0_TRP != 0 {
                    return Err(self.fault("UsageFault", "division by zero"));
                }
                let v = if signed {
                    (a as i32)
                        .checked_div(b as i32)
                        .map_or(if b == 0 { 0 } else { a }, |q| q as u32)
                } else {
                    a.checked_div(b).unwrap_or(0)
                };
                let size = if signed { (v as i32).unsigned_abs() } else { v };
                self.set(rd, v);
                let bits = 32 - size.leading_zeros();
                Ok((2 + (bits * 10).div_ceil(32), Flow::Next))
            }
            Instr::Mem {
                load,
                size,
                signed,
                user,
                rt,
                rn,
                addr,
            } => self.transfer(sys, pins, (load, size, signed, user), rt, rn, addr, overlap),
            Instr::Dual {
                load,
                rt,
                rt2,
                rn,
                offset,
                add,
                index,
            } => {
                let (at, back) = self.address(rn, Addr::Imm { offset, add, index });
                self.align(at, Size::Word)?;
                let at2 = at.wrapping_add(4);
                if load {
                    let a = self.load(sys, pins, at, Size::Word, false)?;
                    let b = self.load(sys, pins, at2, Size::Word, false)?;
                    self.set(rt, a);
                    self.set(rt2, b);
                } else {
                    let (a, b) = (self.get(rt), self.get(rt2));
                    self.store(sys, pins, at, Size::Word, a, false)?;
                    self.store(sys, pins, at2, Size::Word, b, false)?;
                }
                if let Some(v) = back {
                    self.set(rn, v);
                }
                Ok((3, Flow::Next))
            }
            Instr::LoadEx {
                size,
                rt,
                rn,
                offset,
            } => {
                let at = self.get(rn).wrapping_add(u32::from(offset));
                self.align(at, size)?;
                let v = self.load(sys, pins, at, size, false)?;
                self.set(rt, v);
                self.exclusive = true;
                Ok((2, Flow::Next))
            }
            Instr::StoreEx {
                size,
                rd,
                rt,
                rn,
                offset,
            } => {
                let at = self.get(rn).wrapping_add(u32::from(offset));
                self.align(at, size)?;
                let ok = std::mem::take(&mut self.exclusive);
                if ok {
                    let v = self.get(rt);
                    self.store(sys, pins, at, size, v, false)?;
                }
                self.set(rd, u32::from(!ok));
                Ok((2, Flow::Next))
            }
            Instr::Clrex => {
                self.exclusive = false;
                Ok((1, Flow::Next))
            }
            Instr::Preload { .. } => Ok((1, Flow::Next)),
            Instr::Block {
                load,
                before,
                wback,
                rn,
                list,
            } => self.block(sys, pins, load, before, wback, rn, list),
            Instr::B { cond, offset } => {
                if cond != AL && !self.holds(cond) {
                    return Ok((1, Flow::Next));
                }
                Ok((1, Flow::Jump(self.read_reg(PC).wrapping_add(offset as u32))))
            }
            Instr::Bl { offset } => {
                let to = self.read_reg(PC).wrapping_add(offset as u32);
                self.set(LR, next | 1);
                Ok((1, Flow::Jump(to)))
            }
            Instr::Bx { rm } => Ok((1, Flow::Interwork(self.read_reg(rm)))),
            Instr::Blx { rm } => {
                let to = self.get(rm);
                self.set(LR, next | 1);
                Ok((1, Flow::Interwork(to)))
            }
            Instr::Cbz {
                nonzero,
                rn,
                offset,
            } => {
                if (self.get(rn) != 0) == nonzero {
                    let to = self.read_reg(PC).wrapping_add(u32::from(offset));
                    return Ok((1, Flow::Jump(to)));
                }
                Ok((1, Flow::Next))
            }
            Instr::Table { half, rn, rm } => {
                let base = self.read_reg(rn);
                let k = self.get(rm);
                let (at, size) = if half {
                    (base.wrapping_add(k << 1), Size::Half)
                } else {
                    (base.wrapping_add(k), Size::Byte)
                };
                let n = self.load(sys, pins, at, size, false)?;
                Ok((
                    2,
                    Flow::Jump(self.read_reg(PC).wrapping_add(n.wrapping_mul(2))),
                ))
            }
            Instr::It { cond, mask } => {
                self.it = cond << 4 | mask;
                Ok((1, Flow::Next))
            }
            Instr::Hint(h) => {
                match h {
                    Hint::Wfi => self.go_to_sleep(Sleep::Interrupt)?,
                    Hint::Wfe => {
                        if !std::mem::take(&mut self.nvic.event) {
                            self.go_to_sleep(Sleep::Event)?;
                        }
                    }
                    Hint::Sev => self.nvic.event = true,
                    Hint::Nop | Hint::Yield | Hint::Dbg(_) => {}
                }
                Ok((1, Flow::Next))
            }
            Instr::Cps { disable, i, f } => {
                if !self.is_unprivileged() {
                    if i {
                        self.nvic.primask = disable;
                    }
                    if f {
                        self.nvic.faultmask = disable;
                    }
                    self.nvic.check = true;
                }
                Ok((1, Flow::Next))
            }
            Instr::Mrs { rd, sysm } => {
                let v = self.special(sysm);
                self.set(rd, v);
                Ok((1, Flow::Next))
            }
            Instr::Msr { sysm, rn } => {
                self.set_special(sysm, self.get(rn));
                Ok((2, Flow::Next))
            }
            Instr::Barrier { op: b, .. } => Ok((if b == Barrier::Isb { 3 } else { 1 }, Flow::Next)),
            Instr::Svc(_) => {
                // The call is taken at once, or it is a hard fault.
                self.nvic.set_pending(SVCALL);
                if !self.nvic.can_take(SVCALL) {
                    return Err(self.fault(
                        "HardFault",
                        "SVC while its priority is masked: interrupts are off, or a handler as \
                         urgent is running",
                    ));
                }
                Ok((1, Flow::Next))
            }
            Instr::Bkpt(_) => {
                self.stopped = true;
                Ok((1, Flow::Next))
            }
            Instr::Udf(n) => Err(self.fault(
                "UsageFault",
                &format!("the permanently undefined instruction udf #{n}"),
            )),
        }
    }

    /// The address of a load or store, and the base register afterwards.
    fn address(&self, rn: u8, a: Addr) -> (u32, Option<u32>) {
        let base = if rn == PC {
            self.read_reg(PC) & !3
        } else {
            self.get(rn)
        };
        match a {
            Addr::Reg { rm, shift } => (base.wrapping_add(self.get(rm) << shift), None),
            Addr::Imm { offset, add, index } => {
                let off = u32::from(offset);
                let moved = if add {
                    base.wrapping_add(off)
                } else {
                    base.wrapping_sub(off)
                };
                match index {
                    Index::Offset => (moved, None),
                    Index::Pre => (moved, Some(moved)),
                    Index::Post => (base, Some(moved)),
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn transfer<S: System>(
        &mut self,
        sys: &mut S,
        pins: &mut dyn PinBus,
        (load, size, signed, user): (bool, Size, bool, bool),
        rt: u8,
        rn: u8,
        addr: Addr,
        overlap: Option<u8>,
    ) -> Result<(u32, Flow)> {
        let (at, back) = self.address(rn, addr);
        // The address phase overlaps the access before it, unless it waits
        // for that load's result.
        let index = match addr {
            Addr::Reg { rm, .. } => rm,
            Addr::Imm { .. } => rn,
        };
        let overlaps = overlap.is_some_and(|r| r != rn && r != index);
        let unaligned = match size {
            Size::Byte => 0,
            Size::Half => at & 1,
            Size::Word => u32::from(at & 3 != 0),
        };
        if load {
            let v = self.load(sys, pins, at, size, user)?;
            if let Some(v) = back {
                self.set(rn, v);
            }
            let v = match (size, signed) {
                (Size::Byte, true) => i32::from(v as i8) as u32,
                (Size::Half, true) => i32::from(v as i16) as u32,
                _ => v,
            };
            if rt == PC {
                if at & 3 != 0 {
                    self.align(at, Size::Word)?;
                }
                return Ok((2, Flow::Interwork(v)));
            }
            self.set(rt, v);
            self.overlap = Some(rt);
            return Ok((if overlaps { 1 } else { 2 } + unaligned, Flow::Next));
        }
        let v = self.get(rt);
        self.store(sys, pins, at, size, v, user)?;
        if let Some(v) = back {
            self.set(rn, v);
        }
        self.overlap = Some(16);
        let quick = overlaps || matches!(addr, Addr::Imm { .. });
        Ok((if quick { 1 } else { 2 } + unaligned, Flow::Next))
    }

    #[allow(clippy::too_many_arguments)]
    fn block<S: System>(
        &mut self,
        sys: &mut S,
        pins: &mut dyn PinBus,
        load: bool,
        before: bool,
        wback: bool,
        rn: u8,
        list: u16,
    ) -> Result<(u32, Flow)> {
        let n = list.count_ones();
        let base = self.get(rn);
        let start = if before {
            base.wrapping_sub(4 * n)
        } else {
            base
        };
        let after = if before {
            start
        } else {
            base.wrapping_add(4 * n)
        };
        self.align(start, Size::Word)?;
        let mut at = start;
        let mut to = None;
        for r in (0..16u8).filter(|r| list >> r & 1 != 0) {
            if load {
                let v = self.load(sys, pins, at, Size::Word, false)?;
                if r == PC {
                    to = Some(v);
                } else {
                    self.set(r, v);
                }
            } else {
                let v = self.get(r);
                self.store(sys, pins, at, Size::Word, v, false)?;
            }
            at = at.wrapping_add(4);
        }
        if wback {
            self.set(rn, after);
        }
        Ok((1 + n, to.map_or(Flow::Next, Flow::Interwork)))
    }

    /// Reads a special register (MRS).
    fn special(&mut self, sysm: u8) -> u32 {
        match sysm {
            0..=7 => {
                // IPSR for the odd numbers, APSR below 4; EPSR reads 0.
                let mut v = 0;
                if sysm & 1 != 0 {
                    v |= u32::from(self.ipsr);
                }
                if sysm & 4 == 0 {
                    v |= self.flags;
                }
                v
            }
            8 | 9 if self.is_unprivileged() => 0,
            8 => self.stack_pointers().0,
            9 => self.stack_pointers().1,
            20 => u32::from(self.npriv) | u32::from(self.spsel && self.ipsr == 0) << 1,
            _ if self.is_unprivileged() => 0,
            16 => u32::from(self.nvic.primask),
            17 | 18 => u32::from(self.nvic.basepri),
            19 => u32::from(self.nvic.faultmask),
            _ => 0,
        }
    }

    /// Writes a special register (MSR).
    fn set_special(&mut self, sysm: u8, v: u32) {
        if sysm < 4 {
            self.flags = v & (N | Z | C | V | Q);
            return;
        }
        if sysm < 8 || self.is_unprivileged() {
            return;
        }
        self.nvic.check = true;
        match sysm {
            8 if self.on_process_stack() => self.other_sp = v & !3,
            8 => self.set(SP, v),
            9 if self.on_process_stack() => self.set(SP, v),
            9 => self.other_sp = v & !3,
            16 => self.nvic.primask = v & 1 != 0,
            17 => self.nvic.basepri = v as u8 & 0xF0,
            18 => {
                let v = v as u8 & 0xF0;
                if v != 0 && (v < self.nvic.basepri || self.nvic.basepri == 0) {
                    self.nvic.basepri = v;
                }
            }
            19 => {
                if self.ipsr != nvic::NMI && self.ipsr != HARD_FAULT {
                    self.nvic.faultmask = v & 1 != 0;
                }
            }
            20 => {
                self.npriv = v & 1 != 0;
                if self.ipsr == 0 {
                    let was = self.on_process_stack();
                    self.spsel = v & 2 != 0;
                    self.swap_stacks(was);
                }
            }
            _ => {}
        }
    }

    /// Whether the program asked for a reset since the last call; the chip
    /// carries it out with [`Self::reset`].
    pub fn take_reset(&mut self) -> bool {
        let wanted = std::mem::take(&mut self.reset_wanted);
        self.resets += u64::from(wanted);
        wanted
    }
}

/// The name of an exception. Interrupt requests are called by their names in
/// `irqs`.
pub fn exception_name(n: u8, irqs: &[&str]) -> String {
    match n {
        0 => "thread mode".into(),
        1 => "Reset".into(),
        2 => "NMI".into(),
        3 => "HardFault".into(),
        4 => "MemManage".into(),
        5 => "BusFault".into(),
        6 => "UsageFault".into(),
        11 => "SVCall".into(),
        12 => "DebugMonitor".into(),
        14 => "PendSV".into(),
        15 => "SysTick".into(),
        16.. => match irqs.get(usize::from(n - 16)) {
            Some(name) => format!("{name} (IRQ {})", n - 16),
            None => format!("IRQ {}", n - 16),
        },
        _ => format!("exception {n}"),
    }
}
