//! Differential "golden" tests against ngspice reference output.
//!
//! Each `tests/golden/<name>.cir` netlist is simulated by CircuitCraft and
//! compared with `<name>.ngspice.txt`, produced by
//! `scripts/regen-spice-goldens.sh` (ngspice used as a black box only).
//! Tolerance is the absolute voltage error given by `* golden-tol:` in the
//! netlist. Our samples are linearly interpolated onto ngspice's time points.

// Integration-test file: helpers outside #[test] fns may panic on bad fixtures.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use circuitcraft_spice_core::netlist::{Directive, parse};
use circuitcraft_spice_core::{run_op, run_tran};
use std::path::Path;

struct Reference {
    columns: Vec<String>,
    rows: Vec<Vec<f64>>,
}

fn load_reference(path: &Path) -> Reference {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut lines = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty());
    let columns = lines
        .next()
        .unwrap()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let rows = lines
        .map(|l| l.split_whitespace().map(|v| v.parse().unwrap()).collect())
        .collect();
    Reference { columns, rows }
}

fn tolerance(netlist: &str) -> f64 {
    netlist
        .lines()
        .find_map(|l| l.strip_prefix("* golden-tol:"))
        .map(|v| v.trim().parse().unwrap())
        .expect("netlist must declare `* golden-tol:`")
}

#[test]
fn matches_ngspice_goldens() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut checked = 0;
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for cir in entries
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "cir"))
    {
        let name = cir.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&cir).unwrap();
        let tol = tolerance(&text);
        let netlist = parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let reference = load_reference(&cir.with_extension("ngspice.txt"));
        let mut worst = (0.0_f64, String::new());
        match netlist.analyses.first() {
            Some(Directive::Op) => {
                let op = run_op(&netlist.circuit).unwrap();
                let row = &reference.rows[0];
                for (col, expected) in reference.columns.iter().zip(row).skip(1) {
                    let node = col.trim_start_matches("v(").trim_end_matches(')');
                    let got = op.node_voltages[node];
                    let err = (got - expected).abs();
                    if err > worst.0 {
                        worst = (err, col.clone());
                    }
                }
            }
            Some(Directive::Tran(spec)) => {
                let tran = run_tran(&netlist.circuit, spec).unwrap();
                for row in &reference.rows {
                    let t = row[0];
                    for (col, expected) in reference.columns.iter().zip(row).skip(1) {
                        let got = tran
                            .sample(col, t)
                            .unwrap_or_else(|| panic!("{name}: no signal {col}"));
                        let err = (got - expected).abs();
                        if err > worst.0 {
                            worst = (err, format!("{col} @ t={t:e}"));
                        }
                    }
                }
            }
            other => panic!("{name}: unsupported golden analysis {other:?}"),
        }
        println!(
            "{name}: worst abs error {:.3e} at {} (tol {tol:e})",
            worst.0, worst.1
        );
        assert!(
            worst.0 <= tol,
            "{name}: error {:.3e} at {} exceeds {tol:e}",
            worst.0,
            worst.1
        );
        checked += 1;
    }
    assert!(
        checked >= 4,
        "expected at least 4 golden netlists, found {checked}"
    );
}
