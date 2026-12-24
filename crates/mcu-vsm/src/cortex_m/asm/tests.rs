use super::*;
use crate::hex::parse_intel_hex_at;
use crate::stm32f1::io;

const TARGET: Target = io::TARGET;

fn asm(src: &str) -> Program {
    assemble(src, &TARGET).unwrap_or_else(|e| panic!("{e:?}"))
}

fn halves(src: &str) -> Vec<u16> {
    asm(src)
        .image
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect()
}

/// The first error of a program that does not assemble.
fn error(src: &str) -> String {
    match assemble(src, &TARGET) {
        Ok(p) => panic!("{src:?} assembles to {:x?}", p.image),
        Err(e) => e[0].to_string(),
    }
}

/// Lines of the disassembly, and a check that they assemble back.
fn listing(image: &[u8]) -> Vec<String> {
    let lines = disassemble(image, 0x0800_0000);
    let text = lines
        .iter()
        .map(|l| l.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(asm(&text).image, image, "{text}");
    lines.into_iter().map(|l| l.text).collect()
}

#[test]
fn matches_llvm_byte_for_byte() {
    let want = parse_intel_hex_at(include_str!("../testdata/syntax.hex"), 0x0800_0000).unwrap();
    let src = include_str!("../testdata/syntax.s");
    let p = asm(src);
    assert!(p.listing.len() > 270);
    for l in &p.listing {
        let at = (l.address - 0x0800_0000) as usize;
        assert_eq!(
            l.bytes,
            want[at..at + l.bytes.len()],
            "line {}: {}",
            l.line,
            src.lines().nth(l.line - 1).unwrap()
        );
    }
    assert_eq!(p.image.len(), want.len());
    listing(&want);
}

#[test]
fn literal_pools_hold_what_no_mov_can() {
    // MOV, MVN, MOVW, then a literal; equal literals share a word.
    let p = asm(
        "ldr r0, =5\nldr r1, =0xFFFFFFFE\nldr r2, =0x1234\nldr r3, =0x12345678\n\
         ldr r4, =0x12345678\nldr r5, =here\nb .\nhere: nop",
    );
    let lines = disassemble(&p.image, 0x0800_0000);
    let text: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(
        text,
        [
            "mov r0, #5",
            "mvn r1, #1",
            "movw r2, #0x1234",
            "ldr r3, 0x08000018",
            "ldr r4, 0x08000018",
            "ldr r5, 0x0800001c",
            "b 0x08000012",
            "nop",
            "nop",
            ".word 0x12345678",
            ".word 0x08000014",
        ]
    );
    // A local label counts from where the instruction stands.
    let p = asm("1: nop\nldr r0, =1b\nldr r1, =1f\nb .\n1: nop\n.ltorg");
    assert_eq!(p.image[12..], [0, 0, 0, 8, 8, 0, 0, 8]);
    let far = format!("ldr r0, =0x12345678\n{}", ".space 4096\n");
    assert!(error(&far).contains(".ltorg"), "{}", error(&far));
    asm(&format!(
        "ldr r0, =0x12345678\nb .\n.ltorg\n{}",
        ".space 4096\n"
    ));
}

#[test]
fn functions_carry_the_thumb_bit_in_words_only() {
    let p = asm(".word 0x20005000, main\n.thumb_func\nmain: bl main\nldr r0, =main\nadr r1, main");
    assert_eq!(p.image[4..8], [9, 0, 0, 8]);
    assert_eq!(p.labels["main"], 0x0800_0008);
    // BL to itself, and the literal with bit 0 set.
    assert_eq!(p.image[8..12], [0xFF, 0xF7, 0xFE, 0xFF]);
    assert_eq!(p.image[20..24], [9, 0, 0, 8]);
    let q = asm(".type main, %function\n.word 0, main\nmain: nop");
    assert_eq!(q.image[4..8], [9, 0, 0, 8]);
}

#[test]
fn branches_grow_with_the_distance() {
    // B reaches -2048..2046 in 16 bits, the conditional one -256..254.
    for (n, len) in [(2048, 2), (2050, 4)] {
        let p = asm(&format!("b far\n.space {n}\nfar: nop"));
        assert_eq!(p.labels["far"] - 0x0800_0000, n + len, "{n}");
    }
    for (n, len) in [(256, 2), (258, 4)] {
        let p = asm(&format!("beq far\n.space {n}\nfar: nop"));
        assert_eq!(p.labels["far"] - 0x0800_0000, n + len, "{n}");
    }
    // One that grows pushes the next out of reach.
    let p = asm("beq a\nbeq b\n.space 254\na: .space 4\nb: nop");
    assert_eq!(p.image.len(), 4 + 4 + 258 + 2);
    assert!(error("cbz r0, far\n.space 130\nfar: nop").contains("126 bytes"));
    assert!(error("cbz r0, .").contains("forwards"));
    assert!(error("b.n far\n.space 3000\nfar: nop").contains("no 16-bit form"));
}

#[test]
fn it_blocks_are_checked() {
    assert_eq!(
        halves(
            "ite eq\nmoveq r0, #1\nmovne r0, #2\nitet lt\naddlt r1, #1\naddge r1, #2\nsublt r1, #3"
        ),
        [0xBF0C, 0x2001, 0x2002, 0xBFB6, 0x3101, 0x3102, 0x3903]
    );
    for (src, want) in [
        ("moveq r0, #1", "needs an IT block: put `it eq`"),
        ("it eq\nmovne r0, #1", "asks for `eq`"),
        ("it eq\nmov r0, #1", "asks for `eq`"),
        ("itt eq\nbeq .\nmoveq r0, #1", "last instruction"),
        ("it eq\ncbzeq r0, .+4", "cannot stand"),
        ("it eq", "ends inside"),
        ("it eq\n.word 1", "followed by its instructions"),
        ("it eq\nit ne", "inside an IT block"),
        ("ite al\nmoval r0, #1\nmov r0, #1", "no else"),
        ("it", "expected a condition"),
    ] {
        assert!(error(src).contains(want), "{src:?}: {}", error(src));
    }
}

#[test]
fn tells_what_is_wrong_with_a_line() {
    for (src, want) in [
        (
            "mov r0, #0x12345678",
            "line 1: the constant 0x12345678 does not fit",
        ),
        ("\n frob r0", "line 2: unknown instruction `frob`"),
        ("nop ; set the pin", "comments start with @"),
        ("# comment", "comments start with @"),
        ("mov r16, #1", "expected a register, not `r16`"),
        ("add r0", "takes 2 to 4 operands, not 1"),
        ("add r0, r1, r2, r3", "expected a shift"),
        ("ldr r0, [r1, #5000]", "out of range"),
        ("ldr r0, [r1, #300]!", "out of range"),
        ("ldr r0, [r1, r2, lsl #4]", "lsl #0 to #3"),
        ("ldr r0, [r1, -r2]", "only be added"),
        ("str r0, table\ntable: .word 0", "relative to pc"),
        ("lsls r0, r1, #32", "out of range"),
        ("ubfx r0, r1, #20, #20", "past bit 31"),
        ("push r0", "expected registers"),
        ("push {r3-r1}", "backwards"),
        ("pop {r1, r1}", "twice"),
        ("b nowhere", "unknown name `nowhere`"),
        ("b 1f", "no local label `1:` after"),
        ("b 1b\n1:", "no local label `1:` before"),
        ("a: nop\na: nop", "defined twice"),
        ("sp: nop", "register or built-in"),
        ("GPIOA_ODR: nop", "register or built-in"),
        (".byte 1\nnop", "odd address"),
        (".org 8\n.org 4", "goes back"),
        (".word 0x100000000", "does not fit"),
        (".space 70000", "out of range"),
        (".space 65535\n.space 2", "does not fit in the 64 KiB flash"),
        (".bss\n.space 20481", "does not fit in the 20 KiB SRAM"),
        (".bss\nnop", ".text"),
        (".bss\n.word 1", ".bss"),
        (".data", "not yet supported"),
        (".arm", "only Thumb"),
        (".macro x", "not yet supported"),
        (".frob", "unknown directive"),
        ("vadd.f32 s0, s1, s2", "unknown instruction"),
        ("msr nothing, r0", "unknown special register"),
        ("blx main\nmain: nop", "call a label with `bl`"),
        ("tbh [r0, r1]", "lsl #1"),
        ("dsb #16", "out of range"),
        ("ldrd r0, r1, [r2, #3]", "does not take these operands"),
        ("/* never closed", "never closed"),
        (".ascii hello", "double quotes"),
        (".equ a, b\n.equ b, a + 4\n.word a", "do"),
    ] {
        assert!(error(src).contains(want), "{src:?}: {}", error(src));
    }
}

#[test]
fn symbols_and_sections() {
    let p = asm(
        ".equ LED, 13\nPERIOD = 100 * 2\n.bss\ncount: .space 4\n.balign 8\nbuffer: .space 16\nend_:\n\
         .text\n movs r0, #PERIOD\n ldr r1, =count\n ldr r2, =RCC_APB2ENR\n\
         .align\n .word buffer, end_ - buffer, 1 << LED, GPIOC_BASE",
    );
    assert_eq!(p.labels["count"], 0x2000_0000);
    assert_eq!(p.labels["buffer"], 0x2000_0008);
    assert_eq!(p.image[..2], [200, 0x20]);
    let words: Vec<u32> = p.image[p.image.len() - 4 * 5..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect();
    // RCC_APB2ENR fits no MOV; the address of `count` does not count as a
    // constant, so it is a literal as well.
    assert_eq!(words[1..], [0x2000, 0x4001_1000, 0x2000_0000, 0x4002_1018]);
}

#[test]
fn hostile_sources_end_in_errors() {
    let deep = format!(".word {}1{}", "(".repeat(100_000), ")".repeat(100_000));
    assert!(error(&deep).contains("nest"), "{}", error(&deep));
    let minus = format!(".word {}1", "-".repeat(100_000));
    assert!(error(&minus).contains("nest"));
    assert!(error(&"a".repeat(MAX_SOURCE + 1)).contains("larger"));
    let many = assemble(&"frob\n".repeat(1000), &TARGET).unwrap_err();
    assert_eq!(many.len(), 50);
    let many = assemble(&"b x\n".repeat(1000), &TARGET).unwrap_err();
    assert_eq!(many.len(), 50);
    for src in [
        ":",
        "[",
        "]",
        "{",
        "ldr r0,",
        "ldr r0,=",
        "ldr r0,[",
        "ldr r0,[]",
        "ldr r0,[r1],",
        "'",
        "\"",
        "mov r0,#",
        "é: nop",
        "mov é, #1",
        "b é",
        ".word 'é'",
        "push {",
        "push {}",
        "push {r0-}",
        "itttt eq",
        "ite",
        ".",
        ". = 5",
        "=5",
        "x=",
        ".equ",
        ".set x",
        ".align 99",
        ".balign 3",
        ".p2align -1",
        "1:",
        "99999999999:",
        "b 99999999999b",
        ".word 1 << 64",
        ".word 1 / 0",
        ".word 1 % 0",
        ".space -1",
        ".org -1",
        "mov r0, #:lower16:",
        "ldr.n r0, =x",
        ".type",
        ".type ,",
        "@",
        "//",
        ";;;",
        "lsl r0, r1, lsl",
        "add r0, r1, é #1",
        "ldmia r0!!, {r1}",
        "ldr r0, [r1, r2, lsl]",
        "add r0, r1, #9223372036854775807",
        ".word 9223372036854775807 + 1",
        ".word -9223372036854775807 - 2",
        ".word (-9223372036854775807 - 1) / -1",
    ] {
        let _ = assemble(src, &TARGET);
    }
}

#[test]
fn vector_tables_and_data_show_as_words() {
    let p = asm(".word 0x20005000, main+1, 0, main+1\nmain: ldrb r0, [r1]\n\
         ldr r2, =0xE000E010\nb .");
    assert_eq!(
        listing(&p.image),
        [
            ".word 0x20005000",
            ".word 0x08000011",
            ".word 0x00000000",
            ".word 0x08000011",
            "ldrb r0, [r1]",
            "ldr r2, 0x08000018",
            "b 0x08000014",
            "nop",
            ".word 0xe000e010",
        ]
    );
    // An IT block shows its conditions; a broken one is data.
    assert_eq!(
        listing(&[0x0C, 0xBF, 1, 0x20, 2, 0x20]),
        ["ite eq", "moveq r0, #1", "movne r0, #2"]
    );
    assert_eq!(listing(&[0x0C, 0xBF, 1, 0x20])[0], ".hword 0xbf0c");
    assert_eq!(listing(&[0x00, 0xF0, 7]), [".hword 0xf000", ".byte 0x07"]);
    assert!(disassemble(&[], 0x0800_0000).is_empty());
}

#[test]
fn any_bytes_disassemble_and_assemble_back() {
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    for round in 0..4 {
        let mut image = Vec::new();
        while image.len() < 40_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let [a, b, c, d, ..] = x.to_le_bytes();
            match round {
                0 => image.extend([a, b]),
                // 32-bit instructions, and IT blocks.
                1 => image.extend([a, b | 0xE8, c, d & 0x7F]),
                2 => image.extend([a, 0xBF, c, d]),
                _ => image.extend([a, b % 0xE8]),
            }
        }
        listing(&image);
    }
}
