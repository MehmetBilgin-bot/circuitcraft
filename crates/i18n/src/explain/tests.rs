use super::*;
use crate::{Catalog, Lang};

fn small() -> Explainer {
    Explainer::new(
        "en: {1} has no pin {2} (pins: {3})\n\
         tr: {1} parçasında {2} pini yok (pinleri: {3})\n\
         en: line {1}: {2}\n\
         tr: satır {1}: {2}\n\
         en: {1} takes {2} operand{3s}, not {4}\n\
         tr: {1} {2} işlenen alır, {4} değil\n\
         en: {1} is a {2}, not a bus\n\
         tr: {1} bir veri yolu değil, {2w}\n\
         en: net {1} and net {1} are one\n\
         tr: ikisi de {1} neti\n\
         ext: {1}; {2}\n\
         tr: {1}; {2}\n\
         word: resistor\n\
         tr: direnç\n",
    )
}

#[test]
fn templates_are_split_into_text_and_values() {
    let v = |n, kind| Piece::Value { n, kind };
    assert_eq!(
        pieces("a {1} {x} {2s}{3w}{"),
        vec![
            Piece::Text("a ".into()),
            v(1, Kind::Any),
            Piece::Text(" {x} ".into()),
            v(2, Kind::Plural),
            v(3, Kind::Word),
            Piece::Text("{".into()),
        ]
    );
}

#[test]
fn values_keep_their_place() {
    let e = small();
    assert_eq!(
        e.explain("R1 has no pin 3 (pins: 1, 2)"),
        "R1 parçasında 3 pini yok (pinleri: 1, 2)"
    );
    assert_eq!(
        e.explain("add takes 1 operand, not 3"),
        "add 1 işlenen alır, 3 değil"
    );
    assert_eq!(
        e.explain("add takes 2 operands, not 3"),
        "add 2 işlenen alır, 3 değil"
    );
    // The same value twice must be the same text twice.
    assert_eq!(e.explain("net a and net a are one"), "ikisi de a neti");
    assert_eq!(
        e.explain("net a and net b are one"),
        "net a and net b are one"
    );
}

#[test]
fn explanations_inside_explanations_are_followed() {
    let e = small();
    assert_eq!(
        e.explain("line 3: R1 has no pin 3 (pins: 1); line 4: something new"),
        "satır 3: R1 parçasında 3 pini yok (pinleri: 1); satır 4: something new"
    );
}

#[test]
fn single_words_are_translated_only_where_asked() {
    let e = small();
    assert_eq!(
        e.explain("resistor is a resistor, not a bus"),
        "resistor bir veri yolu değil, direnç"
    );
    assert_eq!(e.explain("resistor"), "resistor");
}

#[test]
fn unknown_and_hostile_text_stays() {
    let e = small();
    for t in ["", "nothing known", "line", "ü has no pin", "line {1}"] {
        assert_eq!(e.explain(t), t);
    }
    // Many ways to split: bounded work, and an answer.
    let long = "line 1: ".repeat(1_500) + &"; ".repeat(1_500);
    assert!(!e.explain(&long).is_empty());
    let longer = "a; ".repeat(MAX_TEXT);
    assert_eq!(e.explain(&longer), longer);
    assert_eq!(Catalog::new(Lang::En).explain("line 1: x"), "line 1: x");
}

#[test]
fn faulty_pairs_are_reported() {
    let (good, bad) = pairs(
        "# a comment\n\nen: a {1}\ntr: b {1}\nen: a {1}\ntr: c\ntr: d\nnonsense\nen: e\nen: f\ntr: f",
    );
    assert_eq!(good.len(), 3);
    assert_eq!(bad.len(), 5, "{bad:?}");
}

fn filled(template: &str, values: &[String]) -> String {
    pieces(template)
        .into_iter()
        .map(|p| match p {
            Piece::Text(t) => t,
            Piece::Value {
                kind: Kind::Plural, ..
            } => "s".into(),
            Piece::Value { n, .. } => values[n - 1].clone(),
        })
        .collect()
}

/// Every message of the catalog finds its own translation, whatever other
/// templates would fit too.
#[test]
fn every_template_finds_its_translation() {
    let values: Vec<String> = (1..=9).map(|n| format!("X{n}")).collect();
    for lang in Lang::ALL {
        let catalog = Catalog::new(lang);
        let (all, problems) = pairs(lang.explanations());
        assert!(problems.is_empty(), "{}: {problems:#?}", lang.code());
        let mut wrong = Vec::new();
        for p in all.iter().filter(|p| p.origin == Origin::Code) {
            let said = catalog.explain(&filled(&p.english, &values));
            let expected = filled(&p.translation, &values);
            if said != expected {
                wrong.push(format!("line {}: {said:?}, not {expected:?}", p.line));
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", lang.code());
    }
}
