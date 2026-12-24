//! Values of their own for the parts behind a sheet block (D52).

use crate::{Registry, Session};
use serde_json::{Value, json};

fn call(s: &mut Session, id: &str, p: Value) -> Value {
    Registry::builtin()
        .call(s, id, &p)
        .unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn fails(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc.clone();
    let e = Registry::builtin().call(s, id, &p).unwrap_err().to_string();
    assert!(s.doc == before, "{id} changed the document: {e}");
    e
}

fn bank() -> Session {
    let mut s = Session::new();
    call(
        &mut s,
        "document.load_example",
        json!({ "name": "filter_bank" }),
    );
    s
}

fn set(s: &mut Session, r: &str, value: &str) {
    call(
        s,
        "schematic.set_value",
        json!({ "ref": r, "value": value }),
    );
}

fn value(s: &Session, path: &str) -> String {
    let c = s.doc.schematic.component_at(path).unwrap();
    c.value.clone().unwrap_or_default()
}

fn floats(v: &Value) -> Vec<f64> {
    let list = v.as_array().unwrap();
    list.iter().map(|x| x.as_f64().unwrap()).collect()
}

/// Frequency and height (dB) of the three outputs' peaks, the frequency
/// between the sweep's points.
fn peaks(s: &mut Session) -> [(f64, f64); 3] {
    let ac = call(
        s,
        "sim.run_ac",
        json!({ "sweep": "dec", "points": 50, "fstart": 10.0, "fstop": 1e5 }),
    );
    let f = floats(&ac["freq"]);
    ["v(low)", "v(mid)", "v(high)"].map(|sig| {
        let db = floats(&ac["signals"][sig]["mag_db"]);
        let k = (1..db.len() - 1)
            .max_by(|a, b| db[*a].total_cmp(&db[*b]))
            .unwrap();
        // The vertex of the parabola through the highest three points.
        let (a, b, c) = (db[k - 1], db[k], db[k + 1]);
        let x = 0.5 * (a - c) / (a - 2.0 * b + c);
        (f[k] * (f[k + 1] / f[k]).powf(x), b - 0.25 * (a - c) * x)
    })
}

#[test]
fn filter_bank_example_matches_ngspice() {
    let mut s = bank();
    let run = crate::examples::info("filter_bank").unwrap();
    let res = call(&mut s, run.command, run.params.clone());
    let text = std::fs::read_to_string(format!(
        "{}/../spice-core/tests/golden/filter_bank_parts.ngspice.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let header: Vec<&str> = lines.next().unwrap().split_whitespace().collect();
    let rows: Vec<Vec<f64>> = lines
        .map(|l| l.split_whitespace().map(|v| v.parse().unwrap()).collect())
        .collect();
    for sig in run.signals {
        let col = header.iter().position(|h| h == sig).unwrap();
        let db = floats(&res["signals"][*sig]["mag_db"]);
        assert_eq!(db.len(), rows.len());
        for (d, r) in db.iter().zip(&rows) {
            let want = 20.0 * r[col].hypot(r[col + 1]).log10();
            assert!((d - want).abs() < 1e-5, "{sig} at {}: {d} {want}", r[0]);
        }
    }
    assert_eq!(call(&mut s, "verify.erc", json!({}))["findings"], json!([]));
    // The deck has every place's own values.
    let deck = call(&mut s, "document.export_spice", json!({}))["netlist"].clone();
    let mut t = Session::new();
    call(&mut t, "document.import_spice", json!({ "netlist": deck }));
    for (a, b) in peaks(&mut s).iter().zip(peaks(&mut t)) {
        assert!((a.0 / b.0 - 1.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
    }
}

/// Guide exercise 35: the numbers it gives.
#[test]
fn the_own_values_exercise_matches_the_guide() {
    let mut s = bank();
    let close = |got: [(f64, f64); 3], hz: [f64; 3], db: f64| {
        for ((f, h), want) in got.into_iter().zip(hz) {
            assert!((f / want - 1.0).abs() < 0.006, "{got:?}");
            assert!((h - db).abs() < 0.03, "{got:?}");
        }
    };
    close(peaks(&mut s), [99.6, 996.0, 9960.0], 0.54);
    // One block alone.
    set(&mut s, "SH2.C1", "4.7n");
    set(&mut s, "SH2.C2", "4.7n");
    close(peaks(&mut s), [99.6, 2119.0, 9960.0], 0.54);
    // The sheet: every block, whatever it has of its own elsewhere.
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "R2", "value": "1.2k", "sheet": "band" }),
    );
    close(peaks(&mut s), [147.1, 3130.0, 14710.0], 0.54);
    // Back to the sheet's capacitors.
    let out = call(
        &mut s,
        "schematic.clear_own_values",
        json!({ "ref": "SH2" }),
    );
    assert_eq!(out["cleared"], json!(["SH2.C1", "SH2.C2"]));
    close(peaks(&mut s), [147.1, 1471.0, 14710.0], 0.54);
}

/// Guide exercise 36: the netlist's lines and the numbers it gives.
#[test]
fn the_netlist_exercise_matches_the_guide() {
    let mut s = bank();
    let lines = |s: &mut Session, flat: bool| -> Vec<String> {
        let out = call(s, "document.export_spice", json!({ "flat": flat }));
        let deck = out["netlist"].as_str().unwrap();
        deck.lines().map(str::to_owned).collect()
    };
    let cards = |lines: &[String]| {
        let card = |l: &&String| l.starts_with(|c: char| c.is_ascii_lowercase());
        lines.iter().skip(1).filter(card).count()
    };
    let first = lines(&mut s, false);
    assert_eq!((cards(&first), cards(&lines(&mut s, true))), (13, 22));
    let has = |l: &[String], line: &str| assert!(l.iter().any(|x| x == line), "{line} {l:#?}");
    has(&first, "xsh1 in low band c1=1e-7 c2=1e-7");
    has(&first, "xsh2 in mid band");
    has(&first, ".subckt band in out params: c1=1e-8 c2=1e-8");
    has(&first, "r2 n1 0 2.7e3");
    // One block: its card. No block has the sheet's value any more, which
    // stays the default.
    set(&mut s, "SH2.C1", "4.7n");
    set(&mut s, "SH2.C2", "4.7n");
    let changed = |old: &[String], new: &[String]| -> Vec<String> {
        assert_eq!(old.len(), new.len());
        let pairs = old.iter().zip(new).filter(|(a, b)| a != b);
        pairs.map(|(_, b)| b.clone()).collect()
    };
    let second = lines(&mut s, false);
    assert_eq!(
        changed(&first, &second),
        ["xsh2 in mid band c1=4.7e-9 c2=4.7e-9"]
    );
    // The sheet: one line of the definition.
    let everywhere = json!({ "ref": "R2", "value": "1.2k", "sheet": "band" });
    call(&mut s, "schematic.set_value", everywhere);
    let third = lines(&mut s, false);
    assert_eq!(changed(&second, &third), ["r2 n1 0 1.2e3"]);
    // Another value that differs: another parameter.
    set(&mut s, "SH1.R2", "2.7k");
    let fourth = lines(&mut s, false);
    assert_eq!(
        changed(&third, &fourth),
        [
            "xsh1 in low band c1=1e-7 c2=1e-7 r2=2.7e3",
            ".subckt band in out params: c1=1e-8 c2=1e-8 r2=1.2e3",
            "r2 n1 0 {r2}"
        ]
    );
    let here = peaks(&mut s);
    for ((f, _), want) in here.iter().zip([99.6, 3130.0, 14710.0]) {
        assert!((f / want - 1.0).abs() < 0.006, "{here:?}");
    }
    // Opened again, the deck is the same filter.
    let deck = fourth.join("\n");
    call(&mut s, "document.import_spice", json!({ "netlist": deck }));
    for (a, b) in here.iter().zip(peaks(&mut s)) {
        assert!((a.0 / b.0 - 1.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
    }
}

#[test]
fn own_values_are_listed_undone_and_cleared() {
    let mut s = bank();
    let parts = |s: &mut Session| -> Vec<Value> {
        let out = call(s, "schematic.list_own_values", json!({}));
        out["parts"].as_array().unwrap().clone()
    };
    assert_eq!(parts(&mut s).len(), 4);
    assert_eq!(
        parts(&mut s)[0],
        json!({ "ref": "SH1.C1", "on": null, "kind": "capacitor",
                "own": { "value": "100n" }, "sheet": { "value": "10n" } })
    );
    let out = call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "SH1.C1", "params": { "tol": 5, "ic": 1 } }),
    );
    assert_eq!(out["component"]["value"], "100n");
    assert_eq!(out["component"]["params"]["tol"], 5.0);
    assert_eq!(
        parts(&mut s)[0]["sheet"],
        json!({ "value": "10n", "params": { "ic": null, "tol": null } })
    );
    let clear = |s: &mut Session, p: Value| call(s, "schematic.clear_own_values", p);
    clear(&mut s, json!({ "ref": "SH1.C1", "field": "tol" }));
    clear(&mut s, json!({ "ref": "SH1.C1", "field": "value" }));
    assert_eq!(parts(&mut s)[0]["own"], json!({ "params": { "ic": 1.0 } }));
    assert_eq!(value(&s, "SH1.C1"), "10n");
    call(&mut s, "edit.undo", json!({}));
    assert_eq!(value(&s, "SH1.C1"), "100n");
    let e = fails(
        &mut s,
        "schematic.clear_own_values",
        json!({ "ref": "SH2" }),
    );
    assert!(e.contains("no values of its own"), "{e}");
    // The inspection says which blocks differ.
    let seen = call(&mut s, "design.inspect", json!({}));
    let block = |r: &str| {
        let all = seen["components"].as_array().unwrap();
        all.iter().find(|c| c["ref"] == r).unwrap().clone()
    };
    assert_eq!(block("SH1")["own"], json!(["C1", "C2"]));
    assert!(block("SH2").get("own").is_none());
    // What cannot differ, and what is not there.
    for (id, p) in [
        (
            "schematic.set_value",
            json!({ "ref": "SH1.PORT1", "value": "A" }),
        ),
        (
            "schematic.set_value",
            json!({ "ref": "SH1.C9", "value": "1n" }),
        ),
        (
            "schematic.set_value",
            json!({ "ref": "SH1.C1", "value": "abc" }),
        ),
        (
            "schematic.set_value",
            json!({ "ref": "SH1.C1", "params": { "bf": 1 } }),
        ),
        (
            "schematic.set_value",
            json!({ "ref": "SH1.C1", "source": { "type": "dc", "value": 1 } }),
        ),
        (
            "schematic.clear_own_values",
            json!({ "ref": "SH1.C1", "field": "x" }),
        ),
        ("schematic.clear_own_values", json!({ "ref": "SH9" })),
        ("schematic.clear_own_values", json!({ "ref": "V1" })),
        ("schematic.toggle", json!({ "ref": "SH1.C1" })),
        ("design.inspect", json!({ "place": "SH9" })),
        ("design.inspect", json!({ "place": "SH1", "sheet": "band" })),
    ] {
        fails(&mut s, id, p);
    }
}

#[test]
fn a_block_that_opens_another_sheet_starts_afresh() {
    let mut s = bank();
    call(
        &mut s,
        "schematic.add_sheet",
        json!({ "name": "other", "left": ["IN"], "right": ["OUT"] }),
    );
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "SH1", "value": "other" }),
    );
    assert!(s.doc.schematic.components["SH1"].own.is_empty());
    assert_eq!(s.doc.schematic.components["SH3"].own.len(), 2);
}

#[test]
fn moving_parts_onto_a_sheet_keeps_every_places_values() {
    let mut s = bank();
    let before = peaks(&mut s);
    // Inside the sheet: C1 and C2 go one level down.
    call(
        &mut s,
        "schematic.make_sheet",
        json!({ "refs": ["C1", "C2", "R2"], "name": "tank", "sheet": "band" }),
    );
    assert_eq!(value(&s, "SH1.SH1.C1"), "100n");
    assert_eq!(value(&s, "SH2.SH1.C1"), "10n");
    let after = peaks(&mut s);
    // Around it: the blocks take their values along.
    call(
        &mut s,
        "schematic.make_sheet",
        json!({ "refs": ["SH1", "SH2", "SH3"], "name": "bank" }),
    );
    let block = s.doc.schematic.sheet_instances("bank", 9);
    assert_eq!(block.len(), 1);
    assert_eq!(value(&s, &format!("{}.SH3.SH1.C2", block[0])), "1n");
    for got in [after, peaks(&mut s)] {
        for (a, b) in before.iter().zip(got) {
            assert!((a.0 / b.0 - 1.0).abs() < 1e-6, "{before:?} {got:?}");
        }
    }
}

#[test]
fn parts_list_board_print_and_sweep_know_each_place() {
    let mut s = bank();
    let bom = call(&mut s, "design.bom", json!({}));
    let caps: Vec<(String, u64)> = bom["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["kind"] == "capacitor")
        .map(|r| {
            (
                r["value"].as_str().unwrap().to_owned(),
                r["quantity"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(caps.len(), 3, "{bom}");
    assert!(caps.iter().all(|(_, n)| *n == 2), "{caps:?}");
    call(&mut s, "pcb.update_from_schematic", json!({}));
    assert!(s.doc.board.placement("SH3.C1").is_some());
    // A page per kind of place.
    let options = crate::print::PrintOptions {
        lang: cc_i18n::Lang::Tr,
        parts_list: false,
        monochrome: false,
        include_sources: false,
    };
    let pages = |s: &Session| crate::print::print(&s.doc, &options).unwrap().pages;
    assert_eq!(pages(&s), 4);
    set(&mut s, "SH3.C1", "100n");
    set(&mut s, "SH3.C2", "100n");
    assert_eq!(pages(&s), 3);
    // The inspection of a place has its values, that of the sheet not.
    let c1 = |s: &mut Session, p: Value| {
        let seen = call(s, "design.inspect", p);
        let all = seen["components"].as_array().unwrap();
        all.iter().find(|c| c["ref"] == "C1").unwrap()["value"].clone()
    };
    assert_eq!(c1(&mut s, json!({ "sheet": "band" })), "10n");
    assert_eq!(c1(&mut s, json!({ "place": "SH1" })), "100n");
    let out = call(
        &mut s,
        "sim.step",
        json!({ "ref": "SH1.C1", "values": [1e-7, 2e-7], "analysis": "sim.run_ac",
                "params": { "fstart": 10, "fstop": 1e4, "points": 10 }, "signals": ["v(low)"] }),
    );
    assert_eq!(out["steps"].as_array().unwrap().len(), 2);
}

#[test]
fn documents_keep_own_values() {
    let mut s = bank();
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "SH2.R1", "params": { "tol": 1 } }),
    );
    let text = s.doc.to_json().unwrap();
    assert_eq!(cc_doc::Document::from_json(&text).unwrap(), s.doc);
    // A file with values for a part there is not is refused.
    let bad = text.replace(
        "\"C1\": {\n            \"value\": \"100n\"",
        "\"C7\": {\n            \"value\": \"100n\"",
    );
    assert_ne!(bad, text);
    assert!(cc_doc::Document::from_json(&bad).is_err());
}
