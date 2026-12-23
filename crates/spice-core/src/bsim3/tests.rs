use super::*;
#[test]
#[ignore]
fn probe() {
    // cards from env for black-box comparison
    let text = std::fs::read_to_string(std::env::var("PROBE").unwrap()).unwrap();
    let mut card = Bsim3Card::default();
    let mut g = Bsim3Geometry::DEFAULT;
    let mut temp = 27.0;
    let mut dev: Option<Device> = None;
    for l in text.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        match t.first().copied() {
            Some("card") => { card = Bsim3Card::default(); if t[1] == "pmos" { card.channel = Channel::P; } dev=None; }
            Some("p") => { if let Err(e) = card.set(t[1], t[2].parse().unwrap()) { println!("ERR {e}"); } }
            Some("geo") => { let v: Vec<f64> = t[1..].iter().map(|x| x.parse().unwrap()).collect(); g = Bsim3Geometry{w:v[0],l:v[1],ad:v[2],as_:v[3],pd:v[4],ps:v[5],nrd:1.0,nrs:1.0,m:1.0}; dev=None; }
            Some("temp") => { temp = t[1].parse().unwrap(); dev=None; }
            Some("v") => {
                if dev.is_none() { dev = Some(Device::new(&card, &g, temp, 27.0).unwrap()); }
                let d = dev.as_ref().unwrap();
                let v: Vec<f64> = t[1..].iter().map(|x| x.parse().unwrap()).collect();
                let v3 = [v[0], v[1], v[2]];
                let p = d.point(v3);
                let (a,b,c,_) = d.frame(v3);
                let ch = d.channel_at(a,b,c);
                let nz = d.noise(v3, 4.0*crate::circuit::BOLTZMANN*(temp+273.15));
                println!("{:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e} {:e}", p.ids.v, p.ids.d[0], p.ids.d[1], p.ids.d[2], ch.vth.v, p.idb.v+p.isb.v, p.qg.v, p.qb.v, p.qd.v, p.qg.d[0], p.qg.d[1], p.qg.d[2], p.qb.d[0], p.qb.d[1], p.qb.d[2], p.qd.d[0], p.qd.d[1], p.qd.d[2], nz.white, nz.flicker, d.drain.is);
            }
            _ => {}
        }
    }
}
#[test]
#[ignore]
fn deck() {
    let text = std::fs::read_to_string(std::env::var("DECK").unwrap()).unwrap();
    let n = crate::netlist::parse(&text).unwrap();
    if let crate::netlist::Directive::Ac(s) = &n.analyses[0] {
        let r = crate::run_ac(&n.circuit, s).unwrap();
        for (k, v) in &r.signals { let z = v.get(0).unwrap(); println!("SIG {k} {:.9e},{:.9e}", z.re, z.im); }
    }
}
#[test]
#[ignore]
fn nz() {
    let text = std::fs::read_to_string(std::env::var("DECK").unwrap()).unwrap();
    let n = crate::netlist::parse(&text).unwrap();
    if let crate::netlist::Directive::Noise(s) = &n.analyses[0] {
        let r = crate::run_noise(&n.circuit, s).unwrap();
        let m = r.contributions.iter().find(|c| c.element == "m1").unwrap();
        for k in [0, 20, 40, 60, 80] { println!("NZ {:e} {:e}", r.freq[k], m.density[k]); }
    }
}
