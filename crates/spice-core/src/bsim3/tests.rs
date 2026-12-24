use super::*;
use crate::dual::Dual;

fn card(channel: Channel, params: &[(&str, f64)]) -> Bsim3Card {
    let mut c = Bsim3Card {
        channel,
        ..Bsim3Card::default()
    };
    for (k, v) in params {
        c.set(k, *v).unwrap();
    }
    c
}

/// A card that uses most of the model's terms.
fn full(extra: &[(&str, f64)]) -> Bsim3Card {
    let mut params = vec![
        ("tox", 7.5e-9),
        ("toxm", 7.2e-9),
        ("vth0", 0.45),
        ("k1", 0.55),
        ("k2", -0.01),
        ("k3", 10.0),
        ("k3b", 2.0),
        ("nch", 2e17),
        ("ngate", 1e20),
        ("dvt0w", 0.3),
        ("ags", 0.2),
        ("b0", 2e-7),
        ("b1", 1e-7),
        ("a1", 0.02),
        ("a2", 0.9),
        ("rdsw", 600.0),
        ("prwg", 0.05),
        ("prwb", -0.05),
        ("dwg", -5e-9),
        ("dwb", 5e-9),
        ("cit", 1e-4),
        ("cdscd", 1e-5),
        ("cdscb", 1e-5),
        ("pvag", 0.1),
        ("alpha0", 1e-6),
        ("alpha1", 0.5),
        ("cgsl", 1e-10),
        ("cgdl", 2e-10),
    ];
    params.extend_from_slice(extra);
    card(Channel::N, &params)
}

fn geometry() -> Bsim3Geometry {
    Bsim3Geometry {
        w: 5e-6,
        l: 0.35e-6,
        ..Bsim3Geometry::DEFAULT
    }
}

fn device(card: &Bsim3Card) -> Device {
    Device::new(card, &geometry(), 27.0, 27.0).unwrap()
}

/// Every quantity of a point, for loops.
fn all(p: &Point) -> [(&'static str, Dual); 6] {
    [
        ("ids", p.ids),
        ("idb", p.idb),
        ("isb", p.isb),
        ("qg", p.qg),
        ("qb", p.qb),
        ("qd", p.qd),
    ]
}

use super::eval::Point;

const VERSIONS: [f64; 3] = [3.3, 3.24, 3.1];

#[test]
fn derivatives_match_finite_differences_in_every_region() {
    let h = 1e-6;
    for version in VERSIONS {
        for capmod in [0.0, 1.0, 2.0, 3.0] {
            if version < 3.2 && capmod == 3.0 {
                continue;
            }
            for xpart in [0.0, 0.5, 1.0] {
                let d = device(&full(&[
                    ("version", version),
                    ("capmod", capmod),
                    ("xpart", xpart),
                ]));
                for vgs in [-1.3, 0.21, 0.52, 0.9, 1.7, 3.1] {
                    for vds in [-2.3, -0.11, 0.07, 0.6, 2.9] {
                        for vbs in [-2.1, -0.4, 0.17] {
                            let at = d.point([vgs, vds, vbs]);
                            assert!(at.is_finite());
                            for k in 0..3 {
                                let moved = |s: f64| {
                                    let mut v = [vgs, vds, vbs];
                                    v[k] += s * h;
                                    d.point(v)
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
                                        "{name} d{k} at {vgs} {vds} {vbs} (v{version} capmod \
                                         {capmod}): {} vs {fd}",
                                        x.d[k]
                                    );
                                }
                            }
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
        (1.5, 1.2, 0.2, -0.5),
        (0.4, 0.1, 0.05, 0.0),
        (3.0, 2.5, 0.0, -1.0),
    ] {
        let a = d.point([vg - vs, vd - vs, vb - vs]);
        let b = d.point([vg - vd, vs - vd, vb - vd]);
        let near = |x: f64, y: f64| (x - y).abs() <= 1e-9 * x.abs().max(y.abs()) + 1e-24;
        assert!(near(a.ids.v, -b.ids.v), "{} {}", a.ids.v, b.ids.v);
        assert!(near(a.idb.v, b.isb.v) && b.idb.v == 0.0);
        assert!(near(a.qg.v, b.qg.v) && near(a.qb.v, b.qb.v));
        let source = |p: &Point| -(p.qg.v + p.qb.v + p.qd.v);
        assert!(near(a.qd.v, source(&b)), "{} {}", a.qd.v, source(&b));
    }
    assert_eq!(d.point([2.0, 0.0, 0.0]).ids.v, 0.0);
}

#[test]
fn parallel_transistors_add_up() {
    let c = full(&[("rsh", 5.0)]);
    let one = device(&c);
    let g = Bsim3Geometry {
        m: 4.0,
        ad: 1e-12,
        pd: 7e-6,
        ..geometry()
    };
    let four = Device::new(&c, &g, 27.0, 27.0).unwrap();
    let v = [1.5, 1.0, -0.5];
    for ((name, a), (_, b)) in all(&one.point(v)).into_iter().zip(all(&four.point(v))) {
        assert!((4.0 * a.v - b.v).abs() <= 1e-12 * b.v.abs(), "{name}");
    }
    assert_eq!((one.rd, four.rd), (5.0, 1.25));
    assert!((four.drain.is - 4.0 * 1e-4 * 1e-12).abs() < 1e-24);
}

#[test]
fn a_p_channel_card_mirrors_an_n_channel_one() {
    let mirrored = |c: Channel, vth0: f64| {
        device(&card(
            c,
            &[("vth0", vth0), ("k1", 0.5), ("u0", 0.03), ("tox", 8e-9)],
        ))
    };
    let (n, p) = (mirrored(Channel::N, 0.5), mirrored(Channel::P, -0.5));
    let v = [1.2, 0.8, -0.3];
    assert_eq!(n.point(v), p.point(v));
}

#[test]
fn heat_lowers_the_threshold_and_the_mobility() {
    let c = full(&[]);
    let g = geometry();
    let (cold, hot) = (device(&c), Device::new(&c, &g, 125.0, 27.0).unwrap());
    // Weak inversion: more current; strong inversion: less.
    let ids = |d: &Device, vgs: f64| d.point([vgs, 1.0, 0.0]).ids.v;
    assert!(ids(&hot, 0.3) > 5.0 * ids(&cold, 0.3));
    assert!(ids(&hot, 3.0) < ids(&cold, 3.0));
    assert!(hot.drain.is >= cold.drain.is);
    // TNOM on the card wins over the circuit's.
    let own = full(&[("tnom", 125.0)]);
    let d = Device::new(&own, &g, 125.0, 27.0).unwrap();
    assert_eq!(d.t_rise, 0.0);
}

#[test]
fn hostile_cards_and_voltages_stay_finite_or_are_refused() {
    let wild = [-50.0, -1e-9, 0.0, 1e-12, 0.7, 50.0];
    let extremes = [
        vec![],
        vec![("keta", 5.0), ("etab", 3.0), ("pdiblcb", 9.0)],
        vec![("dvt2", 8.0), ("dvt2w", -9.0), ("cdscb", 1.0)],
        vec![
            ("ua", -1e-7),
            ("ub", -1e-15),
            ("prwb", 50.0),
            ("prwg", -5.0),
        ],
        vec![("k1", 0.0), ("k2", 0.0)],
        vec![("k1", 0.0), ("capmod", 2.0)],
        vec![("a1", -3.0), ("a2", 0.01), ("rdsw", 1e6)],
        vec![("nfactor", 100.0), ("voff", 1.0), ("noff", 0.1)],
        vec![("capmod", 0.0), ("vfbcv", 0.0)],
        vec![("capmod", 1.0), ("version", 3.1)],
        vec![("vth0", -20.0)],
        vec![("pvag", -1e3), ("dwg", 1e-3), ("dwb", -1e-3)],
    ];
    for extra in &extremes {
        let Ok(d) = Device::new(&full(extra), &geometry(), 27.0, 27.0) else {
            continue;
        };
        for vgs in wild {
            for vds in wild {
                for vbs in wild {
                    let p = d.point([vgs, vds, vbs]);
                    assert!(p.is_finite(), "{extra:?} at {vgs} {vds} {vbs}: {p:?}");
                    let n = d.noise([vgs, vds, vbs], 1.6e-20);
                    assert!(n.white.is_finite() && n.flicker.is_finite());
                }
            }
        }
    }
    // Every parameter, one at a time, at absurd values: an answer or an
    // error, never a panic.
    let names = SIZED.iter().chain(FIXED).map(|(n, _)| *n);
    for name in names {
        for v in [-1e30, -1.0, 0.0, 1e-30, 1.0, 1e30] {
            let mut c = full(&[]);
            c.set(name, v).unwrap();
            if let Ok(d) = Device::new(&c, &geometry(), 27.0, 27.0) {
                d.point([1.0, 1.0, -1.0]);
                d.noise([1.0, 1.0, -1.0], 1.6e-20);
            }
        }
    }
    assert!(Bsim3Card::default().set("vth0", f64::NAN).is_err());
    assert!(Bsim3Card::default().set("vth0", 1e46).is_err());
}

#[test]
fn bins_hold_the_sizes_they_state() {
    let c = full(&[("lmin", 0.3e-6), ("lmax", 0.5e-6)]);
    assert!(c.has_bin() && !full(&[]).has_bin());
    assert!(c.fits(0.3e-6, 1e-6) && c.fits(0.4e-6, 1e-6));
    assert!(!c.fits(0.5e-6, 1e-6) && !c.fits(0.2e-6, 1e-6));
}

#[test]
fn unified_flicker_noise_is_positive_and_falls_with_the_area() {
    let c = full(&[("noimod", 2.0)]);
    let small = device(&c).noise([1.0, 1.5, 0.0], 1.6e-20);
    let g = Bsim3Geometry {
        w: 20e-6,
        l: 1.4e-6,
        ..geometry()
    };
    let large = Device::new(&c, &g, 27.0, 27.0)
        .unwrap()
        .noise([1.0, 1.5, 0.0], 1.6e-20);
    assert!(small.flicker > large.flicker && large.flicker > 0.0);
    assert!(small.white > 0.0 && small.ef == 1.0);
}
