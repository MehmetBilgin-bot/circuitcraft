//! Timers, a serial port and a converter through stm32f1xx-hal, at 72 MHz
//! from the crystal. After each byte on the serial port the program answers
//! with one line of what it measured.
#![no_std]
#![no_main]

use core::fmt::Write;
use core::sync::atomic::{AtomicU32, Ordering};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f1xx_hal::{
    adc,
    pac::{self, interrupt},
    prelude::*,
    rcc,
    serial::Config,
    timer::{Channel, Event, Tim2NoRemap, pwm_input::*},
};

static TICKS: AtomicU32 = AtomicU32::new(0);

#[interrupt]
fn TIM1_UP() {
    // The flag is cleared as the library does it.
    unsafe { (*pac::TIM1::ptr()).sr().modify(|_, w| w.uif().clear_bit()) };
    TICKS.fetch_add(1, Ordering::Relaxed);
}

#[entry]
fn main() -> ! {
    let p = pac::Peripherals::take().unwrap();
    let mut flash = p.FLASH.constrain();
    let mut rcc = p.RCC.freeze(
        rcc::Config::hse(8.MHz())
            .sysclk(72.MHz())
            .pclk1(36.MHz())
            .adcclk(12.MHz()),
        &mut flash.acr,
    );
    let mut afio = p.AFIO.constrain(&mut rcc);
    let mut dbg = p.DBGMCU;
    let mut gpioa = p.GPIOA.split(&mut rcc);
    let mut gpiob = p.GPIOB.split(&mut rcc);

    // 20 kHz on PA0 and PA1: a quarter and nine tenths.
    let c1 = gpioa.pa0.into_alternate_push_pull(&mut gpioa.crl);
    let c2 = gpioa.pa1.into_alternate_push_pull(&mut gpioa.crl);
    let mut pwm = p
        .TIM2
        .pwm_hz::<Tim2NoRemap, _, _>((c1, c2), &mut afio.mapr, 20.kHz(), &mut rcc);
    let max = pwm.get_max_duty();
    pwm.set_duty(Channel::C1, max / 4);
    pwm.set_duty(Channel::C2, (u32::from(max) * 9 / 10) as u16);
    pwm.enable(Channel::C1);
    pwm.enable(Channel::C2);

    // An interrupt every 100 us.
    let mut counter = p.TIM1.counter_hz(&mut rcc);
    counter.listen(Event::Update);
    counter.start(10.kHz()).unwrap();
    unsafe { cortex_m::peripheral::NVIC::unmask(pac::Interrupt::TIM1_UP) };

    // PA6 measured by TIM3, an encoder on PB6 and PB7 read by TIM4.
    let input = p.TIM3.pwm_input(
        (gpioa.pa6, gpioa.pa7),
        &mut dbg,
        Configuration::Frequency(1.kHz()),
        &mut rcc,
    );
    let qei = p
        .TIM4
        .qei((gpiob.pb6, gpiob.pb7), QeiOptions::default(), &mut rcc);

    let mut adc = adc::Adc::new(p.ADC1, &mut rcc);
    let mut pb0 = gpiob.pb0.into_analog(&mut gpiob.crl);

    let tx = gpioa.pa9.into_alternate_push_pull(&mut gpioa.crh);
    let serial = p.USART1.serial(
        (tx, gpioa.pa10),
        Config::default().baudrate(115_200.bps()),
        &mut rcc,
    );
    let (mut tx, mut rx) = serial.split();

    writeln!(tx, "ready").unwrap();
    loop {
        let c = nb::block!(rx.read()).unwrap();
        let volts: u16 = adc.read(&mut pb0).unwrap();
        let hz = input
            .read_frequency(ReadMode::Instant, 72.MHz())
            .map_or(0, |f| f.raw());
        let (high, period) = input.read_duty(ReadMode::Instant).unwrap_or((0, 1));
        writeln!(
            tx,
            "{} ticks={} adc={} temp={} vref={} hz={} duty={} qei={}",
            c as char,
            TICKS.load(Ordering::Relaxed),
            volts,
            adc.read_temp(),
            adc.read_vref(),
            hz,
            u32::from(high) * 1000 / u32::from(period),
            qei.count()
        )
        .unwrap();
    }
}
