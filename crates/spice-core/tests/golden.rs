//! Differential "golden" tests against ngspice reference output.
//!
//! Each `tests/golden/<name>.cir` netlist is simulated by CircuitCraft and
//! compared with `<name>.ngspice.txt`, produced by
//! `scripts/regen-spice-goldens.sh` (ngspice used as a black box only).
//! Tolerance is the absolute voltage error given by `* golden-tol:` in the
//! netlist; device-current columns (`i(x)`, from `* golden-currents:`) use the
//! absolute current error `* golden-itol:` (`.tran` and `.dc`), beyond an
//! optional relative allowance `* golden-irel:`; for `.noise` decks
//! `* golden-tol:` is a relative error, for `.four` decks an error against
//! the fundamental, for `.meas` decks a relative error of each measurement.
//! Our samples are linearly interpolated onto ngspice's time points.

// Integration-test file: helpers outside #[test] fns may panic on bad fixtures.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use circuitcraft_spice_core::fourier::FourierSpec;
use circuitcraft_spice_core::include::Source;
use circuitcraft_spice_core::measure;
use circuitcraft_spice_core::netlist::{Directive, Netlist, analysis_card, parse_with};
use circuitcraft_spice_core::{
    Circuit, run_ac, run_dc_sweep, run_fourier, run_noise, run_op, run_tran,
};
use std::path::{Path, PathBuf};

/// `.include`/`.lib` files of the golden decks, relative to the including
/// file (as ngspice reads them).
struct GoldenFiles(PathBuf);

impl Source for GoldenFiles {
    fn read(&mut self, from: Option<&str>, path: &str) -> Result<(String, String), String> {
        let dir = from
            .and_then(|f| Path::new(f).parent())
            .map_or_else(PathBuf::new, Path::to_path_buf);
        let name = dir.join(path).to_string_lossy().replace('\\', "/");
        let text =
            std::fs::read_to_string(self.0.join(&name)).map_err(|e| format!("{name}: {e}"))?;
        Ok((name, text))
    }
}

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

/// Optional relative part of the current tolerance (`* golden-irel:`): a
/// current passes when `|err| <= irel·|expected| + itol`, for sweeps that
/// span many decades of current.
fn relative_current_tolerance(netlist: &str) -> f64 {
    netlist
        .lines()
        .find_map(|l| l.strip_prefix("* golden-irel:"))
        .map_or(0.0, |v| v.trim().parse().expect("golden-irel"))
}

fn current_tolerance(netlist: &str) -> Option<f64> {
    netlist
        .lines()
        .find_map(|l| l.strip_prefix("* golden-itol:"))
        .map(|v| v.trim().parse().unwrap())
}

/// Device-current columns: `i(r1)`, `ic(q1)`, `ib(q1)` ...
fn is_current(col: &str) -> bool {
    col.starts_with('i')
}

fn check_currents(name: &str, worst_i: (f64, String), itol: Option<f64>) {
    if worst_i.1.is_empty() {
        return;
    }
    let itol = itol.unwrap_or_else(|| panic!("{name}: currents need `* golden-itol:`"));
    eprintln!(
        "{name}: worst current error {:.3e} A at {} (itol {itol:e})",
        worst_i.0, worst_i.1
    );
    assert!(
        worst_i.0 <= itol,
        "{name}: current error {:e} > {itol:e} at {}",
        worst_i.0,
        worst_i.1
    );
}

/// `.four` decks: each harmonic as a vector (magnitude and phase) within
/// `tol` of the fundamental's magnitude, the mean value within the same.
fn check_fourier(name: &str, circuit: &Circuit, spec: &FourierSpec, tol: f64, cir: &Path) {
    let got = run_fourier(circuit, spec, None).unwrap_or_else(|e| panic!("{name}: {e}"));
    let text = std::fs::read_to_string(cir.with_extension("ngspice.txt")).unwrap();
    let rows: Vec<Vec<&str>> = text
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(rows.len(), 10 * spec.signals.len(), "{name}: rows");
    let mut worst = (0.0_f64, String::new());
    for row in rows {
        let s = &got.spectra[&row[0].to_ascii_lowercase()];
        let number = |k: usize| row[k].parse::<f64>().unwrap();
        let (order, magnitude, phase) = (number(1) as usize, number(3), number(4).to_radians());
        let error = match order {
            0 => (s.dc - magnitude).abs(),
            k => {
                let h = s.harmonics[k - 1];
                let ours = h.phase_deg.to_radians();
                (h.magnitude * ours.cos() - magnitude * phase.cos())
                    .hypot(h.magnitude * ours.sin() - magnitude * phase.sin())
            }
        } / s.harmonics[0].magnitude;
        if error > worst.0 {
            worst = (error, format!("{} harmonic {order}", row[0]));
        }
    }
    println!(
        "{name}: worst harmonic error {:.3e} of the fundamental at {} (tol {tol:e})",
        worst.0, worst.1
    );
    assert!(worst.0 <= tol, "{name}: {:e} at {}", worst.0, worst.1);
}

/// `.meas` decks: every measurement within the relative error `tol`.
fn check_measures(name: &str, netlist: &Netlist, tol: f64, cir: &Path) {
    let cards: Vec<String> = netlist
        .analyses
        .iter()
        .map(|a| analysis_card(a, &str::to_owned, &str::to_owned))
        .collect();
    let script = measure::parse(&format!("{}\n{}", cards.join("\n"), netlist.measures))
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let got = measure::run(&netlist.circuit, &script).unwrap();
    let text = std::fs::read_to_string(cir.with_extension("ngspice.txt")).unwrap();
    let expected: Vec<(&str, f64)> = text
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.split_once(' ').unwrap())
        .map(|(n, v)| (n, v.parse().unwrap()))
        .collect();
    assert_eq!(expected.len(), got.len(), "{name}: measurements");
    let mut worst = (0.0_f64, String::new());
    for (n, want) in expected {
        let o = got.iter().find(|o| o.name == n).unwrap();
        let v = o
            .value
            .unwrap_or_else(|| panic!("{name}: {n}: {:?}", o.error));
        let error = (v - want).abs() / want.abs();
        println!("{name}: {n} = {v:e} {}, off by {error:.1e}", o.unit);
        if error > worst.0 {
            worst = (error, format!("{n}: {v:e} for {want:e}"));
        }
    }
    println!(
        "{name}: worst relative error {:.3e} at {}",
        worst.0, worst.1
    );
    assert!(worst.0 <= tol, "{name}: {:e} at {}", worst.0, worst.1);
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
        let itol = current_tolerance(&text);
        let irel = relative_current_tolerance(&text);
        let netlist = parse_with(&text, &mut GoldenFiles(dir.clone()))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        if !netlist.measures.is_empty() {
            check_measures(&name, &netlist, tol, &cir);
            checked += 1;
            continue;
        }
        if let Some(Directive::Fourier(spec)) = netlist
            .analyses
            .iter()
            .find(|a| matches!(a, Directive::Fourier(_)))
        {
            check_fourier(&name, &netlist.circuit, spec, tol, &cir);
            checked += 1;
            continue;
        }
        let reference = load_reference(&cir.with_extension("ngspice.txt"));
        let mut worst = (0.0_f64, String::new());
        match netlist.analyses.first() {
            Some(Directive::Op) => {
                let op = run_op(&netlist.circuit).unwrap();
                let row = &reference.rows[0];
                let mut worst_i = (0.0_f64, String::new());
                for (col, expected) in reference.columns.iter().zip(row).skip(1) {
                    if is_current(col) {
                        // `i(r1)` is keyed `r1`; terminal currents keep
                        // their full name (`ic(q1)`, `id(m1)`).
                        let key = col
                            .strip_prefix("i(")
                            .and_then(|k| k.strip_suffix(')'))
                            .unwrap_or(col);
                        let got = op.branch_currents[key];
                        let err = ((got - expected).abs() - irel * expected.abs()).max(0.0);
                        if err > worst_i.0 || worst_i.1.is_empty() {
                            worst_i = (err.max(worst_i.0), col.clone());
                        }
                        continue;
                    }
                    let node = col.trim_start_matches("v(").trim_end_matches(')');
                    let got = op.node_voltages[node];
                    let err = (got - expected).abs();
                    if err > worst.0 {
                        worst = (err, col.clone());
                    }
                }
                check_currents(&name, worst_i, itol);
            }
            Some(Directive::Tran(spec)) => {
                let tran = run_tran(&netlist.circuit, spec).unwrap();
                let mut worst_i = (0.0_f64, String::new());
                for row in &reference.rows {
                    let t = row[0];
                    for (col, expected) in reference.columns.iter().zip(row).skip(1) {
                        let got = tran
                            .sample(col, t)
                            .unwrap_or_else(|| panic!("{name}: no signal {col}"));
                        let err = (got - expected).abs();
                        if is_current(col) {
                            // Error beyond the relative allowance.
                            let err = (err - irel * expected.abs()).max(0.0);
                            if err > worst_i.0 {
                                worst_i = (err, format!("{col} @ t={t:e}"));
                            }
                            continue;
                        }
                        if err > worst.0 {
                            worst = (err, format!("{col} @ t={t:e}"));
                        }
                    }
                }
                check_currents(&name, worst_i, itol);
            }
            Some(Directive::Dc(spec)) => {
                let dc = run_dc_sweep(&netlist.circuit, spec).unwrap();
                let mut worst_i = (0.0_f64, String::new());
                assert_eq!(dc.sweep.len(), reference.rows.len(), "{name}: sweep length");
                for (k, row) in reference.rows.iter().enumerate() {
                    assert!(
                        (dc.sweep[k] - row[0]).abs() < 1e-9,
                        "{name}: sweep value {k}"
                    );
                    for (col, expected) in reference.columns.iter().zip(row).skip(1) {
                        let err = (dc.signals[col][k] - expected).abs();
                        if is_current(col) {
                            let err = (err - irel * expected.abs()).max(0.0);
                            if err > worst_i.0 {
                                worst_i = (
                                    err,
                                    format!("{col} @ {}={:e}", reference.columns[0], row[0]),
                                );
                            }
                            continue;
                        }
                        if err > worst.0 {
                            worst = (
                                err,
                                format!("{col} @ {}={:e}", reference.columns[0], row[0]),
                            );
                        }
                    }
                }
                check_currents(&name, worst_i, itol);
            }
            Some(Directive::Ac(spec)) => {
                // ngspice writes each complex vector as two columns (re, im).
                let ac = run_ac(&netlist.circuit, spec).unwrap();
                assert_eq!(
                    ac.freq.len(),
                    reference.rows.len(),
                    "{name}: frequency count"
                );
                for (k, row) in reference.rows.iter().enumerate() {
                    let f = row[0];
                    assert!(
                        (ac.freq[k] - f).abs() <= 1e-9 * f,
                        "{name}: frequency {k}: {} vs {f}",
                        ac.freq[k]
                    );
                    for pair in (1..reference.columns.len()).step_by(2) {
                        let col = &reference.columns[pair];
                        let z = ac.signals[col].get(k).unwrap();
                        let err = (z.re - row[pair]).abs().max((z.im - row[pair + 1]).abs());
                        if err > worst.0 {
                            worst = (err, format!("{col} @ f={f:e}"));
                        }
                    }
                }
            }
            Some(Directive::Noise(spec)) => {
                // Densities span decades: the tolerance is relative here.
                let noise = run_noise(&netlist.circuit, spec).unwrap();
                assert_eq!(noise.freq.len(), reference.rows.len(), "{name}: points");
                let raw = std::fs::read_to_string(cir.with_extension("ngspice.txt")).unwrap();
                let total = |key: &str| -> f64 {
                    raw.split_whitespace()
                        .find_map(|w| w.strip_prefix(&format!("{key}=")))
                        .unwrap()
                        .parse()
                        .unwrap()
                };
                let mut check = |what: String, got: f64, expected: f64| {
                    let err = ((got - expected) / expected).abs();
                    if err > worst.0 || err.is_nan() {
                        worst = (if err.is_nan() { f64::INFINITY } else { err }, what);
                    }
                };
                for (k, row) in reference.rows.iter().enumerate() {
                    for (col, expected) in reference.columns.iter().zip(row).skip(1) {
                        let got = match col.as_str() {
                            "onoise_spectrum" => noise.onoise[k],
                            "inoise_spectrum" => noise.inoise[k],
                            device => {
                                let device = device.strip_prefix("onoise_").unwrap();
                                noise
                                    .contributions
                                    .iter()
                                    .find(|c| c.element == device)
                                    .unwrap_or_else(|| panic!("{name}: {device}"))
                                    .density[k]
                            }
                        };
                        check(format!("{col} @ f={:e}", row[0]), got, *expected);
                    }
                }
                // The totals integrate our coarser sweep.
                for (key, got) in [
                    ("onoise_total", noise.onoise_total),
                    ("inoise_total", noise.inoise_total),
                ] {
                    let err = (got / total(key) - 1.0).abs();
                    println!("{name}: {key} relative error {err:.1e}");
                    assert!(err < 0.01, "{name}: {key} {got:e} vs {:e}", total(key));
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
