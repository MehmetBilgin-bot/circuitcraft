//! `work` on the simulated chip: results go to the start of the SRAM, then
//! a breakpoint ends the run.
#![no_std]
#![no_main]

include!("work.rs");

core::arch::global_asm!(
    ".section .vectors, \"a\"",
    ".word 0x20005000, start",
    ".text",
    ".global start",
    ".thumb_func",
    "start:",
    "ldr r0, =0x20000000",
    "bl run",
    "bkpt #0",
    "b .",
);

#[unsafe(no_mangle)]
extern "C" fn run(out: &mut [u32; WORDS]) {
    work(out);
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        unsafe { core::arch::asm!("udf #1") }
    }
}
