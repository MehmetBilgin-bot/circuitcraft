//! Explanations of errors in the interface's language.

use super::Tab;
use super::headless::Headless;
use cc_i18n::Lang;
use serde_json::json;

/// The errors in the log since `from` lines, without their beginner hints.
fn errors(w: &Headless, from: usize) -> Vec<String> {
    let lines = w.app.log.iter().skip(from);
    lines
        .filter(|l| !l.ok && !l.hint)
        .map(|l| l.text.clone())
        .collect()
}

#[test]
fn the_log_explains_errors_in_the_language_of_the_interface() {
    let said = |lang: Lang| {
        let mut w = Headless::speaking(lang);
        for (id, params) in [
            (
                "schematic.set_value",
                json!({ "ref": "R1", "value": "abc" }),
            ),
            ("schematic.remove_component", json!({ "ref": "R99" })),
            ("pcb.set_rules", json!({ "min_clearance": 50.0 })),
        ] {
            w.app.exec(id, params);
        }
        w.app.console = "sim.run_op {".into();
        w.app.run_console();
        errors(&w, 0)
    };
    // The category stands once, in brackets.
    assert_eq!(
        said(Lang::En),
        [
            "error schematic.set_value [invalid parameters]: cannot parse engineering value \"abc\": invalid number",
            "error schematic.remove_component [document]: not found: component R99",
            "error pcb.set_rules [invalid parameters]: $.min_clearance: must be <= 10",
            "invalid JSON parameters: EOF while parsing an object at line 1 column 1",
        ]
    );
    let tr = said(Lang::Tr);
    for (line, part) in tr.iter().zip([
        "[geçersiz parametre]: \"abc\"",
        "[belge]: bulunamadı",
        "min_clearance: <= 10 olmalı",
        "geçersiz JSON parametreleri: metin erken bitiyor",
    ]) {
        assert!(line.contains(part), "{line}");
    }
    assert_eq!(tr.len(), 4);
}

#[test]
fn a_faulty_script_is_explained_with_its_line_and_again_in_another_language() {
    let mut w = Headless::speaking(Lang::Tr);
    w.app.tab = Tab::Measure;
    w.app.measure.text = ".op\n.meas op x find q(out)".into();
    w.frame(vec![]);
    let tr = w.frame(vec![]);
    assert!(
        tr.contains("2. satır: henüz desteklenmiyor: q() işlevi"),
        "{tr}"
    );
    w.app.set_language(Lang::En);
    w.frame(vec![]);
    let en = w.frame(vec![]);
    assert!(
        en.contains("Line 2: not yet supported: function q()"),
        "{en}"
    );
}

#[test]
fn the_assembler_explains_its_errors_in_turkish() {
    let mut w = Headless::speaking(Lang::Tr);
    w.app.tab = Tab::Mcu;
    let source = "ldi r5, 1\nrjmp nowhere\n";
    w.app
        .mcu_open_source(cc_engine::ChipKind::Atmega328p, source.into());
    w.app.mcu_load();
    let texts = w.frame(vec![]);
    for line in [
        "Satır 1: bu komut r16..r31 saklayıcılarını alır, r5 olmaz",
        "Satır 2: bilinmeyen sembol `nowhere`",
    ] {
        assert!(texts.contains(line) && w.logged(line), "{texts}");
    }
}

#[test]
fn the_board_check_and_the_netlist_window_explain_in_turkish() {
    let mut w = Headless::speaking(Lang::Tr);
    w.app.exec("pcb.update_from_schematic", json!({}));
    w.app.exec("pcb.set_rules", json!({ "min_clearance": 5.0 }));
    let from = w.app.log.len();
    w.app.pcb_check();
    let found = errors(&w, from);
    // A part without wires keeps the design from having a netlist.
    w.app.exec(
        "schematic.add_component",
        json!({ "kind": "resistor", "value": "1k", "x": 40, "y": 40 }),
    );
    w.app.open_netlist();
    w.frame(vec![]);
    let texts = w.frame(vec![]);
    w.app.set_language(Lang::En);
    w.frame(vec![]);
    let english = w.frame(vec![]);
    assert!(
        found
            .iter()
            .any(|l| l
                == "Aralık: C1.1 (out) ile C1.2 (0) arasındaki bakır aralığı 0.900 mm < 5.000 mm"),
        "{found:#?}"
    );
    let why = "Bu tasarımın henüz netlist'i yok: R2.1 pini bağlı değil";
    assert!(texts.contains(why), "{texts}");
    let why = "No netlist for this design yet: pin R2.1 is not connected";
    assert!(english.contains(why), "{english}");
}

/// Exercise 44 of the guide quotes these lines.
#[test]
fn the_messages_of_the_guide() {
    let mut w = Headless::speaking(Lang::Tr);
    let loose = json!({ "kind": "resistor", "value": "1k" });
    w.app.exec("schematic.add_component", loose);
    let from = w.app.log.len();
    w.app.exec("sim.run_tran", json!({ "tstop": 5e-3 }));
    let line = "hata  sim.run_tran [geçersiz parametre]: R2.1 pini bağlı değil";
    assert_eq!(errors(&w, from), [line]);

    let script = |last: &str| format!(".tran 10u 5m\n.meas tran vmax max v(out)\n{last}\n");
    w.app.tab = Tab::Measure;
    w.app.measure.text = script(".meas tran t find q(out)");
    w.frame(vec![]);
    let texts = w.frame(vec![]);
    let line = "3. satır: henüz desteklenmiyor: q() işlevi";
    assert!(texts.contains(line), "{texts}");
    w.app.set_language(Lang::En);
    w.frame(vec![]);
    let texts = w.frame(vec![]);
    assert!(
        texts.contains("Line 3: not yet supported: function q()"),
        "{texts}"
    );
    let good = script(".meas tran t find v(out) at=1m");
    assert!(cc_engine::parse_measure_script(&good).is_ok());
}
