@ Every kind of statement the assembler takes, in forms LLVM reads the same
@ way. scripts/cortexm-crosscheck/assembler.py makes syntax.hex from it.
.syntax unified
.cpu cortex-m3
.thumb
.text
.equ COUNT, 12
.equ MASK, 1 << 7 | 3
start:
  mov r0, #5
  movs r0, #5
  mov r1, #0x1234
  mov r1, #0xFFFFFF00
  mov r3, #COUNT * 4 + 2
  mvn r3, #0
  mvn r4, #0xFFFFFF00
  movw r5, #0xBEEF
  movt r5, #0xDEAD
  movw r6, #:lower16:0x40021018
  movt r6, #:upper16:0x40021018
  mov r8, r1
  movs r1, r2
  mov r1, r2, lsl #3
  movs r1, r2, lsr #32
  movs r1, r2, lsl r1
  mov r1, r2, asr r3
  mov sp, r3
  mov pc, lr
  rrx r1, r2
  rrxs r9, r9
  add r0, r0, #1
  adds r0, r0, #1
  adds r0, #1
  adds r0, r1, #7
  adds r0, r1, #8
  adds r0, #255
  adds r0, #256
  add r0, r1, #4095
  add r0, r1, #4096
  add r0, #-1
  adds r0, r1, #-3
  sub r0, r1, #-4
  subs r3, #-200
  add r0, sp, #16
  add r0, sp, #1021
  add sp, #508
  add sp, sp, #512
  sub sp, #24
  sub sp, sp, #4
  add r0, r1
  add r8, r1
  adds r0, r1
  adds r0, r1, r2
  add r0, r1, r2
  add r0, r1, r2, lsl #2
  adds r0, r1, r9
  add r0, sp, r0
  add sp, r5
  addw r1, r2, #1
  subw r1, r2, #4095
  sub r0, r1, #0x80000000
  adcs r0, r1
  adc r0, r1, #0xFFFFFFFE
  sbcs r0, r0, r1
  rsbs r0, r1, #0
  rsb r0, r1, #10
  negs r2, r3
  ands r0, r1
  ands r0, r0, r1
  ands r0, r1, r0
  and r0, r1, #0xFFFFFF00
  and r0, #MASK
  bics r0, r1
  bic r0, r1, #0xFF
  bic r0, r0, #0xFFFFFFF0
  orrs r0, r1
  orr r0, r1, #0x00FF00FF
  orr r0, r1, #0xFF00FF00
  orr r0, r1, #0xABABABAB
  orn r0, r1, #1
  orr r0, r1, #0xFFFFFFFE
  eors r2, r3
  eor r2, r3, r4, ror #7
  eors r0, r1, r0
  tst r0, r1
  tst r0, #0x80
  tst r8, r1, lsl #1
  teq r0, #1
  teq r0, r9
  cmp r0, #255
  cmp r0, #256
  cmp r0, #-1
  cmp r8, #1
  cmp r0, r1
  cmp r0, r9
  cmp r0, r1, lsr #4
  cmn r0, r1
  cmn r0, #1
  cmn r0, #-300
  lsls r0, r1, #2
  lsl r0, r1, #2
  lsls r0, #2
  lsls r0, r1
  lsls r0, r1, r2
  lsrs r0, r1, #32
  asrs r7, r7, #31
  asr r0, r1, r2
  rors r0, r1
  ror r0, r1, #4
  muls r0, r1, r0
  mul r0, r1, r2
  mla r0, r1, r2, r3
  mls r0, r1, r2, r3
  smull r0, r1, r2, r3
  umull r8, r9, r10, r11
  smlal r0, r1, r2, r3
  umlal r0, r1, r2, r3
  sdiv r0, r1, r2
  udiv r0, r0, r2
  bfi r0, r1, #4, #8
  bfc r0, #0, #32
  ubfx r0, r1, #31, #1
  sbfx r0, r1, #3, #5
  ssat r0, #16, r1
  ssat r0, #8, r1, asr #3
  usat r0, #0, r1, lsl #31
  clz r0, r1
  rbit r0, r1
  rev r0, r1
  rev16 r8, r1
  revsh r2, r1
  sxtb r0, r1
  uxth r0, r1, ror #16
  uxtb r8, r1
  ldr r0, [r1]
  ldr r0, [r1, #124]
  ldr r0, [r1, #128]
  ldr r0, [r1, #3]
  ldr r0, [r1, #-4]
  ldr r0, [r1, #4]!
  ldr r0, [r1], #-4
  ldr r0, [sp, #1020]
  ldr r0, [sp, #1024]
  ldr r0, [r1, r2]
  ldr r0, [r1, r2, lsl #2]
  ldr r8, [r1, #4095]
  ldrb r0, [r1, #31]
  ldrb r0, [r1, #32]
  ldrh r0, [r1, #62]
  ldrh r0, [r1, #1]
  ldrsb r0, [r1, r2]
  ldrsb r0, [r1]
  ldrsh r0, [r1, #2]
  ldrt r0, [r1, #4]
  ldrsht r0, [r1]
  strbt r0, [r1, #255]
  str r0, [r1, #COUNT]
  str r0, [sp]
  str r0, [r1, #-8]!
  strb r0, [r1], #1
  strh r0, [r1, r2]
  strh r9, [r1, r2, lsl #1]
  ldrd r0, r1, [r2, #8]
  ldrd r0, r1, [r2], #-16
  strd r0, r1, [sp, #-8]!
  ldrex r0, [r1]
  ldrex r0, [r1, #1020]
  ldrexb r0, [r1]
  strex r0, r1, [r2]
  strexh r0, r1, [r2]
  clrex
  push {r0-r3, lr}
  push {r4, r8}
  push {r8}
  push {lr}
  pop {r0-r3, pc}
  pop {r4-r11}
  pop {r11}
  pop {pc}
  ldmia r0!, {r1-r3}
  ldm r0, {r0-r3}
  ldm r0, {r1-r3}
  ldmdb r0!, {r1, r2}
  ldmia.w sp!, {r0, r1}
  stmia r0!, {r1-r7}
  stm r0, {r1, r2}
  stmdb.w sp!, {r4-r6}
  stmdb r9, {r4-r6}
  svc #1
  svc 255
  bkpt #0
  udf #9
  nop
  nop.w
  wfi
  wfe
  sev
  yield
  dbg #3
  cpsid i
  cpsie if
  dsb
  dsb sy
  dmb
  isb
  mrs r0, primask
  mrs r1, BASEPRI
  mrs r2, xpsr
  mrs r3, ipsr
  msr msp, r0
  msr control, r1
  msr apsr_nzcvq, r2
  msr faultmask, r2
  msr basepri_max, r7
  pld [r0, #4]
  pli [r1, r2, lsl #1]
  tbb [r0, r1]
  tbh [r0, r1, lsl #1]
  ite eq
  moveq r0, #1
  movne r0, #2
  ittet lo
  addlo r0, r0, r1
  strlo r0, [r2]
  ldrhs r0, [r2]
  bxlo lr
  it gt
  bgt start
  itt al
  addal r0, r1
  addsal r0, r1
  it mi
  rsbmi r0, r0, #0
  mov.w r0, #1
  movs.w r0, #1
  add.w r0, r1, r2
  adds.n r0, r1, r2
  b.w start
  bl start
  beq start
  b near
  bne.w near
  blt far
  cbz r0, near
  cbnz r7, near
  bx lr
  blx r3
near:
  adr r0, table
  adr r1, start
  adr.w r2, table
  ldr r0, table
  ldr r8, table
  ldr.w r1, table
  ldrb r1, table
  ldrd r2, r3, table
  b 1f
1:
  b 1b
  b 1f
  .balign 4
1:
table:
  .word 1, 0x80000000, -1, start - 0x08000000, near - start
  .hword 1, -2, 'A'
  .byte 1, 2, -3, 'z'
  .ascii "a;b", "@c\n"
  .asciz "tab\t\"q\""
  .align 2
  .space 5
  .space 3, 0xEE
  .balign 8, 0x55
  .word COUNT, MASK, (3 + 4) * 2 - 10 / 3, 17 % 5, ~0 & 0xFF, 7 ^ 2
  .set COUNT, COUNT + 1
  .byte COUNT
  .align 1
  .space 2100
far:
  bx lr
  itttt ne
  addne r0, r1
  addne r0, r1, r0
  addne r8, r1
  addne r0, r0, r2
  itt cs
  addcs r0, #1
  subcs r0, r0, #1
  itee vs
  lslvs r0, r1, #3
  mulvc r0, r1
  andsvc r0, r1
