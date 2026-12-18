//! Data filled into a document that is written as JSON: placeholders,
//! calculating, formats, repetition, conditions and components.

mod common;

use common::Package;
use hieratic::Options;

const INVOICE: &str = r#"{"hieratic": 1, "lang": "de-DE",
  "data": {"customer": "Muster GmbH", "date": "2027-03-11", "rate": 0.19,
    "items": [{"text": "Beratung", "hours": 6.5, "price": 96},
              {"text": "Anfahrt", "hours": 1, "price": 120, "note": "pauschal"}]},
  "let": {"net": "sum(round(items.*.hours * items.*.price, 2))",
          "tax": "round(net * rate, 2)", "total": "net + tax"},
  "components": {"note": {"params": {"title": "Hinweis", "body": ""},
      "content": [{"type": "paragraph", "text": [{"type": "strong", "text": "{{title}}: "}, "{{body}}"]}]}},
  "content": [
    {"type": "heading", "level": 1, "text": "Rechnung für {{customer}}"},
    {"type": "paragraph", "text": ["Datum: {{ date | date:long }}",
        {"type": "if", "test": "total > 500", "content": [" (zahlbar in 14 Tagen)"], "else": [" (sofort zahlbar)"]}]},
    {"type": "table", "columns": ["1fr", "25mm", "30mm"],
     "header": [["Leistung", "Stunden", "Betrag"]],
     "rows": [
       {"type": "each", "in": "items", "as": "it", "let": {"amount": "it.hours * it.price"},
        "content": [[["{{it.text}}", {"type": "if", "test": "it.note", "content": [" ({{it.note}})"]}],
                     "{{ it.hours | number:1 }}", "{{ amount | currency:EUR }}"]]},
       ["Netto", "", "{{ net | currency:EUR }}"],
       ["USt. {{ rate | percent }}", "", "{{ tax | currency:EUR }}"],
       ["Summe", "", "{{ total | currency:EUR }}"]]},
    {"type": "list", "items": [{"type": "each", "in": "items", "index": "n", "content": ["{{n}}: {{item.text}}"]}]},
    {"type": "use", "component": "note", "with": {"body": "Zwei Braces: \\{{so}}."}},
    {"type": "each", "in": "nothing | default:''", "content": ["never"],
     "empty": [{"type": "paragraph", "text": "Keine weiteren Posten."}]}
  ]}"#;

#[test]
fn an_invoice_from_data() {
    let p = common::render(INVOICE);
    let text = p.text();
    assert!(!text.replace("{{so}}", "").contains("{{"), "{text}");
    assert!(text.contains("Rechnung für Muster GmbH"), "{text}");
    assert!(
        text.contains("Datum: 11. März 2027 (zahlbar in 14 Tagen)"),
        "{text}"
    );
    let document = p.document();
    let rows: Vec<String> = document
        .descendants("w:tr")
        .iter()
        .map(|r| {
            r.descendants("w:tc")
                .iter()
                .map(|c| common::text_of(c))
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect();
    assert_eq!(
        rows,
        [
            "Leistung|Stunden|Betrag",
            "Beratung|6,5|624,00\u{a0}€",
            "Anfahrt (pauschal)|1,0|120,00\u{a0}€",
            "Netto||744,00\u{a0}€",
            "USt. 19\u{a0}%||141,36\u{a0}€",
            "Summe||885,36\u{a0}€"
        ]
    );
    assert!(
        text.contains("1: Beratung") && text.contains("2: Anfahrt"),
        "{text}"
    );
    assert!(text.contains("Hinweis: Zwei Braces: {{so}}."), "{text}");
    assert!(text.contains("Keine weiteren Posten."), "{text}");
}

#[test]
fn data_from_outside_lies_over_the_data_of_the_document() {
    let mut options = Options {
        data: Some(serde_json::json!({"customer": "Andere AG", "rate": 0.07})),
        ..Options::default()
    };
    let bytes = hieratic::render(INVOICE.as_bytes(), &options).unwrap();
    let text = Package::open(&bytes).text();
    assert!(text.contains("Rechnung für Andere AG"), "{text}");
    assert!(text.contains("USt. 7\u{a0}%"), "{text}");
    // Data alone turns a document into one that is searched.
    let plain = br#"{"hieratic": 1, "content": ["Dear {{name}}"]}"#;
    let text = |options: &Options| Package::open(&hieratic::render(plain, options).unwrap()).text();
    assert_eq!(text(&Options::default()), "Dear {{name}}");
    options.data = Some(serde_json::json!({"name": "Ada"}));
    assert_eq!(text(&options), "Dear Ada");
    // The same with expand, which shows the document that is checked.
    let filled = hieratic::expand(plain, options.data.as_ref(), &options.limits).unwrap();
    assert_eq!(filled["content"][0], "Dear Ada");
    assert!(filled.get("data").is_none());
}

#[test]
fn what_data_brings_is_text() {
    // A value is never read as a placeholder or as an element.
    let json = r#"{"hieratic": 1, "data": {"evil": "{{secret}}", "secret": "s", "tag": "<w:br/> & more"},
        "content": ["{{evil}}", "say {{evil}} {{tag}}"]}"#;
    let p = common::render(json);
    assert_eq!(
        p.paragraphs(),
        ["{{secret}}", "say {{secret}} <w:br/> & more"]
    );
}

#[test]
fn problems_say_where_and_why() {
    let one = |json: &str, path: &str, piece: &str| {
        let found = common::problems(json);
        assert!(
            found.len() == 1 && found[0].starts_with(path) && found[0].contains(piece),
            "expected {path} … {piece} in {found:?}"
        );
    };
    one(
        r#"{"hieratic": 1, "data": {"total": 1}, "content": ["a", "{{totl}}"]}"#,
        "/content/1",
        "total",
    );
    one(
        r#"{"hieratic": 1, "data": {"x": 1}, "content": ["{{x | curency:EUR}}"]}"#,
        "/content/0",
        "currency",
    );
    one(
        r#"{"hieratic": 1, "data": {"x": [1]}, "content": [{"type": "each", "in": "x", "contnt": ["a"]}]}"#,
        "/content/0/contnt",
        "did you mean \"content\"",
    );
    one(
        r#"{"hieratic": 1, "let": {"a": "b + 1", "b": "a + 1"}, "content": []}"#,
        "/let",
        "calculated from itself",
    );
    one(
        r#"{"hieratic": 1, "data": [1], "content": []}"#,
        "/data",
        "an object of named values",
    );
    // What the data brings is checked like anything else, at its place
    // in the filled document.
    one(
        r#"{"hieratic": 1, "data": {"kind": "hedaing"}, "content": [{"type": "{{kind}}", "text": "x"}]}"#,
        "/content/0",
        "heading",
    );
    // A little data cannot become a huge document.
    let list = format!("[{}]", vec!["1"; 200].join(","));
    let mut body = String::from(r#""x""#);
    for _ in 0..4 {
        body = format!(r#"{{"type": "each", "in": "l", "content": [{body}]}}"#);
    }
    let json = format!(r#"{{"hieratic": 1, "data": {{"l": {list}}}, "content": [{body}]}}"#);
    let found = common::problems(&json);
    assert!(
        found.len() == 1 && found[0].contains("more than"),
        "{found:?}"
    );
}
