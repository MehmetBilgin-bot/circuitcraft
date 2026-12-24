use super::*;
use crate::netlist::{self, Directive};
use crate::{
    AcSpec, AcSweep, Circuit, DcSweepSpec, FourierPeriod, FourierSpec, TranSpec, run_ac,
    run_dc_sweep, run_fourier, run_op, run_tran,
};

/// A rectifier, so that every step iterates.
fn circuit() -> Circuit {
    let deck = "t\nV1 in 0 SIN(0 5 1k) AC 1\nD1 in out DX\nR1 out 0 1k\nC1 out 0 1u\n.model DX D(IS=1e-14)\n.end\n";
    netlist::parse(deck).unwrap().circuit
}

fn tran(tstop: f64) -> TranSpec {
    TranSpec {
        tstep: 1e-6,
        tstop,
        ..TranSpec::default()
    }
}

#[test]
fn parts_cover_their_share_and_progress_never_falls() {
    let c = RunControl::new();
    assert_eq!(c.progress(), 0.0);
    c.part(1, 4).report(0.5);
    assert_eq!(c.progress(), 0.375);
    c.part(0, 4).report(1.0);
    assert_eq!(c.progress(), 0.375);
    c.part(1, 2).part(1, 2).report(7.0);
    assert_eq!(c.progress(), 1.0);
    let c = RunControl::new();
    for bad in [f64::NAN, -1.0, 0.0] {
        c.report(bad);
    }
    c.quiet().report(1.0);
    c.part(0, 0).report(0.25);
    assert_eq!(c.progress(), 0.25);
    // The default handle ignores everything.
    let none = RunControl::default();
    none.report(1.0);
    none.stop();
    assert!(none.check().is_ok() && none.progress() == 0.0);
}

#[test]
fn a_watched_run_gives_the_same_bits_and_ends_at_the_whole() {
    let plain = circuit();
    let mut watched = plain.clone();
    let control = RunControl::new();
    watched.set_control(control.clone());
    assert_eq!(plain, watched);
    let spec = tran(2e-3);
    assert_eq!(
        run_tran(&plain, &spec).unwrap(),
        run_tran(&watched, &spec).unwrap()
    );
    assert!(control.progress() > 0.999, "{}", control.progress());

    let dc = DcSweepSpec {
        source: "v1".into(),
        start: 0.0,
        stop: 1.0,
        step: 0.1,
    };
    let ac = AcSpec {
        sweep: AcSweep::Dec,
        points: 10,
        fstart: 1.0,
        fstop: 1e3,
    };
    let runs: [&dyn Fn(&Circuit); 2] = [&|c| drop(run_dc_sweep(c, &dc).unwrap()), &|c| {
        drop(run_ac(c, &ac).unwrap())
    }];
    for run in runs {
        let control = RunControl::new();
        watched.set_control(control.clone());
        run(&watched);
        assert_eq!(control.progress(), 1.0);
    }
}

#[test]
fn every_analysis_stops() {
    let mut c = circuit();
    let control = RunControl::new();
    control.stop();
    c.set_control(control);
    let four = FourierSpec {
        freq: 1e3,
        signals: vec!["v(out)".into()],
        harmonics: 5,
        period: FourierPeriod::Number(3),
        reltol: None,
        uic: false,
        ic: Default::default(),
    };
    let noise =
        "t\nV1 in 0 DC 1 AC 1\nR1 in out 1k\nC1 out 0 1u\n.noise v(out) V1 dec 5 1 1k\n.end\n";
    let mut deck = netlist::parse(noise).unwrap();
    deck.circuit.set_control(c.control().clone());
    let Some(Directive::Noise(n)) = deck.analyses.first() else {
        panic!("a .noise card");
    };
    let dc = DcSweepSpec {
        source: "v1".into(),
        start: 0.0,
        stop: 1.0,
        step: 0.1,
    };
    assert_eq!(run_op(&c).unwrap_err(), SpiceError::Stopped);
    assert_eq!(run_tran(&c, &tran(1e-3)).unwrap_err(), SpiceError::Stopped);
    assert_eq!(run_dc_sweep(&c, &dc).unwrap_err(), SpiceError::Stopped);
    assert_eq!(
        run_fourier(&c, &four, None).unwrap_err(),
        SpiceError::Stopped
    );
    assert_eq!(
        crate::run_noise(&deck.circuit, n).unwrap_err(),
        SpiceError::Stopped
    );
}

#[test]
fn a_long_transient_stops_soon_from_another_thread() {
    let mut c = circuit();
    let control = RunControl::new();
    c.set_control(control.clone());
    // Several seconds of work if nobody stops it.
    let run = std::thread::spawn(move || run_tran(&c, &tran(0.9)));
    while control.progress() == 0.0 && !run.is_finished() {
        std::thread::yield_now();
    }
    control.stop();
    assert_eq!(run.join().unwrap().unwrap_err(), SpiceError::Stopped);
    assert!(control.progress() < 0.9);
}

#[test]
fn a_step_budget_ends_a_segment_early_and_the_next_goes_on() {
    let c = circuit();
    let spec = tran(3e-3);
    let whole = run_tran(&c, &spec).unwrap();
    let small = TranSpec {
        max_steps: Some(40),
        ..spec
    };
    let (mut at, mut segments) = (None, 0);
    let mut worst = 0.0_f64;
    loop {
        let (r, next) = crate::run_tran_segment(&c, &small, at.as_ref()).unwrap();
        assert!(r.time.len() <= 41, "{}", r.time.len());
        for (t, v) in r.time.iter().zip(&r.signals["v(out)"]) {
            worst = worst.max((whole.sample("v(out)", *t).unwrap() - v).abs());
        }
        let done = next.time() >= 3e-3 * (1.0 - 1e-9);
        at = Some(next);
        segments += 1;
        if done {
            break;
        }
    }
    assert!(segments > 50, "{segments}");
    assert!(worst < 5e-3, "{worst}");
    // Even no budget at all takes a step.
    let none = TranSpec {
        max_steps: Some(0),
        ..small
    };
    let (r, _) = crate::run_tran_segment(&c, &none, None).unwrap();
    assert_eq!(r.time.len(), 2);
}
