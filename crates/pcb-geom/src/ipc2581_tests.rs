use super::*;
use crate::board::{CopperPour, Via};
use crate::footprint::by_name;
use crate::pour::fill_pours;

/// A parsed element; enough of XML for what the writer writes.
#[derive(Debug, Default)]
struct El {
    tag: String,
    attrs: BTreeMap<String, String>,
    kids: Vec<El>,
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#9;", "\t")
        .replace("&#10;", "\n")
        .replace("&#13;", "\r")
        .replace("&amp;", "&")
}

fn parse(xml: &str) -> El {
    let mut stack = vec![El::default()];
    let body = xml.split_once("?>").unwrap().1;
    for piece in body.split('<').skip(1) {
        let (inner, after) = piece.rsplit_once('>').unwrap();
        assert!(after.trim().is_empty(), "text between elements: {after:?}");
        if let Some(tag) = inner.strip_prefix('/') {
            let el = stack.pop().unwrap();
            assert_eq!(el.tag, tag);
            stack.last_mut().unwrap().kids.push(el);
            continue;
        }
        let (inner, leaf) = match inner.strip_suffix('/') {
            Some(i) => (i, true),
            None => (inner, false),
        };
        let (tag, mut rest) = inner.split_once(' ').unwrap_or((inner, ""));
        let mut el = El {
            tag: tag.to_owned(),
            ..El::default()
        };
        while let Some((name, r)) = rest.split_once("=\"") {
            let (value, r) = r.split_once('"').unwrap();
            let old = el.attrs.insert(name.trim().to_owned(), unescape(value));
            assert!(old.is_none(), "{name} twice in {tag}");
            rest = r;
        }
        if leaf {
            stack.last_mut().unwrap().kids.push(el);
        } else {
            stack.push(el);
        }
    }
    assert_eq!(stack.len(), 1);
    stack.pop().unwrap().kids.pop().unwrap()
}

impl El {
    fn all<'a>(&'a self, tag: &str) -> Vec<&'a El> {
        let mut out = Vec::new();
        let mut todo = vec![self];
        while let Some(e) = todo.pop() {
            if e.tag == tag {
                out.push(e);
            }
            todo.extend(e.kids.iter().rev());
        }
        out
    }

    fn kid(&self, tag: &str) -> &El {
        self.kids.iter().find(|k| k.tag == tag).unwrap()
    }

    fn a(&self, name: &str) -> &str {
        self.attrs
            .get(name)
            .unwrap_or_else(|| panic!("{} has no {name}", self.tag))
    }

    /// A length in nanometres, read exactly.
    fn nm(&self, name: &str) -> i64 {
        let v = self.a(name);
        let (whole, frac) = v.split_once('.').unwrap_or((v, ""));
        assert!(frac.len() <= 6 && !frac.ends_with('0'), "{v}");
        let digits = format!("{}{frac:0<6}", whole.trim_start_matches('-'));
        let n: i64 = digits.parse().unwrap();
        if v.starts_with('-') { -n } else { n }
    }

    fn point(&self) -> Point {
        Point::new(Nm(self.nm("x")), Nm(self.nm("y")))
    }

    fn layer(&self, name: &str) -> &El {
        self.all("LayerFeature")
            .into_iter()
            .find(|l| l.a("layerRef") == name)
            .unwrap()
    }
}

/// The schema's keys and the attributes that refer to them.
fn check_references(root: &El) {
    let keys = |tag: &str, attr: &str| -> BTreeSet<String> {
        let list: Vec<String> = root.all(tag).iter().map(|e| e.a(attr).to_owned()).collect();
        let set: BTreeSet<String> = list.iter().cloned().collect();
        assert_eq!(set.len(), list.len(), "{tag} {attr} is not unique");
        for name in &set {
            assert!(!name.is_empty(), "{tag} {attr}");
            assert!(tag == "BomItem" || !name.contains(':'), "{name}");
        }
        set
    };
    for (key, attr, users) in [
        ("Layer", "name", &["layerRef", "fromLayer", "toLayer"][..]),
        ("EntryStandard", "id", &["StandardPrimitiveRef"]),
        ("EntryLineDesc", "id", &["LineDescRef"]),
        ("EntryFillDesc", "id", &["FillDescRef"]),
        ("Spec", "name", &["SpecRef"]),
        ("Package", "name", &["packageRef"]),
        ("PadStackDef", "name", &["padstackDefRef"]),
        ("RefDes", "name", &["refDes", "componentRef"]),
        ("BomItem", "OEMDesignNumberRef", &["part"]),
        ("LogicalNet", "name", &["net"]),
        ("Bom", "name", &["BomRef"]),
        ("Step", "name", &["StepRef"]),
    ] {
        let known = keys(key, attr);
        let mut todo = vec![root];
        while let Some(e) = todo.pop() {
            for (name, value) in &e.attrs {
                let refers = users.contains(&name.as_str())
                    || (users.contains(&e.tag.as_str()) && (name == "id" || name == "name"));
                assert!(
                    !refers || known.contains(value),
                    "{} {name}={value:?} names no {key}",
                    e.tag
                );
            }
            todo.extend(&e.kids);
        }
    }
    // Contours close: the last step returns to the first point.
    for tag in ["Polygon", "Cutout"] {
        for p in root.all(tag) {
            assert!(p.kids.len() >= 4);
            assert_eq!(p.kids.first().unwrap().tag, "PolyBegin");
            assert_eq!(
                p.kids.first().unwrap().point(),
                p.kids.last().unwrap().point()
            );
        }
    }
}

fn mm_at(x: f64, y: f64) -> Point {
    Point::new(Nm::from_mm(x).unwrap(), Nm::from_mm(y).unwrap())
}

fn part(reference: &str, footprint: &str, at: Point, rotation: u16, layer: Layer) -> Placement {
    let footprint = by_name(footprint).unwrap();
    let nets = footprint
        .pad_names()
        .iter()
        .enumerate()
        .map(|(k, n)| ((*n).to_owned(), if k == 0 { "0" } else { "a" }.to_owned()))
        .collect();
    Placement {
        reference: reference.into(),
        footprint,
        at,
        layer,
        rotation,
        value: "1k".into(),
        nets,
    }
}

/// Every rotation on both sides, through-hole and surface-mount.
fn board() -> Board {
    let mut b = Board {
        outline: Board::rect_outline(Point::default(), mm_at(120.0, 60.0)),
        ..Board::default()
    };
    let mut n = 0;
    for (row, name) in ["AXIAL-10.16", "SOIC-8", "SOT-23"].iter().enumerate() {
        for k in 0..8u16 {
            n += 1;
            let side = if k < 4 {
                Layer::TopCopper
            } else {
                Layer::BottomCopper
            };
            let at = mm_at(8.0 + 14.0 * f64::from(k), 10.0 + 18.0 * row as f64);
            b.placements
                .push(part(&format!("P{n}"), name, at, 90 * (k % 4), side));
        }
    }
    b.traces.push(Trace {
        net: "a".into(),
        layer: Layer::TopCopper,
        width: Nm(250_000),
        points: vec![mm_at(1.0, 1.0), mm_at(2.000001, 1.0), mm_at(2.0, 3.5)],
    });
    b.vias.push(Via {
        net: "a".into(),
        at: mm_at(2.0, 3.5),
        drill: Nm(400_000),
        diameter: Nm(800_000),
    });
    b.pours.push(CopperPour {
        net: "0".into(),
        layer: Layer::BottomCopper,
        outline: Vec::new(),
        clearance: Nm(300_000),
        fill: Vec::new(),
    });
    fill_pours(&mut b);
    b
}

fn job() -> Job {
    Job {
        title: "Test board".into(),
        revision: "B".into(),
        date: "2026-12-24T09:30:00Z".into(),
        bom: Vec::new(),
    }
}

#[test]
fn lengths_are_exact() {
    for (v, s) in [
        (0, "0"),
        (1, "0.000001"),
        (-1, "-0.000001"),
        (1_500_000, "1.5"),
        (-12_340_000, "-12.34"),
        (1_000_000_000, "1000"),
        (i64::MIN, "-9223372036854.775808"),
    ] {
        assert_eq!(mm(v), s);
    }
}

#[test]
fn the_file_holds_the_board() {
    let b = board();
    let f = write(&b, &job()).unwrap();
    assert_eq!(f, write(&b, &job()).unwrap());
    assert!(
        f.xml
            .starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<IPC-2581 revision=\"C\" ")
    );
    let root = parse(&f.xml);
    assert_eq!(root.a("xmlns"), NAMESPACE);
    check_references(&root);
    let order: Vec<&str> = root.kids.iter().map(|k| k.tag.as_str()).collect();
    assert_eq!(
        order,
        ["Content", "LogisticHeader", "HistoryRecord", "Bom", "Ecad"]
    );
    assert_eq!(root.kid("HistoryRecord").a("origination"), job().date);
    assert_eq!((f.components, f.packages, f.nets), (24, 3, 2));

    // Copper: the trace to the nanometre, the via, the pads with their pins.
    let top = root.layer("TOP");
    let line: Vec<Point> = top.all("Polyline")[0]
        .kids
        .iter()
        .filter(|k| k.tag.starts_with("Poly"))
        .map(El::point)
        .collect();
    assert_eq!(line, b.traces[0].points);
    let on_top = b
        .pads()
        .iter()
        .filter(|p| p.layer != Some(Layer::BottomCopper))
        .count();
    assert_eq!(top.all("Pad").len(), on_top + 1);
    assert_eq!(top.all("PinRef").len(), on_top);

    // The pour: every piece with its holes, on the ground net.
    let bottom = root.layer("BOTTOM");
    let fill = &b.pours[0].fill;
    assert_eq!(bottom.all("Contour").len(), fill.len());
    let holes: usize = fill.iter().map(|p| p.holes.len()).sum();
    assert!(holes > 0);
    assert_eq!(bottom.all("Cutout").len(), holes);
    assert_eq!(bottom.kids[0].a("net"), "GND");
    assert_eq!(bottom.kids[0].all("Contour").len(), fill.len());

    // Vias stay covered; paste goes on surface-mount pads only.
    let smd_top = b
        .pads()
        .iter()
        .filter(|p| p.layer == Some(Layer::TopCopper))
        .count();
    assert_eq!(root.layer("TOP_SOLDERMASK").all("Pad").len(), on_top);
    assert_eq!(root.layer("TOP_PASTE").all("Pad").len(), smd_top);

    // Holes: as many as the drill file has.
    let drilled = root.layer(DRILL).all("Hole");
    let expected: usize = crate::export::holes(&b).values().map(Vec::len).sum();
    assert_eq!((drilled.len(), f.holes), (expected, expected));
    let vias: Vec<_> = drilled
        .iter()
        .filter(|h| h.a("platingStatus") == "VIA")
        .collect();
    assert_eq!(vias.len(), 1);
    assert_eq!(
        (vias[0].point(), vias[0].nm("diameter")),
        (b.vias[0].at, 400_000)
    );

    // Stackup: 1.6 mm, three layers.
    let stack = root.all("Stackup")[0];
    assert_eq!(stack.nm("overallThickness"), 1_600_000);
    let layers = stack.all("StackupLayer");
    assert_eq!(layers.len(), 3);
    assert_eq!(
        layers.iter().map(|l| l.nm("thickness")).sum::<i64>(),
        1_600_000
    );
}

/// A reader puts package pins on the board by turning, then mirroring,
/// then moving them. They must land on the copper pads.
#[test]
fn components_put_their_pins_on_the_pads() {
    let b = board();
    let root = parse(&write(&b, &job()).unwrap().xml);
    let mut checked = 0;
    for c in root.all("Component") {
        let package = root
            .all("Package")
            .into_iter()
            .find(|p| p.a("name") == c.a("packageRef"))
            .unwrap();
        let form = c.kids.iter().find(|k| k.tag == "Xform");
        let get = |k: &str| form.and_then(|f| f.attrs.get(k)).map(String::as_str);
        let turns = get("rotation").map_or(0, |r| r.parse::<u16>().unwrap() / 90);
        let mirror = get("mirror") == Some("true");
        assert_eq!(mirror, c.a("layerRef") == BOTTOM);
        let at = c.kid("Location").point();
        let copper: BTreeSet<(String, i64, i64)> = root
            .layer(c.a("layerRef"))
            .all("Pad")
            .into_iter()
            .filter_map(|p| {
                let pin = p.kids.iter().find(|k| k.tag == "PinRef")?;
                let q = p.kid("Location").point();
                (pin.a("componentRef") == c.a("refDes"))
                    .then(|| (pin.a("pin").to_owned(), q.x.0, q.y.0))
            })
            .collect();
        let pins: BTreeSet<(String, i64, i64)> = package
            .kids
            .iter()
            .filter(|k| k.tag == "Pin")
            .map(|pin| {
                let p = pin.kid("Location").point();
                let (mut x, mut y) = (p.x.0, p.y.0);
                for _ in 0..turns {
                    (x, y) = (-y, x);
                }
                if mirror {
                    x = -x;
                }
                (pin.a("number").to_owned(), at.x.0 + x, at.y.0 + y)
            })
            .collect();
        assert_eq!(pins, copper, "{}", c.a("refDes"));
        checked += pins.len();
    }
    assert_eq!(checked, 8 * (2 + 8 + 3));
}

#[test]
fn the_parts_list_covers_every_part_once() {
    let b = board();
    let mut j = job();
    let line = |part: &str, references: &[&str]| BomLine {
        part: part.into(),
        description: "Resistor".into(),
        value: "1k & \"5%\"".into(),
        parameters: String::new(),
        references: references.iter().map(|r| (*r).to_owned()).collect(),
    };
    // P2 twice, a part that is not on the board, the same name twice.
    j.bom = vec![
        line("R", &["P1", "P2", "NOPE"]),
        line("R", &["P2", "P3"]),
        line("gone", &["NOPE"]),
    ];
    let f = write(&b, &j).unwrap();
    let root = parse(&f.xml);
    check_references(&root);
    let items = root.all("BomItem");
    let quantities: Vec<&str> = items.iter().map(|i| i.a("quantity")).collect();
    // The rest by footprint: axial, SOIC, SOT-23.
    assert_eq!(quantities, ["2", "1", "5", "8", "8"]);
    assert_eq!(f.bom_lines, 5);
    assert_eq!(items[0].a("OEMDesignNumberRef"), "R");
    assert_eq!(items[1].a("OEMDesignNumberRef"), "R_2");
    assert_eq!(
        items[0].all("Textual")[0].a("textualCharacteristicValue"),
        "1k & \"5%\""
    );
    assert_eq!(root.all("RefDes").len(), b.placements.len());
}

#[test]
fn hostile_names_stay_well_formed_and_unique() {
    let mut b = board();
    b.placements.truncate(4);
    b.traces.clear();
    b.vias.clear();
    b.pours.clear();
    for (p, name) in b
        .placements
        .iter_mut()
        .zip(["a:b", "a_b", "", "<\"&\u{1}\n>"])
    {
        p.reference = name.into();
        p.nets = BTreeMap::from([
            ("1".into(), format!("{name}:n")),
            ("2".into(), "GND".into()),
        ]);
    }
    b.placements[0].nets.insert("2".into(), "0".into());
    // One footprint name, two different footprints.
    b.placements[1].footprint.pads[0].name = ":".into();
    let mut j = job();
    j.title = "a:b/../<x>".into();
    let root = parse(&write(&b, &j).unwrap().xml);
    check_references(&root);
    let nets: Vec<&str> = root.all("LogicalNet").iter().map(|n| n.a("name")).collect();
    assert!(nets.contains(&"GND") && nets.contains(&"GND_2"), "{nets:?}");
    assert_eq!(root.all("Package").len(), 2);
    // Two parts of one name cannot be told apart in a parts list.
    b.placements[1].reference = b.placements[0].reference.clone();
    let err = write(&b, &j).unwrap_err().to_string();
    assert!(err.contains("a:b"), "{err}");
}

#[test]
fn odd_boards() {
    // No outline: refused, as for the Gerber files.
    assert!(write(&Board::default(), &job()).is_err());
    // An empty board has no parts list and no layer content.
    let mut b = Board {
        outline: Board::rect_outline(Point::default(), mm_at(10.0, 10.0)),
        ..Board::default()
    };
    let root = parse(&write(&b, &job()).unwrap().xml);
    check_references(&root);
    assert!(root.all("Bom").is_empty() && root.all("LayerFeature").is_empty());
    // Copper of a net without pads keeps its shape and loses its name.
    b.traces.push(Trace {
        net: "ghost".into(),
        layer: Layer::TopCopper,
        width: Nm(200_000),
        points: vec![mm_at(1.0, 1.0)],
    });
    b.traces.push(Trace {
        points: Vec::new(),
        ..b.traces[0].clone()
    });
    // A part without pads, and pours without fill.
    let mut p = part("X1", "AXIAL-10.16", mm_at(5.0, 5.0), 0, Layer::TopCopper);
    p.footprint.pads.clear();
    p.footprint.silk.clear();
    p.nets.clear();
    b.placements.push(p);
    b.pours.push(CopperPour {
        net: "ghost".into(),
        layer: Layer::TopCopper,
        outline: Vec::new(),
        clearance: Nm(1),
        fill: Vec::new(),
    });
    b.stackup.layers.clear();
    let root = parse(&write(&b, &job()).unwrap().xml);
    check_references(&root);
    let top = root.layer("TOP");
    assert_eq!(top.kids.len(), 1);
    assert!(!top.kids[0].attrs.contains_key("net"));
    assert_eq!(top.all("PolyStepSegment").len(), 1);
}

#[test]
fn dates_are_checked() {
    for good in ["2026-12-24T09:30:00Z", "2024-02-29T23:59:59", NO_DATE] {
        assert!(check_date(good).is_ok(), "{good}");
    }
    for bad in [
        "",
        "2026-12-24",
        "2026-02-29T00:00:00Z",
        "2026-13-01T00:00:00Z",
        "2026-04-31T00:00:00Z",
        "2026-01-00T00:00:00Z",
        "2026-01-01T24:00:00Z",
        "0000-01-01T00:00:00Z",
        "2026-01-01 00:00:00Z",
        "２０26-01-01T00:0",
        "2026-01-01T00:00:00ZZ",
    ] {
        assert!(check_date(bad).is_err(), "{bad}");
    }
}

#[test]
fn package_words() {
    for (name, kind, one) in [
        ("CHIP-0805", "CHIP", "LEFT_CENTER"),
        ("AXIAL-10.16", "AXIAL_LEADED", "LEFT_CENTER"),
        ("SOIC-8", "SOIC", "UPPER_LEFT"),
        ("DIP-8", "PLASTIC_DIP", "UPPER_LEFT"),
        ("SOT-23", "SOT23", "LOWER_LEFT"),
        ("SOT-223", "OTHER", "LOWER_LEFT"),
        ("TO-92", "TO_TYPE", "LEFT_CENTER"),
        ("ARDUINO-UNO", "OTHER", "OTHER"),
    ] {
        let f = by_name(name).unwrap();
        assert_eq!((package_type(name), pin_one(&f)), (kind, one), "{name}");
    }
}
