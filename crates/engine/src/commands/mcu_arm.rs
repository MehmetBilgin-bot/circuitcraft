//! The STM32F103C8 of the `mcu.*` commands: its programs and its state.

use super::mcu::{McuRun, errors_json};
use crate::{EngineError, Result};
use cc_mcu_vsm::bridge::Thresholds;
use cc_mcu_vsm::cortex_m::asm::{self, AsmError};
use cc_mcu_vsm::cortex_m::{exception_name, instr};
use cc_mcu_vsm::hex::{parse_intel_hex_at, write_intel_hex_at};
use cc_mcu_vsm::pins::DigitalPins;
pub(super) use cc_mcu_vsm::stm32f1::io::{pin_by_name, pin_name};
use cc_mcu_vsm::stm32f1::timer::Count;
use cc_mcu_vsm::stm32f1::{Blocked, Stm32f103, io};
use cc_mcu_vsm::{PinBus, PinId};
use serde_json::{Map, Value, json};

/// The first program of the guide's exercise 38: the LED of the Blue Pill
/// toggles every 3 000 006 cycles, 375 ms at the 8 MHz the chip starts with.
pub const STM32_BLINK_ASM: &str = "@ STM32F103 (Blue Pill): the LED on PC13 blinks
        .syntax unified
        .word _estack, main     @ vector table: stack, first instruction

        .thumb_func
main:
        ldr r0, =RCC_APB2ENR
        ldr r1, [r0]
        orr r1, #RCC_APB2ENR_IOPCEN
        str r1, [r0]            @ turn on the clock of port C
        ldr r0, =GPIOC_CRH
        ldr r1, [r0]
        bic r1, #0xF << 20
        orr r1, #0x2 << 20
        str r1, [r0]            @ PC13 is a push-pull output
        ldr r4, =GPIOC_ODR
loop:
        ldr r1, [r4]
        eor r1, #1 << 13
        str r1, [r4]            @ toggle the LED (it lights when low)
        ldr r2, =1000000        @ a million rounds of 3 cycles
wait:
        subs r2, #1
        bne wait
        b loop
";

/// The crystal and the PLL bring the chip to 72 MHz; SysTick then
/// interrupts every 0.2 s and its handler toggles the LED (exercise 38).
pub const STM32_CLOCK_ASM: &str = "@ STM32F103 (Blue Pill): 72 MHz clock, and SysTick blinks PC13
        .syntax unified
        .word _estack, main
        .space 13 * 4
        .word tick              @ exception 15: SysTick

        .thumb_func
main:
        ldr r0, =FLASH_ACR
        movs r1, #0x12
        str r1, [r0]            @ two flash wait states, before the speed
        ldr r4, =RCC_BASE
        ldr r1, [r4, #RCC_CR - RCC_BASE]
        orr r1, #RCC_CR_HSEON
        str r1, [r4, #RCC_CR - RCC_BASE]
1:      ldr r1, [r4, #RCC_CR - RCC_BASE]
        tst r1, #RCC_CR_HSERDY
        beq 1b                  @ wait for the 8 MHz crystal
        ldr r1, =0x001D0400     @ PLL: crystal x 9, APB1 at half speed
        str r1, [r4, #RCC_CFGR - RCC_BASE]
        ldr r1, [r4, #RCC_CR - RCC_BASE]
        orr r1, #RCC_CR_PLLON
        str r1, [r4, #RCC_CR - RCC_BASE]
1:      ldr r1, [r4, #RCC_CR - RCC_BASE]
        tst r1, #RCC_CR_PLLRDY
        beq 1b                  @ wait for the PLL
        ldr r1, [r4, #RCC_CFGR - RCC_BASE]
        orr r1, #2
        str r1, [r4, #RCC_CFGR - RCC_BASE]
1:      ldr r1, [r4, #RCC_CFGR - RCC_BASE]
        and r1, #RCC_CFGR_SWS
        cmp r1, #8
        bne 1b                  @ the PLL is the system clock: 72 MHz

        movs r1, #RCC_APB2ENR_IOPCEN
        str r1, [r4, #RCC_APB2ENR - RCC_BASE]
        ldr r0, =GPIOC_CRH
        ldr r1, =0x44244444
        str r1, [r0]            @ PC13 is a push-pull output

        ldr r0, =STK_LOAD
        ldr r1, =72000000 / 5 - 1
        str r1, [r0]            @ 14 400 000 cycles = 0.2 s
        ldr r0, =STK_VAL
        str r1, [r0]            @ start from the beginning
        ldr r0, =STK_CTRL
        movs r1, #7
        str r1, [r0]            @ on, with its interrupt, at 72 MHz
sleep:
        wfi                     @ sleep until an interrupt
        b sleep

        .thumb_func
tick:
        ldr r0, =GPIOC_ODR
        ldr r1, [r0]
        eor r1, #1 << 13
        str r1, [r0]            @ toggle the LED
        bx lr
";

/// A button on PA0 raises an external interrupt; the handler counts the
/// presses in the SRAM and shows the count on PA1 to PA4 (exercise 38).
pub const STM32_BUTTON_ASM: &str =
    "@ STM32F103 (Blue Pill): a button on PA0 counts on the LEDs PA1 to PA4
        .syntax unified
        .word _estack, main
        .space 20 * 4
        .word button            @ exception 22: EXTI0 (interrupt 6)

        .bss
count:  .space 4                @ a variable in the SRAM

        .text
        .thumb_func
main:
        ldr r0, =RCC_APB2ENR
        movs r1, #RCC_APB2ENR_IOPAEN | RCC_APB2ENR_AFIOEN
        str r1, [r0]            @ clocks of port A and AFIO
        ldr r4, =GPIOA_BASE
        ldr r1, =0x44422228
        str r1, [r4, #GPIOx_CRL] @ PA1..PA4 outputs, PA0 input with pull
        movs r1, #1
        str r1, [r4, #GPIOx_ODR] @ the pull of PA0 goes up
        ldr r0, =EXTI_FTSR
        str r1, [r0]            @ line 0: on the falling edge
        ldr r0, =EXTI_IMR
        str r1, [r0]
        ldr r0, =NVIC_ISER0
        movs r1, #1 << EXTI0_IRQn
        str r1, [r0]            @ let the interrupt through
sleep:
        wfi
        b sleep

        .thumb_func
button:
        ldr r0, =EXTI_PR
        movs r1, #1
        str r1, [r0]            @ clear the request by writing one
        ldr r0, =count
        ldr r1, [r0]
        adds r1, #1
        str r1, [r0]
        and r1, #15
        lsls r1, #1             @ the count on bits 1 to 4
        orr r1, #1              @ keep the pull-up of PA0
        ldr r0, =GPIOA_ODR
        str r1, [r0]
        dsb
        bx lr
";

/// TIM2 interrupts every 0.5 s and its handler toggles the LED (1 Hz) and
/// moves the PWM duty of TIM3 on PA6 by a tenth: 0, 10 ... 100 %, 0
/// (exercise 39).
pub const STM32_TIMER_ASM: &str =
    "@ STM32F103 (Blue Pill): TIM2 blinks PC13, TIM3 makes a PWM wave on PA6
        .syntax unified
        .word _estack, main
        .space (14 + TIM2_IRQn) * 4
        .word tick              @ the vector of TIM2's interrupt

        .thumb_func
main:
        ldr r4, =RCC_BASE
        movs r1, #RCC_APB2ENR_IOPAEN | RCC_APB2ENR_IOPCEN
        str r1, [r4, #RCC_APB2ENR - RCC_BASE]
        movs r1, #RCC_APB1ENR_TIM2EN | RCC_APB1ENR_TIM3EN
        str r1, [r4, #RCC_APB1ENR - RCC_BASE] @ clocks of the ports and timers
        ldr r0, =GPIOC_CRH
        ldr r1, =0x44244444
        str r1, [r0]            @ PC13 is a push-pull output
        ldr r0, =GPIOA_CRL
        ldr r1, =0x4B444444
        str r1, [r0]            @ PA6 belongs to TIM3: alternate function

        ldr r5, =TIM3_BASE
        movs r1, #7
        str r1, [r5, #TIMx_PSC] @ 8 MHz / 8 = 1 MHz
        ldr r1, =999
        str r1, [r5, #TIMx_ARR] @ 1000 counts: a 1 kHz wave
        movs r1, #TIM_CCMR1_OC1M_2 | TIM_CCMR1_OC1M_1 | TIM_CCMR1_OC1PE
        str r1, [r5, #TIMx_CCMR1] @ channel 1: PWM mode 1
        movs r1, #TIM_CCER_CC1E
        str r1, [r5, #TIMx_CCER] @ its output is on
        str r1, [r5, #TIMx_EGR] @ load the prescaler now
        str r1, [r5, #TIMx_CR1] @ and count

        ldr r6, =TIM2_BASE
        ldr r1, =7999
        str r1, [r6, #TIMx_PSC] @ 8 MHz / 8000 = 1 kHz
        ldr r1, =499
        str r1, [r6, #TIMx_ARR] @ 500 counts: 0.5 s
        movs r1, #TIM_EGR_UG
        str r1, [r6, #TIMx_EGR] @ load the prescaler now
        movs r1, #0
        str r1, [r6, #TIMx_SR]  @ that set the flag: clear it
        movs r1, #TIM_DIER_UIE
        str r1, [r6, #TIMx_DIER] @ interrupt at each overflow
        ldr r0, =NVIC_ISER0
        ldr r1, =1 << TIM2_IRQn
        str r1, [r0]            @ let the interrupt through
        movs r1, #TIM_CR1_CEN
        str r1, [r6, #TIMx_CR1] @ count
sleep:
        wfi                     @ the timers work while the core sleeps
        b sleep

        .thumb_func
tick:
        ldr r0, =TIM2_SR
        movs r1, #0
        str r1, [r0]            @ clear the request
        ldr r0, =GPIOC_ODR
        ldr r1, [r0]
        eor r1, #1 << 13
        str r1, [r0]            @ toggle the LED
        ldr r0, =TIM3_CCR1
        ldr r1, [r0]
        adds r1, #100           @ a tenth more
        cmp r1, #1000
        it hi
        movhi r1, #0            @ after 100 % comes 0
        str r1, [r0]
        dsb
        bx lr
";

/// Ten times a second: converts the voltage on PA0, sets the PWM duty of
/// PA6 to it and prints the value and the millivolts (exercise 39).
pub const STM32_ADC_ASM: &str =
    "@ STM32F103 (Blue Pill): potentiometer on PA0 -> serial port and LED on PA6
        .syntax unified
        .word _estack, main

        .thumb_func
main:
        ldr r4, =RCC_BASE
        ldr r1, =RCC_APB2ENR_IOPAEN | RCC_APB2ENR_ADC1EN | RCC_APB2ENR_USART1EN
        str r1, [r4, #RCC_APB2ENR - RCC_BASE]
        movs r1, #RCC_APB1ENR_TIM2EN | RCC_APB1ENR_TIM3EN
        str r1, [r4, #RCC_APB1ENR - RCC_BASE]
        ldr r4, =GPIOA_BASE
        ldr r1, =0x4B444440
        str r1, [r4, #GPIOx_CRL] @ PA0 analog, PA6 alternate function (TIM3)
        ldr r1, =0x444444B4
        str r1, [r4, #GPIOx_CRH] @ PA9 alternate function (USART1 TX)

        ldr r8, =USART1_BASE
        ldr r1, =833
        str r1, [r8, #USARTx_BRR] @ 8 MHz / 833 = 9600 baud
        ldr r1, =USART_CR1_UE | USART_CR1_TE
        str r1, [r8, #USARTx_CR1] @ transmitter on

        ldr r5, =TIM3_BASE
        ldr r1, =4095
        str r1, [r5, #TIMx_ARR] @ as many steps as the converter: 1953 Hz
        movs r1, #TIM_CCMR1_OC1M_2 | TIM_CCMR1_OC1M_1 | TIM_CCMR1_OC1PE
        str r1, [r5, #TIMx_CCMR1] @ channel 1: PWM mode 1
        movs r1, #1
        str r1, [r5, #TIMx_CCER]
        str r1, [r5, #TIMx_CR1]

        ldr r6, =TIM2_BASE
        ldr r1, =7999
        str r1, [r6, #TIMx_PSC]
        movs r1, #99
        str r1, [r6, #TIMx_ARR] @ TIM2 overflows every 0.1 s
        movs r1, #1
        str r1, [r6, #TIMx_EGR]
        str r1, [r6, #TIMx_CR1]

        ldr r7, =ADC1_BASE
        movs r1, #ADC_CR2_ADON
        str r1, [r7, #ADCx_CR2] @ wake the converter
        movs r1, #ADC_CR2_ADON | ADC_CR2_CAL
        str r1, [r7, #ADCx_CR2]
1:      ldr r1, [r7, #ADCx_CR2]
        tst r1, #ADC_CR2_CAL
        bne 1b                  @ wait for its calibration
        movs r1, #7
        str r1, [r7, #ADCx_SMPR2] @ channel 0: sample for 239.5 clocks

loop:
        ldr r1, [r6, #TIMx_SR]
        tst r1, #TIM_SR_UIF
        beq loop                @ wait for TIM2
        movs r1, #0
        str r1, [r6, #TIMx_SR]
        ldr r1, =ADC_CR2_ADON | ADC_CR2_EXTTRIG | ADC_CR2_EXTSEL | ADC_CR2_SWSTART
        str r1, [r7, #ADCx_CR2] @ start a conversion
1:      ldr r1, [r7, #ADCx_SR]
        tst r1, #ADC_SR_EOC
        beq 1b                  @ wait for its end
        ldr r9, [r7, #ADCx_DR]  @ 0 .. 4095
        str r9, [r5, #TIMx_CCR1] @ the duty is the value
        mov r0, r9
        bl print
        movs r0, #' '
        bl send
        movw r1, #3300
        mul r0, r9, r1
        lsrs r0, #12            @ value x 3300 mV / 4096
        bl print
        movs r0, #13
        bl send
        movs r0, #10
        bl send
        b loop

print:                          @ r0 in decimal
        push {r4, lr}
        movs r4, #0             @ number of digits
        movs r3, #10
1:      udiv r1, r0, r3
        mls r2, r1, r3, r0      @ remainder: the last digit
        adds r2, #'0'
        push {r2}
        adds r4, #1
        movs r0, r1
        bne 1b
2:      pop {r0}
        bl send
        subs r4, #1
        bne 2b
        pop {r4, pc}

send:                           @ send r0 when the transmitter is free
        ldr r1, [r8, #USARTx_SR]
        tst r1, #USART_SR_TXE
        beq send
        str r0, [r8, #USARTx_DR]
        bx lr
";

/// An interrupt for each byte received: it is sent back, and a digit sets
/// the brightness of the LED on PA6, 0 to 9 ninths (exercise 39).
pub const STM32_SERIAL_ASM: &str =
    "@ STM32F103 (Blue Pill): digits from the serial port dim the LED on PA6
        .syntax unified
        .word _estack, main
        .space (14 + USART1_IRQn) * 4
        .word received          @ the vector of USART1's interrupt

        .thumb_func
main:
        ldr r4, =RCC_BASE
        ldr r1, =RCC_APB2ENR_IOPAEN | RCC_APB2ENR_USART1EN
        str r1, [r4, #RCC_APB2ENR - RCC_BASE]
        movs r1, #RCC_APB1ENR_TIM3EN
        str r1, [r4, #RCC_APB1ENR - RCC_BASE]
        ldr r4, =GPIOA_BASE
        ldr r1, =0x4B444444
        str r1, [r4, #GPIOx_CRL] @ PA6: TIM3 channel 1
        ldr r1, =0x444444B4
        str r1, [r4, #GPIOx_CRH] @ PA9: USART1 TX; PA10, its RX, is an input

        ldr r5, =TIM3_BASE
        ldr r1, =899
        str r1, [r5, #TIMx_ARR] @ 900 steps: 8.9 kHz
        movs r1, #TIM_CCMR1_OC1M_2 | TIM_CCMR1_OC1M_1 | TIM_CCMR1_OC1PE
        str r1, [r5, #TIMx_CCMR1]
        movs r1, #1
        str r1, [r5, #TIMx_CCER]
        str r1, [r5, #TIMx_CR1]

        ldr r7, =USART1_BASE
        movs r1, #69
        str r1, [r7, #USARTx_BRR] @ 8 MHz / 69 = 115 942: 115 200 baud
        ldr r1, =USART_CR1_UE | USART_CR1_TE | USART_CR1_RE | USART_CR1_RXNEIE
        str r1, [r7, #USARTx_CR1] @ an interrupt for each byte received
        ldr r0, =NVIC_ISER1
        movs r1, #1 << (USART1_IRQn - 32)
        str r1, [r0]

        ldr r6, =hello
1:      ldrb r1, [r6], #1       @ the next letter
        cbz r1, sleep
2:      ldr r2, [r7, #USARTx_SR]
        tst r2, #USART_SR_TXE
        beq 2b                  @ wait until the transmitter is free
        str r1, [r7, #USARTx_DR]
        b 1b
sleep:
        wfi
        b sleep

        .thumb_func
received:
        ldr r1, [r7, #USARTx_DR] @ reading it clears the request
        str r1, [r7, #USARTx_DR] @ send it back
        subs r1, #'0'
        cmp r1, #9
        bhi 1f                  @ not a digit
        movs r2, #100
        muls r1, r2
        str r1, [r5, #TIMx_CCR1] @ brightness 0 to 9
1:      bx lr

hello:  .asciz \"Brightness 0-9?\\r\\n\"
";

/// The `blue_pill_panel` example's program (exercise 40): TIM2 blinks the
/// board's LED at 1 Hz, the button on PB12 (EXTI12, internal pull-up) lights
/// the LED on PB15 while it is held, and five times a second the voltage on
/// PA0 sets the PWM duty of PB6 and is printed with its millivolts.
pub const STM32_PANEL_ASM: &str =
    "@ STM32F103 (Blue Pill): blink, button, analog input, PWM and serial port together
        .syntax unified
        .word _estack, main     @ vector table: stack, first instruction
        .space 13 * 4
        .word again             @ exception 15: SysTick
        .space TIM2_IRQn * 4
        .word blink             @ TIM2
        .space (EXTI15_10_IRQn - TIM2_IRQn - 1) * 4
        .word button            @ external interrupts 10 to 15

        .thumb_func
main:
        ldr r4, =RCC_BASE
        ldr r1, =RCC_APB2ENR_AFIOEN | RCC_APB2ENR_IOPAEN | RCC_APB2ENR_IOPBEN
        orr r1, #RCC_APB2ENR_IOPCEN
        orr r1, #RCC_APB2ENR_ADC1EN
        orr r1, #RCC_APB2ENR_USART1EN
        str r1, [r4, #RCC_APB2ENR - RCC_BASE]
        movs r1, #RCC_APB1ENR_TIM2EN | RCC_APB1ENR_TIM4EN
        str r1, [r4, #RCC_APB1ENR - RCC_BASE] @ first the clocks of all it uses

        ldr r4, =GPIOA_BASE
        ldr r1, =0x44444440
        str r1, [r4, #GPIOx_CRL] @ PA0: analog input
        ldr r1, =0x444444B4
        str r1, [r4, #GPIOx_CRH] @ PA9: USART1 TX
        ldr r4, =GPIOB_BASE
        ldr r1, =0x4A444444
        str r1, [r4, #GPIOx_CRL] @ PB6: TIM4 channel 1 (PWM)
        ldr r1, =0x24484444
        str r1, [r4, #GPIOx_CRH] @ PB15: output, PB12: input with a pull
        mov r1, #1 << 12
        str r1, [r4, #GPIOx_BSRR] @ the pull of PB12 goes up
        ldr r4, =GPIOC_BASE
        ldr r1, =0x44244444
        str r1, [r4, #GPIOx_CRH] @ PC13: output, the board's LED

        ldr r0, =AFIO_EXTICR4
        movs r1, #1
        str r1, [r0]            @ line 12 watches port B
        mov r1, #1 << 12
        ldr r0, =EXTI_RTSR
        str r1, [r0]
        ldr r0, =EXTI_FTSR
        str r1, [r0]            @ both edges: pressed and released
        ldr r0, =EXTI_IMR
        str r1, [r0]
        ldr r0, =NVIC_ISER0
        ldr r1, =1 << TIM2_IRQn
        str r1, [r0]
        ldr r0, =NVIC_ISER1
        mov r1, #1 << (EXTI15_10_IRQn - 32)
        str r1, [r0]            @ let both interrupts through

        ldr r6, =TIM2_BASE
        ldr r1, =7999
        str r1, [r6, #TIMx_PSC] @ 8 MHz / 8000 = 1 kHz
        ldr r1, =499
        str r1, [r6, #TIMx_ARR] @ 500 counts: 0.5 s
        movs r1, #TIM_EGR_UG
        str r1, [r6, #TIMx_EGR] @ load the prescaler now
        movs r1, #0
        str r1, [r6, #TIMx_SR]  @ that set the flag: clear it
        movs r1, #1
        str r1, [r6, #TIMx_DIER] @ interrupt at each overflow
        str r1, [r6, #TIMx_CR1]

        ldr r5, =TIM4_BASE
        ldr r1, =4095
        str r1, [r5, #TIMx_ARR] @ as many steps as the converter: 1953 Hz
        movs r1, #TIM_CCMR1_OC1M_2 | TIM_CCMR1_OC1M_1 | TIM_CCMR1_OC1PE
        str r1, [r5, #TIMx_CCMR1] @ channel 1: PWM mode 1
        movs r1, #1
        str r1, [r5, #TIMx_CCER]
        str r1, [r5, #TIMx_CR1]

        ldr r8, =USART1_BASE
        ldr r1, =833
        str r1, [r8, #USARTx_BRR] @ 8 MHz / 833 = 9600 baud
        ldr r1, =USART_CR1_UE | USART_CR1_TE
        str r1, [r8, #USARTx_CR1] @ transmitter on

        ldr r7, =ADC1_BASE
        movs r1, #ADC_CR2_ADON
        str r1, [r7, #ADCx_CR2] @ wake the converter
        movs r1, #ADC_CR2_ADON | ADC_CR2_CAL
        str r1, [r7, #ADCx_CR2]
1:      ldr r1, [r7, #ADCx_CR2]
        tst r1, #ADC_CR2_CAL
        bne 1b                  @ wait for its calibration
        movs r1, #7
        str r1, [r7, #ADCx_SMPR2] @ channel 0: sample for 239.5 clocks

        ldr r0, =STK_LOAD
        ldr r1, =8000000 / 5 - 1
        str r1, [r0]            @ SysTick every 0.2 s
        ldr r0, =STK_VAL
        str r1, [r0]
        ldr r0, =STK_CTRL
        movs r1, #7
        str r1, [r0]

loop:
        ldr r1, =ADC_CR2_ADON | ADC_CR2_EXTTRIG | ADC_CR2_EXTSEL | ADC_CR2_SWSTART
        str r1, [r7, #ADCx_CR2] @ start a conversion
1:      ldr r1, [r7, #ADCx_SR]
        tst r1, #ADC_SR_EOC
        beq 1b                  @ wait for its end
        ldr r9, [r7, #ADCx_DR]  @ 0 .. 4095
        str r9, [r5, #TIMx_CCR1] @ the duty is the value
        mov r0, r9
        bl print
        movs r0, #' '
        bl send
        movw r1, #3300
        mul r0, r9, r1
        lsrs r0, #12            @ value x 3300 mV / 4096
        bl print
        movs r0, #13
        bl send
        movs r0, #10
        bl send
        mov r10, #0
1:      wfi                     @ sleep; any interrupt wakes the core
        cmp r10, #0
        beq 1b                  @ it was not SysTick: sleep on
        b loop

        .thumb_func
again:                          @ SysTick: time for the next measurement
        mov r10, #1
        bx lr

        .thumb_func
blink:
        ldr r0, =TIM2_SR
        movs r1, #0
        str r1, [r0]            @ clear the request
        ldr r0, =GPIOC_ODR
        ldr r1, [r0]
        eor r1, #1 << 13
        str r1, [r0]            @ toggle the board's LED
        dsb
        bx lr

        .thumb_func
button:
        ldr r0, =EXTI_PR
        mov r1, #1 << 12
        str r1, [r0]            @ clear the request
        ldr r0, =GPIOB_BASE
        ldr r2, [r0, #GPIOx_IDR]
        tst r2, r1
        ite eq
        moveq r1, #1 << 15      @ low, pressed: set PB15
        movne r1, #1 << 31      @ released: clear it
        str r1, [r0, #GPIOx_BSRR]
        dsb
        bx lr

print:                          @ r0 in decimal
        push {r4, lr}
        movs r4, #0             @ number of digits
        movs r3, #10
1:      udiv r1, r0, r3
        mls r2, r1, r3, r0      @ remainder: the last digit
        adds r2, #'0'
        push {r2}
        adds r4, #1
        movs r0, r1
        bne 1b
2:      pop {r0}
        bl send
        subs r4, #1
        bne 2b
        pop {r4, pc}

send:                           @ send r0 when the transmitter is free
        ldr r1, [r8, #USARTx_SR]
        tst r1, #USART_SR_TXE
        beq send
        str r0, [r8, #USARTx_DR]
        bx lr
";

pub(super) fn pins() -> Vec<PinId> {
    io::pins().collect()
}

/// The pins at 3.3 V.
pub(super) fn pin_bus(limit: usize) -> DigitalPins {
    DigitalPins::new(3.3, limit).with_thresholds(Thresholds::stm32(3.3))
}

/// The flash image of a program and, for assembly, its line map.
pub(super) enum Loaded {
    Program(Vec<u8>, Vec<(u32, usize)>),
    Errors(Vec<AsmError>),
}

pub(super) fn load_program(p: &cc_doc::Program) -> Result<Loaded> {
    match p {
        cc_doc::Program::Asm { text } => Ok(match asm::assemble(text, &io::TARGET) {
            Ok(p) => {
                let lines = p.listing.iter().map(|l| (l.address, l.line)).collect();
                Loaded::Program(p.image, lines)
            }
            Err(e) => Loaded::Errors(e),
        }),
        cc_doc::Program::Hex { text } => {
            let image = parse_intel_hex_at(text, io::FLASH_BASE)
                .map_err(|e| EngineError::InvalidParams(e.to_string()))?;
            if image.len() > io::FLASH_BYTES {
                return Err(EngineError::InvalidParams(format!(
                    "the image of {} bytes does not fit in the 64 KiB flash",
                    image.len()
                )));
            }
            Ok(Loaded::Program(image, Vec::new()))
        }
    }
}

pub(super) fn assemble(source: &str) -> Value {
    match asm::assemble(source, &io::TARGET) {
        Ok(p) => {
            let listing: Vec<Value> = p
                .listing
                .iter()
                .map(|l| {
                    let bytes: String = l.bytes.iter().map(|b| format!("{b:02x}")).collect();
                    json!({ "line": l.line, "address": l.address, "bytes": bytes })
                })
                .collect();
            json!({
                "ok": true,
                "errors": [],
                "bytes": p.image.len(),
                "hex": write_intel_hex_at(&p.image, io::FLASH_BASE),
                "labels": p.labels,
                "listing": listing,
            })
        }
        Err(errors) => json!({ "ok": false, "errors": errors_json(&errors) }),
    }
}

pub(super) fn disassemble(p: &cc_doc::Program) -> Result<Value> {
    let mut image = match load_program(p)? {
        Loaded::Program(i, _) => i,
        Loaded::Errors(e) => {
            return Err(EngineError::InvalidParams(super::mcu::errors_text(&e)));
        }
    };
    // Without the erased end, to a full halfword.
    let used = image.iter().rposition(|b| *b != 0xFF).map_or(0, |k| k + 1);
    image.truncate(used.next_multiple_of(2));
    let lines: Vec<Value> = asm::disassemble(&image, io::FLASH_BASE)
        .into_iter()
        .map(|l| json!({ "address": l.address, "text": l.text }))
        .collect();
    Ok(json!({ "lines": lines }))
}

/// What only the STM32 has, for the state of a run.
pub(super) fn state(
    run: &McuRun,
    c: &Stm32f103,
    out: &mut Map<String, Value>,
    memory: Option<&Value>,
) -> Result<()> {
    let core = c.core();
    let pc = core.pc();
    out.insert("pc".into(), json!(pc));
    out.insert("line".into(), json!(run.line(pc)));
    let next = c.op(pc).map(|op| instr::text(&op, pc, core.it_condition()));
    out.insert("next".into(), json!(next));
    let registers: Vec<u32> = (0..15).map(|r| core.register(r)).chain([pc]).collect();
    out.insert("sp".into(), json!(core.register(instr::SP)));
    out.insert("registers".into(), json!(registers));
    let (msp, psp) = core.stack_pointers();
    out.insert("msp".into(), json!(msp));
    out.insert("psp".into(), json!(psp));
    // N Z C V Q, a dash for each clear flag.
    let flags: String = ['N', 'Z', 'C', 'V', 'Q']
        .iter()
        .zip((27..32).rev())
        .map(|(ch, k)| if core.flags() >> k & 1 != 0 { *ch } else { '-' })
        .collect();
    out.insert("flags".into(), json!(flags));
    let mut ports = Map::new();
    for (k, name) in ["A", "B", "C"].into_iter().enumerate() {
        let (crl, crh, odr) = c.port(k as u8);
        // What the pins read, whatever their mode.
        let idr = io::pins()
            .filter(|p| usize::from(p.0 / 16) == k)
            .filter(|p| run.pins.read(*p) == cc_mcu_vsm::Logic::High)
            .fold(0u32, |v, p| v | 1 << (p.0 % 16));
        ports.insert(
            name.into(),
            json!({ "crl": crl, "crh": crh, "odr": odr, "idr": idr }),
        );
    }
    out.insert("ports".into(), Value::Object(ports));
    let clocks = c.clocks();
    let (pclk1, pclk2) = clocks.pclk();
    out.insert(
        "clocks".into(),
        json!({
            "source": clocks.source(),
            "sysclk": clocks.sysclk(),
            "hclk": clocks.hclk(),
            "pclk1": pclk1,
            "pclk2": pclk2,
            "wait_states": clocks.wait_states(),
        }),
    );
    let name = |n: &u8| exception_name(*n, &io::IRQS);
    let names = |list: Vec<u8>| list.iter().map(name).collect::<Vec<_>>();
    let running = core.exception();
    out.insert(
        "interrupts".into(),
        json!({
            "running": (running != 0).then(|| name(&running)),
            "active": names(core.nvic.active()),
            "pending": names(core.nvic.pending()),
            "enabled": names(core.nvic.enabled()),
        }),
    );
    let systick = &core.nvic.systick;
    out.insert(
        "systick".into(),
        json!({
            "enabled": systick.enabled,
            "interrupt": systick.interrupt,
            "reload": systick.reload,
            "value": systick.count(core.cycles()),
            "divisor": if systick.core_clock { 1 } else { 8 },
        }),
    );
    peripherals(c, out);
    out.insert("notes".into(), json!(c.notes()));
    out.insert("resets".into(), json!(core.resets()));
    if let Some(m) = memory {
        let get = |k: &str| m.get(k).and_then(Value::as_u64).unwrap_or(0);
        let (from, count) = (get("from"), get("count"));
        let bytes = u32::try_from(from)
            .ok()
            .zip(usize::try_from(count).ok())
            .and_then(|(a, n)| c.memory(a, n))
            .ok_or_else(|| {
                EngineError::InvalidParams(format!(
                    "{count} bytes from {from:#010x} are not all in the flash (0x08000000 to \
                     0x0800ffff) or the SRAM (0x20000000 to 0x20004fff)"
                ))
            })?;
        out.insert("memory".into(), json!({ "from": from, "bytes": bytes }));
    }
    Ok(())
}

/// Timers, PWM waves, serial ports and converters.
fn peripherals(c: &Stm32f103, out: &mut Map<String, Value>) {
    let timers: Vec<Value> = c
        .timers()
        .iter()
        .map(|t| {
            let mode = match t.info.count {
                Count::Up => "up",
                Count::Down => "down",
                Count::Center => "center",
                Count::Encoder => "encoder",
                Count::External => "external",
            };
            json!({
                "name": t.name, "running": t.info.enabled, "mode": mode, "clock_hz": t.clock_hz,
                "prescaler": t.info.prescaler, "counter": t.info.counter, "top": t.info.top,
            })
        })
        .collect();
    out.insert("timers".into(), Value::Array(timers));
    let pwm: Vec<Value> = c
        .waves()
        .iter()
        .map(|w| {
            let blocked = w.blocked.map(|b| match b {
                Blocked::PinMode => "pin_mode",
                Blocked::MainOutput => "main_output",
                Blocked::NoPin => "no_pin",
            });
            json!({
                "pin": w.pin.map(pin_name), "signal": w.signal, "hz": w.hz, "duty": w.duty,
                "blocked": blocked,
            })
        })
        .collect();
    out.insert("pwm".into(), Value::Array(pwm));
    let mut usarts: Vec<Value> = c
        .serial_ports()
        .iter()
        .map(|p| {
            json!({
                "name": p.name, "baud": p.baud, "tx": p.transmits, "rx": p.receives,
                "tx_pin": p.pins.map(|p| pin_name(p.0)), "rx_pin": p.pins.map(|p| pin_name(p.1)),
                "sent": p.sent, "dropped": p.dropped, "waiting": p.waiting,
            })
        })
        .collect();
    // The port in use, under the name the other chip has for its only one.
    let used = usarts.get(usize::from(c.serial_port())).cloned();
    out.insert("usart".into(), used.unwrap_or(Value::Null));
    usarts.retain(|u| ["tx", "rx"].iter().any(|k| u.get(k) == Some(&json!(true))));
    out.insert("usarts".into(), Value::Array(usarts));
    let adcs: Vec<Value> = c
        .converters()
        .iter()
        .filter(|a| a.enabled || a.last.is_some())
        .map(|a| {
            json!({
                "name": a.name, "enabled": a.enabled, "converting": a.converting,
                "calibrated": a.calibrated, "channel": a.last.map(|l| l.0),
                "value": a.last.map(|l| l.1),
            })
        })
        .collect();
    out.insert("adcs".into(), Value::Array(adcs));
}

/// The serial port a command names, from 0.
pub(super) fn port(p: &Value) -> Option<u8> {
    let n = p.get("port").and_then(Value::as_u64)?;
    u8::try_from(n.checked_sub(1)?).ok()
}
