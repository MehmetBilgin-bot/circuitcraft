use super::*;
use crate::netlist::parse as deck;

fn ramp() -> TranResult {
    // 0 → 2 → 2 → -2, and a second signal of 1 V.
    TranResult {
        time: vec![0.0, 1.0, 2.0, 4.0],
        signals: BTreeMap::from([
            ("v(a)".to_owned(), vec![0.0, 2.0, 2.0, -2.0]),
            ("v(b)".to_owned(), vec![1.0, 1.0, 1.0, 1.0]),
            ("i(r1)".to_owned(), vec![0.0, 1.0, 1.0, 1.0]),
        ]),
    }
}

fn on(data: Data<'_>, text: &str) -> Vec<Outcome> {
    let script = parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    evaluate(&script, &|_| Ok(data))
}

fn one(text: &str) -> Outcome {
    on(Data::Tran(&ramp()), &format!(".meas tran x {text}")).remove(0)
}

fn value(text: &str) -> f64 {
    let o = one(text);
    o.value.unwrap_or_else(|| panic!("{text}: {:?}", o.error))
}

fn refused(text: &str) -> String {
    parse(text)
        .err()
        .map_or_else(|| panic!("{text}"), |e| e.to_string())
}

#[test]
fn a_marked_signal_can_be_drawn() {
    let r = ramp();
    let mark = one("WHEN v(a,b)=0 FALL=1").marks.remove(0);
    let t = trace(mark.signal.as_deref().unwrap(), &Data::Tran(&r)).unwrap();
    assert_eq!((t.x, t.y), (r.time.clone(), vec![-1.0, 1.0, 1.0, -3.0]));
    assert_eq!(
        (t.unit.as_str(), t.x_unit.as_str(), t.log),
        ("V", "s", false)
    );
    // A computed result shows where its parts come from, once each.
    let r = ramp();
    let all = on(
        Data::Tran(&r),
        ".meas tran a FIND v(a) AT=2\n.meas tran b MIN v(a)\n.meas tran c PARAM='a+b+a'\n\
         .meas tran d PARAM='c*2'\n.meas ac e PARAM='c'\n",
    );
    let marks = |k: usize| all[k].marks.iter().map(|m| m.x).collect::<Vec<_>>();
    assert_eq!((marks(2), marks(3)), (vec![2.0, 4.0], vec![2.0, 4.0]));
    assert!(marks(4).is_empty(), "another kind of analysis");
    for bad in ["v(zz)", "", "v(a) FROM=1 .meas", "1", "\n.include x"] {
        assert!(
            trace(bad, &Data::Tran(&r)).is_err() || bad == "1",
            "{bad:?}"
        );
    }
}

#[test]
fn every_statement_on_a_known_curve() {
    for (text, want) in [
        ("MAX v(a)", 2.0),
        ("MIN v(a)", -2.0),
        ("PP v(a)", 4.0),
        ("MAX_AT v(a)", 1.0),
        ("MIN_AT v(a)", 4.0),
        ("INTEG v(a)", 3.0),
        ("AVG v(a)", 0.75),
        ("AVG v(a) FROM=0.5 TO=1", 1.5),
        ("AVG v(a) FROM=0.5 TO=0.5", 1.0),
        ("AVG v(a) TD=1 TO=2", 2.0),
        ("RMS v(a) TO=1", (4.0f64 / 3.0).sqrt()),
        ("RMS v(b)", 1.0),
        ("FIND v(a) AT=0.25", 0.5),
        ("FIND v(a,b) AT=0.25", -0.5),
        ("FIND v(0,a) AT=1", -2.0),
        ("FIND 'time*2' AT=1.5", 3.0),
        ("WHEN v(a)=1", 0.5),
        ("WHEN v(a) VAL=1 CROSS=2", 2.5),
        ("WHEN v(a)=1 FALL=1", 2.5),
        ("WHEN v(a)=1 CROSS=LAST", 2.5),
        ("WHEN v(a)=v(b) FALL=1", 2.5),
        ("WHEN v(a)=1 TD=1", 2.5),
        // Reaching a level counts, starting on it or leaving it does not.
        ("WHEN v(a)=2", 1.0),
        ("WHEN v(a)=0 CROSS=1", 3.0),
        ("FIND v(b) WHEN v(a)=1", 1.0),
        ("FIND par('v(a)*i(r1)') AT=1.5", 2.0),
        ("DERIV v(b) AT=1", 0.0),
        ("TRIG v(a)=1 RISE=1 TARG v(a)=1 FALL=1", 2.0),
        ("TRIG AT=1 TARG v(a) VAL=0 FALL=1", 2.0),
        ("TRIG v(a) VAL=1 FALL=1 TARG v(a) VAL=1 RISE=1", -2.0),
        ("PARAM='2^3'", 8.0),
    ] {
        let got = value(text);
        assert!((got - want).abs() < 1e-12, "{text}: {got} for {want}");
    }
}

#[test]
fn units_marks_and_limits() {
    for (text, unit) in [
        ("MAX v(a)", "V"),
        ("MAX_AT v(a)", "s"),
        ("AVG 'v(a)*i(r1)'", "W"),
        ("INTEG 'v(a)*i(r1)'", "J"),
        ("DERIV v(a) AT=0.5", "V/s"),
        ("AVG 'v(b)/2'", "V"),
        ("AVG '100*v(b)/v(b)'", ""),
        ("WHEN v(a)=1", "s"),
    ] {
        assert_eq!(one(text).unit, unit, "{text}");
    }
    let o = one("MAX v(a) LOW=1 HIGH='1+0.5'");
    assert_eq!((o.low, o.high, o.ok), (Some(1.0), Some(1.5), false));
    assert_eq!(o.marks[0].signal.as_deref(), Some("v(a)"));
    assert_eq!((o.marks[0].x, o.marks[0].y), (1.0, 2.0));
    assert!(one("MAX v(a) HIGH=2").ok);
    assert_eq!(one("MAX '2*v(a)'").marks[0].signal, None);
    // A failed measurement does not pass, limits or not.
    assert!(!one("WHEN v(a)=9 HIGH=2").ok);
}

#[test]
fn results_feed_later_statements_across_analyses() {
    let d = deck("t\nV1 in 0 SIN(0 1 1k) AC 1\nR1 in out 1k\nC1 out 0 100n\nR2 out 0 1meg\n.end")
        .unwrap();
    let script = parse(
        ".param vin=1 half='vin/2'\n.func twice(x) {2*x}\n\
         .ac dec 100 10 1meg ; the frequency response\n\
         .meas gain MAX vdb(out)\n\
         .meas ac corner WHEN vdb(out)='gain-3.0103' FALL=1 LOW=1.5k HIGH=1.7k\n\
         .meas ac lag FIND vp(out) AT=corner\n\
         .op\n.meas op rest FIND v(out)\n\
         .tran 1u 2m\n\
         .meas tran seen TRIG v(in) VAL=half RISE=1\n+ TARG v(out) VAL=half RISE=1\n\
         .meas product PARAM='twice(seen*corner)'\n\
         .dc V1 0 2 0.1\n.meas dc slope DERIV v(out) AT=1\n.meas dc at1 WHEN v(out)=1\n\
         .noise v(out) V1 dec 10 1 1meg\n\
         .meas noise low FIND onoise AT=10\n.meas noise all FIND onoise_total\n\
         .meas noise band INTEG 'onoise^2'\n.meas noise again PARAM='sqrt(band)'\n",
    )
    .unwrap();
    assert_eq!(script.runs.len(), 5);
    let got = run(&d.circuit, &script).unwrap();
    let get = |n: &str| got.iter().find(|o| o.name == n).unwrap();
    for o in &got {
        assert_eq!(o.error, None, "{}", o.name);
    }
    let corner = get("corner").value.unwrap();
    assert!((corner / 1591.55 - 1.0).abs() < 2e-3, "{corner}");
    assert!(get("corner").ok);
    assert!((get("lag").value.unwrap() + 45.0).abs() < 0.1);
    assert_eq!(get("lag").unit, "°");
    assert_eq!(get("rest").value.unwrap(), 0.0);
    let product = 2.0 * corner * get("seen").value.unwrap();
    assert_eq!(get("product").value.unwrap(), product);
    assert_eq!(get("product").unit, "");
    assert!((get("slope").value.unwrap() - 1.0 / 1.001).abs() < 1e-6);
    assert!((get("at1").value.unwrap() - 1.001).abs() < 1e-6);
    assert_eq!(get("at1").unit, "V");
    // kT/C over all frequencies: 0.2 mV in 100 nF.
    let (all, again) = (get("all").value.unwrap(), get("again").value.unwrap());
    assert!(
        (all / (1.380649e-23f64 * 300.15 / 1e-7).sqrt() - 1.0).abs() < 0.02,
        "{all}"
    );
    assert!((again / all - 1.0).abs() < 0.02, "{again} {all}");
    assert_eq!(
        (get("low").unit.as_str(), get("all").unit.as_str()),
        ("V/√Hz", "V")
    );
    assert_eq!(
        (get("band").unit.as_str(), get("again").unit.as_str()),
        ("V²", "V")
    );
}

#[test]
fn distortion_waits_for_the_steady_state() {
    let d = deck("t\nV1 in 0 SIN(0 1 1k)\nR1 in out 1k\nD1 out 0 dd\n.model dd D(IS=1e-14)\n.end")
        .unwrap();
    let script = parse(
        ".four 1k v(out)\n.meas four thd_out FIND thd(v(out)) HIGH=30\n\
         .meas four same PARAM='100*sqrt(mag(out,2)^2+mag(out,3)^2)/mag(out,1)'\n\
         .meas four mean FIND dc(v(out))\n.meas four turn FIND phase(v(out),1)\n\
         .meas four none FIND mag(v(out),40)",
    )
    .unwrap();
    let got = run(&d.circuit, &script).unwrap();
    let v = |k: usize| got[k].value.unwrap();
    assert!(v(0) > 5.0 && v(0) < 30.0 && got[0].ok, "{}", v(0));
    assert_eq!((got[0].unit.as_str(), got[1].unit.as_str()), ("%", ""));
    assert!(v(1) < v(0) && v(1) > 0.8 * v(0), "{} {}", v(1), v(0));
    assert!(v(2) < -0.05, "{}", v(2));
    assert!(v(3).abs() < 1.0);
    assert!(got[4].error.as_ref().unwrap().contains("from 1 to 9"));
}

#[test]
fn a_falling_sweep_counts_in_its_own_order() {
    let r = DcSweepResult {
        sweep: vec![4.0, 2.0, 1.0, 0.0],
        signals: BTreeMap::from([("v(a)".to_owned(), vec![-2.0, 2.0, 2.0, 0.0])]),
    };
    let get = |t: &str| on(Data::Dc(&r, Swept::Voltage), &format!(".meas dc x {t}")).remove(0);
    for (text, want) in [
        // Rises first, as the sweep goes from 4 V down.
        ("WHEN v(a)=1 RISE=1", 2.5),
        ("WHEN v(a)=1 FALL=1", 0.5),
        ("INTEG v(a)", 3.0),
        ("DERIV sweep AT=1", 1.0),
        ("AVG v(a) FROM=1 TO=2", 2.0),
        ("AVG v(a) FROM=2 TO=1", 2.0),
        ("MIN v(a) TO=1.5", 0.0),
        ("MAX_AT v(a)", 2.0),
        ("FIND v(a) AT=3", 0.0),
    ] {
        let o = get(text);
        assert_eq!(o.value, Some(want), "{text}: {:?}", o.error);
    }
    assert_eq!(get("INTEG v(a)").unit, "V²");
}

#[test]
fn phase_runs_on_below_half_a_turn() {
    // Three equal lags: -270° in the end.
    let d = deck(
        "t\nV1 in 0 AC 1\nR1 in a 1k\nC1 a 0 1n\nE1 b 0 a 0 1\nR2 b c 1k\nC2 c 0 1n\n\
         E2 d 0 c 0 1\nR3 d out 1k\nC3 out 0 1n\n.end",
    )
    .unwrap();
    let s = parse(
        ".ac dec 20 1k 1g\n.meas ac last FIND vp(out) AT=1g\n.meas ac turn WHEN vp(out)=-180",
    )
    .unwrap();
    let got = run(&d.circuit, &s).unwrap();
    assert!((got[0].value.unwrap() + 270.0).abs() < 0.1, "{:?}", got[0]);
    let f = 3f64.sqrt() / (2.0 * std::f64::consts::PI * 1e-6);
    assert!(
        (got[1].value.unwrap() / f - 1.0).abs() < 1e-3,
        "{:?}",
        got[1]
    );
}

#[test]
fn what_cannot_be_measured_says_why_and_the_rest_goes_on() {
    let got = on(
        Data::Tran(&ramp()),
        ".meas tran a WHEN v(a)=9\n.meas tran b PARAM='a*2'\n.meas tran c WHEN v(a)=1 RISE=2\n\
         .meas tran d FIND v(a) AT=5\n.meas tran e FIND v(nope) AT=1\n\
         .meas tran f MAX 'v(b)/v(a)'\n.meas tran g MAX 'v(b)/v(a)' FROM=1 TO=2\n\
         .meas tran h FIND vdb(a) AT=1\n.meas tran i AVG v(a) FROM=6\n\
         .meas tran j AVG v(a) FROM=2 TO=1\n.meas tran k WHEN v(a)=1 RISE=1.5\n.meas tran z MAX v(a)",
    );
    for (k, want) in [
        (0, "never crosses 9"),
        (1, "needs a"),
        (2, "only 1 time, not 2"),
        (3, "outside the result, which goes from 0s to 4s"),
        (4, "no signal v(nope); there are i(r1), v(a), v(b)"),
        (5, "zero"),
        (7, "need an AC analysis"),
        (8, "outside the result"),
        (9, "is after"),
        (10, "whole number"),
    ] {
        let e = got[k].error.as_deref().unwrap_or("none");
        assert!(e.contains(want), "{}: {e}", got[k].name);
        assert!(!e.contains("__q"), "{e}");
    }
    assert_eq!(got[6].value, Some(0.5));
    assert_eq!(got[11].value, Some(2.0));
}

#[test]
fn scripts_are_refused_with_their_line() {
    for (text, want) in [
        ("\n.meas tran", "line 2: a measurement needs a name"),
        (".meas tran x", "what to measure"),
        (".meas tran x TOP v(a)", "unknown measurement \"top\""),
        (".meas tran 1x MAX v(a)", "needs a name"),
        (".meas tran time MAX v(a)", "cannot be"),
        (".meas tran x-y MAX v(a)", "goes on with"),
        (
            ".meas tran x MAX v(a)\n.meas ac x MAX v(a)",
            "line 2: the name x is taken",
        ),
        (".param x=1\n.meas tran x MAX v(a)", "taken"),
        (".meas tran x MAX v(a", "is missing"),
        (".meas tran x MAX v(a))", "without its opening"),
        (".meas tran x MAX v(a,b,c)", "expected 1..=2 names"),
        (".meas tran x MAX v()", "expected 1..=2 names"),
        (
            ".meas tran x MAX foo(a)",
            "not yet supported: function foo()",
        ),
        (".meas tran x MAX thd(v(a))", "write `.meas four`"),
        (".meas tran x MAX onoise", "write `.meas noise`"),
        (".meas four x FIND v(a)", "thd(v(…))"),
        (".meas four x MAX thd(v(a))", "single values"),
        (".meas tran x MAX out", "a net is v(out)"),
        (".meas tran x MAX v(a) AT=1", "\"at\" does not fit here"),
        (".meas tran x MAX v(a) FROM", "FROM needs"),
        (".meas tran x MAX v(a) FROM=", "at the end"),
        (".meas tran x MAX v(a) FROM=1 FROM=2", "twice"),
        (".meas tran x MAX v(a) FROM=v(b)", "single value"),
        (".meas tran x FIND v(a)", "FIND needs"),
        (".meas tran x DERIV v(a)", "DERIV needs"),
        (".meas tran x WHEN v(a)", "needs a level"),
        (".meas tran x WHEN v(a)=1 RISE=1 FALL=1", "exclude"),
        (".meas tran x WHEN 1=2", "neither side"),
        (".meas tran x TRIG v(a)=1", "TARG"),
        (".meas tran x TRIG v(a)=1 TARG", "a signal at the end"),
        (".meas tran x PARAM='v(a)'", "FIND"),
        (".meas tran x PARAM=y", "unknown name \"y\""),
        (".meas tran x PARAM", "needs `="),
        ("R1 a 0 1k", "lines such as"),
        (".step r1 1 2 1", "not yet supported: .step"),
        (".temp 9999", "outside"),
        ("+ x", "continuation"),
    ] {
        let e = refused(text);
        assert!(e.contains(want), "{text:?}: {e}");
    }
    let many = ".op\n".repeat(MAX_RUNS + 1);
    assert!(refused(&many).contains("analyses"));
    let many: String = (0..=MAX_MEASURES)
        .map(|k| format!(".meas tran m{k} MAX v(a)\n"))
        .collect();
    assert!(refused(&many).contains("more than 256"));
    assert!(refused(&"*".repeat(MAX_SCRIPT_BYTES + 1)).contains("longer"));
    assert_eq!(parse("* nothing\n\n.end\njunk").unwrap().measures.len(), 0);
}

#[test]
fn hostile_text_never_panics() {
    let words = [
        ".meas",
        "tran",
        "ac",
        "x",
        "MAX",
        "WHEN",
        "TRIG",
        "TARG",
        "AT",
        "=",
        "v(a)",
        "v(",
        ")",
        "'",
        "{",
        "}",
        "par(",
        "LAST",
        "RISE",
        "1e999",
        "é",
        "\"",
        ",",
        "PARAM",
        "**",
        "\u{0}",
        "thd(v(a))",
        "\n",
        "+",
        "LOW",
        "-1",
        "FROM",
        "TO",
        "TD",
        "𝛺(",
    ];
    let mut seed = 1u64;
    let r = ramp();
    for _ in 0..20_000 {
        let mut text = String::from(".meas tran x ");
        for _ in 0..8 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            text.push_str(words[(seed >> 33) as usize % words.len()]);
            if seed >> 63 == 0 {
                text.push(' ');
            }
        }
        if let Ok(s) = parse(&text) {
            evaluate(&s, &|_| Ok(Data::Tran(&r)));
        }
        rename(&text, &str::to_owned, &str::to_owned);
    }
    // Empty results.
    let none = TranResult {
        time: vec![],
        signals: BTreeMap::from([("v(a)".to_owned(), vec![])]),
    };
    for t in [
        "MAX v(a)",
        "WHEN v(a)=1",
        "DERIV v(a) AT=0",
        "FIND v(a) AT=0",
        "AVG v(a)",
    ] {
        assert!(
            !on(Data::Tran(&none), &format!(".meas tran x {t}"))[0].ok,
            "{t}"
        );
    }
}

#[test]
fn heavy_scripts_stop_instead_of_running_on() {
    let n = 2_000;
    let r = TranResult {
        time: (0..n).map(f64::from).collect(),
        signals: BTreeMap::from([("v(a)".to_owned(), vec![1.0; n as usize])]),
    };
    let sum = vec!["v(a)"; 400].join("+");
    let text: String = (0..20)
        .map(|k| format!(".meas tran m{k} MAX '{sum}'\n"))
        .collect();
    let script = parse(&text).unwrap();
    let got = evaluate_within(&script, &|_| Ok(Data::Tran(&r)), 5_000_000);
    assert!(got[0].ok);
    let e = got.last().unwrap().error.as_deref().unwrap();
    assert!(e.contains("computes too much"), "{e}");
}

#[test]
fn renaming_reaches_nodes_and_parts_only() {
    let node = |n: &str| format!("n_{n}");
    let part = |n: &str| format!("p_{n}");
    assert_eq!(
        rename(
            ".meas tran x TRIG v(a, 0)=1 TARG i(r1)='vdb(b)*max(c,2)'",
            &node,
            &part
        ),
        ".meas tran x TRIG v(n_a,0)=1 TARG i(p_r1)='vdb(n_b)*max(c,2)'"
    );
    assert_eq!(
        rename("mag(v(a,b),3)+thd(i(v1))+dc(c)", &node, &part),
        "mag(v(n_a,n_b),3)+thd(i(p_v1))+dc(n_c)"
    );
}

#[test]
fn a_deck_keeps_its_cards_with_what_they_need() {
    let text = "t\n.param vdd=5 r=1k unused=3\n.func half(x) {x/2}\nV1 in 0 PULSE(0 5 0 1u 1u 1m 2m)\n\
                R1 in out {r}\nC1 out 0 100n\n.tran 1u 1m\n\
                .MEAS TRAN half_way WHEN v(out)='half(vdd)'\n+ RISE=1\n.end";
    let d = deck(text).unwrap();
    assert!(d.measures.contains(".param vdd=5e0\n"), "{}", d.measures);
    assert!(!d.measures.contains("unused"));
    let s = parse(&format!(".tran 1u 1m\n{}", d.measures)).unwrap();
    let v = run(&d.circuit, &s).unwrap()[0].value.unwrap();
    assert!((v / (1e-4 * 2f64.ln()) - 1.0).abs() < 0.01, "{v}");
    // A card that does not read is refused in its own line.
    let e = deck(&text.replace("RISE=1", "RISE="))
        .unwrap_err()
        .to_string();
    assert!(e.contains("line 8:"), "{e}");
}
