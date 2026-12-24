//! `pcb.export_ipc2581` through the command registry (D54). What the file
//! holds is tested next to the writer, in `cc_pcb_geom::ipc2581`.

use crate::{Registry, Session};
use serde_json::{Value, json};

fn call(s: &mut Session, id: &str, p: Value) -> Value {
    Registry::builtin()
        .call(s, id, &p)
        .unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn routed(example: &str) -> Session {
    let mut s = Session::new();
    call(&mut s, "document.load_example", json!({ "name": example }));
    call(&mut s, "pcb.update_from_schematic", json!({}));
    call(&mut s, "pcb.autoroute", json!({}));
    s
}

/// The lines between `<tag name="...">` and its end.
fn element<'a>(xml: &'a str, start: &str, end: &str) -> &'a str {
    let from = xml.find(start).unwrap_or_else(|| panic!("no {start}"));
    let len = xml[from..].find(end).unwrap();
    &xml[from..from + len]
}

/// Guide exercise 37.
#[test]
fn the_ipc2581_exercise_matches_the_guide() {
    let mut s = routed("ce_amplifier");
    call(&mut s, "pcb.add_pour", json!({ "net": "0" }));
    let before = s.doc.clone();
    let out = call(
        &mut s,
        "pcb.export_ipc2581",
        json!({ "date": "2026-12-24T09:30:00Z", "revision": "A" }),
    );
    assert_eq!(s.doc, before);
    for (key, n) in [
        ("components", 8),
        ("packages", 4),
        ("nets", 6),
        ("holes", 17),
        ("bom_lines", 7),
        ("unrouted", 0),
        ("violations", 0),
        ("outdated", 0),
    ] {
        assert_eq!(out[key], n, "{key}");
    }
    assert_eq!(out["layers"].as_array().unwrap().len(), 10);
    assert_eq!(out["warnings"], json!([]));
    let xml = out["xml"].as_str().unwrap();
    assert_eq!(out["bytes"], xml.len());
    // Step 3: what the guide has the reader find.
    let gnd = element(xml, "<LogicalNet name=\"GND\"", "</LogicalNet>");
    assert_eq!(gnd.matches("<PinRef ").count(), 4);
    for r in ["R2", "RE", "V1", "V2"] {
        assert!(gnd.contains(&format!("componentRef=\"{r}\" pin=\"2\"")));
    }
    let q1 = element(xml, "<Component refDes=\"Q1\"", "</Component>");
    assert!(q1.contains("packageRef=\"TO-92\"") && q1.contains("layerRef=\"TOP\""));
    let stack = element(xml, "<Stackup name", "</Stackup>");
    assert!(stack.contains("overallThickness=\"1.6\"") && stack.contains("thickness=\"0.035\""));
    let rc = element(xml, "resistor 4.7k AXIAL-10.16", "</BomItem>");
    assert!(rc.contains("quantity=\"1\"") && rc.contains("<RefDes name=\"RC\""));
    // The two sources are the two screw terminals their wires go to.
    let terminals = element(xml, "\"TERMINAL-2\" quantity=\"2\"", "</BomItem>");
    assert!(terminals.contains("name=\"V1\"") && terminals.contains("name=\"V2\""));

    // Step 4: on the bottom the part is mirrored.
    call(
        &mut s,
        "pcb.place",
        json!({ "ref": "Q1", "side": "bottom", "rotation": 90 }),
    );
    let out = call(&mut s, "pcb.export_ipc2581", json!({}));
    let xml = out["xml"].as_str().unwrap();
    let q1 = element(xml, "<Component refDes=\"Q1\"", "</Component>");
    assert!(q1.contains("<Xform rotation=\"270\" mirror=\"true\"/>") && q1.contains("\"BOTTOM\""));
    assert!(xml.contains("origination=\"1980-01-01T00:00:00Z\""));
    assert!(!out["warnings"].as_array().unwrap().is_empty());

    // Step 5: the schematic went on without the board.
    call(&mut s, "edit.undo", json!({}));
    call(
        &mut s,
        "schematic.set_value",
        json!({ "ref": "RC", "value": "5.6k" }),
    );
    let out = call(&mut s, "pcb.export_ipc2581", json!({}));
    assert_eq!(out["outdated"], 1);
    assert!(out["warnings"][0].as_str().unwrap().contains("schematic"));
}

#[test]
fn surface_mount_parts_on_both_sides() {
    let mut s = Session::new();
    call(
        &mut s,
        "document.load_example",
        json!({ "name": "ce_amplifier" }),
    );
    for r in ["R1", "R2", "RC", "RE", "C1"] {
        call(
            &mut s,
            "schematic.set_footprint",
            json!({ "ref": r, "footprint": "CHIP-0805" }),
        );
    }
    call(
        &mut s,
        "schematic.set_footprint",
        json!({ "ref": "Q1", "footprint": "SOT-23" }),
    );
    call(&mut s, "pcb.update_from_schematic", json!({}));
    for (k, r) in ["Q1", "R1", "R2", "RC"].iter().enumerate() {
        call(
            &mut s,
            "pcb.place",
            json!({ "ref": r, "side": "bottom", "rotation": 90 * k }),
        );
    }
    call(&mut s, "pcb.autoroute", json!({}));
    let out = call(&mut s, "pcb.export_ipc2581", json!({}));
    let xml = out["xml"].as_str().unwrap();
    let paste = |layer: &str| {
        element(
            xml,
            &format!("<LayerFeature layerRef=\"{layer}\""),
            "</LayerFeature>",
        )
        .matches("<Pad ")
        .count()
    };
    assert_eq!(paste("BOTTOM_PASTE"), 3 + 3 * 2);
    assert_eq!(paste("TOP_PASTE"), 2 * 2);
    assert_eq!(xml.matches("mirror=\"true\"").count(), 4);
    // Vias of the router are holes too, beside the terminals' four.
    assert_eq!(out["holes"], 4 + s.doc.board.vias.len());
}

#[test]
fn the_file_is_written_and_bad_requests_are_refused() {
    let reg = Registry::builtin();
    let mut s = routed("sheet_filter");
    let path = std::env::temp_dir().join(format!("cc-ipc2581-{}.xml", std::process::id()));
    let shown = path.to_string_lossy().into_owned();
    let out = call(&mut s, "pcb.export_ipc2581", json!({ "path": shown }));
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(out["bytes"], text.len());
    assert!(out.get("xml").is_none());
    // Parts on sheets keep their paths.
    assert!(text.contains("<Component refDes=\"SH1.R1\""));
    for p in [
        json!({ "date": "yesterday" }),
        json!({ "date": "2026-02-30T00:00:00Z" }),
        json!({ "revision": "" }),
        json!({ "revision": "x".repeat(41) }),
        json!({ "path": "/nonexistent-dir/x.xml" }),
        json!({ "mode": "full" }),
    ] {
        assert!(reg.call(&mut s, "pcb.export_ipc2581", &p).is_err(), "{p}");
    }
    let err = reg
        .call(&mut Session::new(), "pcb.export_ipc2581", &json!({}))
        .unwrap_err();
    assert!(err.to_string().contains("outline"), "{err}");
}
