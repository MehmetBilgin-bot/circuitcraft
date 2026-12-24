use super::*;
use crate::app::LiveView;
use cc_i18n::Lang;
use eframe::App as _;
use serde_json::json;
use std::time::Instant;

/// The window without a screen.
struct Headless {
    ctx: egui::Context,
    frame: eframe::Frame,
    app: CircuitCraftApp,
    time: f64,
}

impl Headless {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = CircuitCraftApp::with_language(&cc, Lang::En);
        Self {
            ctx,
            frame: eframe::Frame::_new_kittest(),
            app,
            time: 0.0,
        }
    }

    /// Draws one frame, 0.1 s after the last one; the texts on it.
    fn frame(&mut self, events: Vec<egui::Event>) -> String {
        self.time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(1280.0, 800.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut out = self.ctx.run_ui(input, |ui| app.ui(ui, frame));
        out.textures_delta.clear();
        let mut texts = String::new();
        for s in &out.shapes {
            if let egui::Shape::Text(t) = &s.shape {
                texts.push_str(t.galley.text());
                texts.push('\n');
            }
        }
        texts
    }

    fn done(&mut self) {
        let start = Instant::now();
        while self.app.running.is_some() {
            assert!(start.elapsed() < Duration::from_secs(60), "still running");
            self.app.look_in(Duration::from_millis(20));
        }
    }

    fn logged(&self, text: &str) -> bool {
        self.app.log.iter().any(|l| l.text.contains(text))
    }
}

/// Minutes of work.
fn long() -> Value {
    json!({ "tstop": 10.0, "tstep": 2e-5, "max_points": 2 })
}

#[test]
fn the_window_goes_on_while_a_long_run_shows_its_progress_and_stops() {
    let mut w = Headless::new();
    w.app.simulate("sim.run_tran", long(), Then::Tran);
    let mut texts = String::new();
    for _ in 0..200 {
        let start = Instant::now();
        texts = w.frame(vec![]);
        assert!(start.elapsed() < Duration::from_secs(5));
        if texts.contains('%') && texts.contains("Elapsed") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(texts.contains("Transient analysis is running"), "{texts}");
    assert!(texts.contains("Elapsed 0:0"), "{texts}");
    assert!(w.app.running.is_some() && w.app.session.last_tran.is_none());
    // The same run again changes nothing, another one takes its place.
    w.app.simulate("sim.run_tran", long(), Then::Tran);
    assert!(!w.logged("Stopped"));
    w.app.simulate("sim.run_op", json!({}), Then::Op);
    assert!(w.logged("Stopped: Transient analysis. Another"));
    w.done();
    assert!(w.app.session.last_op.is_some() && w.logged("v(out) = "));

    // Shift+F5 stops, and F5 alone would have started a run.
    w.app.simulate("sim.run_tran", long(), Then::Tran);
    let key = egui::Event::Key {
        key: egui::Key::F5,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    };
    let started = w.app.running.is_some();
    w.frame(vec![key]);
    assert!(started && w.app.running.is_none());
    assert!(w.logged("Stopped: Transient analysis"));
}

#[test]
fn without_threads_the_window_says_so_before_it_stands_still() {
    let mut w = Headless::new();
    let params = json!({ "tstop": 1e-3 });
    let job = Job::start_in(
        &w.app.registry,
        &w.app.session,
        "sim.run_tran",
        &params,
        true,
    );
    w.app.follow(job, Then::Tran);
    w.frame(vec![]);
    let texts = w.frame(vec![]);
    assert!(texts.contains("stands still"), "{texts}");
    assert!(w.app.session.last_tran.is_none());
    w.frame(vec![]);
    assert!(w.app.running.is_none() && w.app.session.last_tran.is_some());
    assert_eq!(w.app.tab, Tab::Scope);
}

#[test]
fn an_edit_ends_the_run_of_the_old_circuit() {
    let mut w = Headless::new();
    w.app.simulate("sim.run_tran", long(), Then::Tran);
    let edit = json!({ "ref": "R1", "value": "2k" });
    w.app.exec("schematic.set_value", edit).unwrap();
    w.frame(vec![]);
    assert!(w.app.running.is_none() && w.logged("The circuit changed"));
    // Live simulation takes the place of a run, and a run that of it.
    w.app.simulate("sim.run_tran", long(), Then::Tran);
    w.app.start_live();
    assert!(w.app.running.is_none() && w.app.live.is_some());
    w.app.run_op();
    assert!(w.app.live.is_none());
    w.done();
}

#[test]
fn every_example_shows_its_analysis_and_every_window_closes_after_its_run() {
    let mut w = Headless::new();
    for (name, tab) in [
        ("rc_lowpass", None),
        ("noise_preamp", Some(Tab::Noise)),
        ("class_ab_stage", Some(Tab::Fourier)),
        ("filter_spec", Some(Tab::Measure)),
        ("tolerance_filter", Some(Tab::MonteCarlo)),
    ] {
        w.app.open_example(name);
        w.done();
        if let Some(tab) = tab {
            assert_eq!(w.app.tab, tab, "{name}");
        }
        w.frame(vec![]);
    }
    let bad = w.app.log.iter().find(|l| !l.ok).map(|l| &l.text);
    assert_eq!(bad, None);

    w.app.open_example("rc_lowpass");
    w.done();
    w.app.dc_open = true;
    w.app.simulate(
        "sim.run_dc",
        json!({ "source": "V1", "start": 0, "stop": 5, "step": 1 }),
        Then::Dc,
    );
    w.done();
    assert!(!w.app.dc_open && w.app.tab == Tab::Dc);
    w.app.step_open = true;
    w.app.step_form.target = "R1".into();
    w.app.step_form.values = "1k 2k".into();
    w.app.step_form.signal = "v(out)".into();
    w.app.run_step();
    w.done();
    assert!(!w.app.step_open && w.app.tab == Tab::Scope);
    w.app.console = "sim.run_op".into();
    w.app.run_console();
    w.done();
    assert!(w.logged("node_voltages"));
    // A refused script says why in its tab.
    w.app
        .simulate("sim.measure", json!({ "script": ".op" }), Then::Measure);
    w.done();
    w.app.simulate(
        "sim.measure",
        json!({ "script": "nonsense" }),
        Then::Measure,
    );
    w.done();
    assert!(w.logged("error sim.measure"));
}

#[test]
fn times_and_forecasts_read_well() {
    assert_eq!(clock(7.9), "0:07");
    assert_eq!(clock(83.0), "1:23");
    assert_eq!(clock(3_725.0), "1:02:05");
    assert_eq!(clock(f64::NAN), "0:00");
    assert_eq!(remaining(0.25, 10.0), Some(30.0));
    assert_eq!(remaining(0.0, 10.0), None);
    assert_eq!(remaining(0.5, 0.1), None);
}

#[test]
fn a_live_frame_takes_the_steps_it_has_time_for() {
    // In time: nothing changes. Cut short with time left: more steps.
    assert_eq!(next_budget(400, 0.001, false), 400);
    assert_eq!(next_budget(400, 0.01, true), 800);
    assert_eq!(next_budget(400, 0.0, true), 1600);
    // Too long: fewer, but always one.
    assert_eq!(next_budget(400, 0.1, true), 80);
    assert_eq!(next_budget(1, 9.0, false), 1);
    assert_eq!(next_budget(1_000_000, 0.0, true), 1_000_000);
    assert_eq!(LiveView::default().budget, FIRST_BUDGET);
}

#[test]
fn a_fast_circuit_does_not_hold_up_live_simulation() {
    let mut w = Headless::new();
    // 10 MHz in real time would be a million periods a frame.
    let parts = &mut w.app.session.doc.schematic.components;
    parts.get_mut("V1").unwrap().source = Some(cc_doc::SourceWave::Sine {
        offset: 0.0,
        amplitude: 1.0,
        freq: 1e7,
        delay: 0.0,
        damping: 0.0,
    });
    w.app.start_live();
    for _ in 0..20 {
        let start = Instant::now();
        w.frame(vec![]);
        assert!(start.elapsed() < Duration::from_secs(3));
    }
    let live = w.app.live.as_ref().unwrap();
    assert!(
        live.time > 0.0 && live.pace < 0.9,
        "{} {}",
        live.time,
        live.pace
    );
    assert!(w.app.live_hint().contains("too fast"));
}

#[test]
fn thinned_curves_keep_every_peak() {
    let n = 100_000;
    let xs: Vec<f64> = (0..n).map(f64::from).collect();
    let mut ys = vec![0.0; xs.len()];
    ys[12_345] = 7.0;
    ys[77_777] = -3.0;
    ys[500] = f64::NAN;
    let p = thinned(&xs, &ys, 200);
    assert!(p.len() <= 4 * 201, "{}", p.len());
    assert!(p.contains(&(12_345.0, 7.0)) && p.contains(&(77_777.0, -3.0)));
    assert_eq!((p[0].0, p[p.len() - 1].0), (0.0, f64::from(n - 1)));
    assert!(p.windows(2).all(|w| w[0].0 < w[1].0));
    // A falling sweep, a short curve and hostile ones.
    let back: Vec<f64> = xs.iter().rev().copied().collect();
    let q = thinned(&back, &ys, 200);
    assert!(q.contains(&(f64::from(n - 1) - 12_345.0, 7.0)) && q.len() <= 4 * 201);
    assert_eq!(
        thinned(&[1.0, 2.0], &[3.0, 4.0], 10),
        [(1.0, 3.0), (2.0, 4.0)]
    );
    assert!(thinned(&[], &[], 0).is_empty());
    assert!(thinned(&[1.0; 50], &[2.0; 50], 1).len() <= 50);
}
