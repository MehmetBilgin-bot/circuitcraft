use super::card::names;
use super::*;
use crate::bsim::{FourTerminal, Terminals};
use crate::dual::Dual;

fn card(channel: Channel, params: &[(&str, f64)]) -> Bsim4Card {
    let mut c = Bsim4Card {
        channel,
        ..Bsim4Card::default()
    };
    for (k, v) in params {
        c.set(k, *v).unwrap();
    }
    c
}

/// A card that uses most of the model's terms.
fn full(extra: &[(&str, f64)]) -> Bsim4Card {
    let mut params = vec![
        ("toxe", 2.2e-9),
        ("toxp", 1.8e-9),
        ("toxm", 2.1e-9),
        ("ndep", 3e18),
        ("nsd", 2e20),
        ("ngate", 1e20),
        ("xj", 8e-8),
        ("vth0", 0.42),
        ("k1", 0.45),
        ("k2", 0.01),
        ("k3", -0.5),
        ("k3b", 0.6),
        ("lpe0", 3e-8),
        ("lpeb", 1e-8),
        ("dvt0w", 0.1),
        ("dvtp0", 1e-8),
        ("dvtp1", 0.3),
        ("minv", 0.1),
        ("cit", 1e-4),
        ("cdscb", 1e-5),
        ("cdscd", 2e-5),
        ("eta0", 0.02),
        ("ud", 1e14),
        ("ags", 0.5),
        ("a1", 0.05),
        ("a2", 0.9),
        ("dwg", -2e-9),
        ("dwb", 3e-9),
        ("lambda", 1e-6),
        ("fprout", 100.0),
        ("pdits", 0.05),
        ("pditsd", 0.5),
        ("pvag", 0.5),
        ("alpha0", 1e-9),
        ("beta0", 12.0),
        ("igcmod", 1.0),
        ("igbmod", 1.0),
        ("agidl", 1e-9),
        ("cgsl", 1e-10),
        ("cgdl", 2e-10),
    ];
    params.extend_from_slice(extra);
    card(Channel::N, &params)
}

fn geometry() -> Bsim4Geometry {
    Bsim4Geometry {
        w: 2e-6,
        l: 60e-9,
        ..Bsim4Geometry::DEFAULT
    }
}

fn device(card: &Bsim4Card) -> Device {
    Device::new(card, &geometry(), 27.0, 27.0).unwrap()
}

/// Every quantity of a point, for loops.
fn all(t: &Terminals) -> [(&'static str, Dual); 6] {
    let [ig, id, ib] = t.into;
    let [qg, qd, qb] = t.charge;
    [
        ("ig", ig),
        ("id", id),
        ("ib", ib),
        ("qg", qg),
        ("qd", qd),
        ("qb", qb),
    ]
}

#[test]
fn derivatives_match_finite_differences_in_every_region() {
    let h = 1e-6;
    let variants: [&[(&str, f64)]; 9] = [
        &[],
        &[("version", 4.5), ("capmod", 0.0), ("xpart", 0.0)],
        &[("capmod", 1.0), ("xpart", 0.5)],
        &[("cvchargemod", 1.0), ("xpart", 1.0), ("igcmod", 2.0)],
        &[("mobmod", 1.0), ("gidlmod", 1.0), ("rgidl", 0.9)],
        &[("mobmod", 2.0), ("tempmod", 2.0)],
        &[("rdsmod", 1.0), ("pigcd", 1.3)],
        &[("rdsw", 0.0), ("ngate", 0.0), ("lambda", 0.0)],
        &[("tempmod", 3.0), ("dvtp4", 0.5), ("dvtp5", 0.01)],
    ];
    for extra in variants {
        let d = device(&full(extra));
        for vgs in [-0.83, 0.11, 0.37, 0.62, 1.31] {
            for vds in [-0.91, -0.06, 0.043, 0.35, 1.17] {
                for vbs in [-0.87, -0.21, 0.13] {
                    let at = d.terminals([vgs, vds, vbs]);
                    assert!(at.is_finite());
                    for k in 0..3 {
                        let moved = |s: f64| {
                            let mut v = [vgs, vds, vbs];
                            v[k] += s * h;
                            d.terminals(v)
                        };
                        let (up, down) = (moved(1.0), moved(-1.0));
                        for ((name, x), ((_, a), (_, b))) in all(&at)
                            .into_iter()
                            .zip(all(&up).into_iter().zip(all(&down)))
                        {
                            let fd = (a.v - b.v) / (2.0 * h);
                            // Rounding of the values themselves.
                            let noise = 1e-9 * x.v.abs() / (h * 1e6) + 1e-19;
                            assert!(
                                (x.d[k] - fd).abs() <= 2e-4 * fd.abs() + noise,
                                "{name} d{k} at {vgs} {vds} {vbs} {extra:?}: {} vs {fd}",
                                x.d[k]
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn swapping_drain_and_source_mirrors_the_device() {
    // With equal overlaps the device is symmetric.
    let d = device(&full(&[("cgdl", 1e-10)]));
    for (vg, vd, vs, vb) in [
        (1.1, 0.9, 0.2, -0.5),
        (0.4, 0.1, 0.05, 0.0),
        (-0.8, 1.0, 0.0, -1.0),
    ] {
        let a = d.terminals([vg - vs, vd - vs, vb - vs]);
        let b = d.terminals([vg - vd, vs - vd, vb - vd]);
        let near = |x: f64, y: f64| (x - y).abs() <= 1e-9 * x.abs().max(y.abs()) + 1e-22;
        let source = |t: [Dual; 3]| -(t[0].v + t[1].v + t[2].v);
        for (x, y) in [(a.into, b.into), (a.charge, b.charge)] {
            assert!(near(x[0].v, y[0].v), "gate {} {}", x[0].v, y[0].v);
            assert!(near(x[1].v, source(y)), "drain {} {}", x[1].v, source(y));
            assert!(near(x[2].v, y[2].v), "bulk {} {}", x[2].v, y[2].v);
        }
    }
}

#[test]
fn parallel_transistors_and_fingers_add_up() {
    let c = full(&[("rsh", 5.0), ("dmcg", 6e-8)]);
    let make = |g: &Bsim4Geometry| Device::new(&c, g, 27.0, 27.0).unwrap();
    let one = make(&geometry());
    let v = [0.9, 1.0, -0.5];
    let four = Bsim4Geometry {
        m: 4.0,
        ..geometry()
    };
    // Four fingers of the same width are four transistors.
    let fingers = Bsim4Geometry {
        nf: 4.0,
        w: 8e-6,
        ..geometry()
    };
    for g in [four, fingers] {
        let d = make(&g);
        for ((name, a), (_, b)) in all(&one.terminals(v)).into_iter().zip(all(&d.terminals(v))) {
            assert!((4.0 * a.v - b.v).abs() <= 1e-9 * b.v.abs(), "{name}");
        }
    }
    // Fingers share diffusions: less junction area than separate ones.
    let area = |g: &Bsim4Geometry| make(g).network.drain.charge(-0.5).1;
    assert!(area(&fingers) < 0.8 * area(&four));
}

#[test]
fn a_p_channel_card_mirrors_an_n_channel_one() {
    // Electrons and holes differ in the defaults of these.
    let params = |vth0: f64| {
        [
            ("vth0", vth0),
            ("u0", 0.03),
            ("up", 0.0),
            ("ua", 1e-9),
            ("uc", 0.0),
            ("toxe", 3e-9),
            ("alpha0", 1e-9),
            ("beta0", 12.0),
        ]
    };
    let (n, p) = (
        device(&card(Channel::N, &params(0.4))),
        device(&card(Channel::P, &params(-0.4))),
    );
    let v = [0.9, 0.8, -0.3];
    assert_eq!(n.terminals(v), p.terminals(v));
    assert_eq!((n.sign(), p.sign()), (1.0, -1.0));
}

#[test]
fn heat_lowers_the_threshold_and_the_mobility() {
    let c = full(&[]);
    let g = geometry();
    let hot = Device::new(&c, &g, 125.0, 27.0).unwrap();
    let cold = device(&c);
    let id = |d: &Device, vgs: f64| d.terminals([vgs, 1.0, 0.0]).into[1].v;
    assert!(id(&hot, 0.15) > 5.0 * id(&cold, 0.15));
    assert!(id(&hot, 1.5) < id(&cold, 1.5));
    // TNOM on the card wins over the circuit's.
    let own = full(&[("tnom", 125.0), ("kt1", -5.0), ("ute", -9.0)]);
    let plain = full(&[("tnom", 125.0)]);
    let at = |c: &Bsim4Card| id(&Device::new(c, &g, 125.0, 27.0).unwrap(), 0.8);
    assert_eq!(at(&own), at(&plain));
}

#[test]
fn a_thin_oxide_leaks_through_the_gate() {
    let ig = |toxe: f64, extra: &[(&str, f64)]| {
        let mut p = vec![("toxe", toxe), ("toxp", toxe), ("toxm", toxe)];
        p.extend_from_slice(extra);
        device(&card(Channel::N, &p))
            .terminals([1.0, 0.0, 0.0])
            .into[0]
            .v
    };
    let on = [("igcmod", 1.0), ("igbmod", 1.0)];
    assert_eq!(ig(1.4e-9, &[]), 0.0);
    // Some decades for a few atomic layers.
    assert!(ig(1.4e-9, &on) > 1e3 * ig(2.2e-9, &on));
    assert!(ig(2.2e-9, &on) > 0.0);
}

#[test]
fn stress_and_the_well_edge_move_the_threshold() {
    let c = full(&[
        ("kvth0", 2e-8),
        ("ku0", -4e-8),
        ("kvsat", 0.3),
        ("wpemod", 1.0),
        ("kvth0we", 0.01),
    ]);
    let id = |g: Bsim4Geometry| {
        let d = Device::new(&c, &g, 27.0, 27.0).unwrap();
        d.terminals([0.3, 1.0, 0.0]).into[1].v
    };
    let far = id(geometry());
    let near = |sa: f64| {
        id(Bsim4Geometry {
            sa,
            sb: sa,
            ..geometry()
        })
    };
    // KVTH0 > 0: a short diffusion raises the threshold.
    assert!(near(0.2e-6) < near(0.5e-6) && near(0.5e-6) < far);
    // The reference distance changes nothing.
    assert!((near(1e-6) / far - 1.0).abs() < 1e-12);
    let well = |sc: f64| id(Bsim4Geometry { sc, ..geometry() });
    assert!(well(0.3e-6) < well(1e-6) && well(1e-6) < far);
}

#[test]
fn hostile_cards_and_voltages_stay_finite_or_are_refused() {
    let wild = [-50.0, -1e-9, 0.0, 1e-12, 0.7, 50.0];
    let extremes: [&[(&str, f64)]; 14] = [
        &[],
        &[("keta", 5.0), ("etab", 3.0), ("pdiblcb", 9.0)],
        &[("dvt2", 8.0), ("dvt2w", -9.0), ("cdscb", 1.0)],
        &[
            ("ua", -1e-7),
            ("ub", -1e-15),
            ("prwb", 50.0),
            ("prwg", -5.0),
        ],
        &[("k1", 0.0), ("k2", 0.0)],
        &[("a1", -3.0), ("a2", 0.01), ("rdsw", 1e6)],
        &[("nfactor", 100.0), ("voff", 1.0), ("noff", 0.1)],
        &[("capmod", 0.0), ("vfbcv", 0.0)],
        &[("capmod", 1.0), ("version", 4.0)],
        &[("vth0", -20.0)],
        &[("pvag", -1e3), ("dwg", 1e-3), ("dwb", -1e-3)],
        &[("agidl", 1e30), ("aigc", -1e3), ("beta0", 1e-30)],
        &[("lambda", 1e10), ("vtl", 1e-3), ("lc", 1.0)],
        &[("rdsmod", 1.0), ("prwg", 1e9), ("prwb", -1e9)],
    ];
    for extra in &extremes {
        let Ok(d) = Device::new(&full(extra), &geometry(), 27.0, 27.0) else {
            continue;
        };
        for vgs in wild {
            for vds in wild {
                for vbs in wild {
                    let p = d.terminals([vgs, vds, vbs]);
                    assert!(p.is_finite(), "{extra:?} at {vgs} {vds} {vbs}: {p:?}");
                    let n = d.noise([vgs, vds, vbs], 1.6e-20);
                    assert!(n.white.is_finite() && n.flicker.is_finite());
                    if let Some((a, _)) = &d.network.access {
                        let g = a.conductance([vgs, vds, vbs]);
                        assert!(g.is_finite() && g >= 0.0, "{g}");
                    }
                }
            }
            let ((i, g), (q, c)) = (d.network.drain.current(vgs), d.network.drain.charge(vgs));
            assert!([i, g, q, c].iter().all(|x: &f64| x.is_finite()));
        }
    }
    // Every parameter, one at a time, at absurd values: an answer or an
    // error, never a panic.
    for name in names() {
        for v in [-1e30, -1.0, 0.0, 1e-30, 1.0, 1e30] {
            let mut c = full(&[]);
            c.set(name, v).unwrap();
            if let Ok(d) = Device::new(&c, &geometry(), 27.0, 27.0) {
                d.terminals([1.0, 1.0, -1.0]);
                d.noise([1.0, 1.0, -1.0], 1.6e-20);
                d.network.source.current(0.6);
                d.network.source.charge(-1.0);
            }
        }
    }
    assert!(Bsim4Card::default().set("vth0", f64::NAN).is_err());
    assert!(Bsim4Card::default().set("vth0", 1e46).is_err());
}

#[test]
fn bins_hold_the_sizes_they_state() {
    let c = full(&[("lmin", 50e-9), ("lmax", 0.1e-6)]);
    assert!(c.has_bin() && !full(&[]).has_bin());
    assert!(c.fits(50e-9, 1e-6) && c.fits(60e-9, 1e-6));
    assert!(!c.fits(0.1e-6, 1e-6) && !c.fits(40e-9, 1e-6));
}

#[test]
fn noise_falls_with_the_area_and_the_gate_current_adds_shot_noise() {
    let c = full(&[]);
    let v = [0.9, 1.0, 0.0];
    let small = device(&c).noise(v, 1.6e-20);
    let g = Bsim4Geometry {
        w: 20e-6,
        l: 0.6e-6,
        ..geometry()
    };
    let d = Device::new(&c, &g, 27.0, 27.0).unwrap();
    let large = d.noise(v, 1.6e-20);
    assert!(small.flicker > large.flicker && large.flicker > 0.0);
    assert!(small.white > 0.0 && small.ef == 1.0);
    let leak: f64 = d.terminals([0.9, 0.0, 0.0]).into[0].v;
    let shot: f64 = d.noise([0.9, 0.0, 0.0], 1.6e-20).gate.iter().sum();
    assert!((shot / (2.0 * crate::bsim::Q * leak) - 1.0).abs() < 1e-9);
}
