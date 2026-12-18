//! Hostile input: whatever the JSON says, rendering ends with a sound file
//! or with an error, never with a crash.
//!
//! This is a mutation test with a fixed seed, so that it runs the same on
//! every machine and needs no extra tools. It is not a substitute for
//! coverage-guided fuzzing.

mod common;

use common::Package;
use hieratic::{Limits, Options};
use serde_json::{Value, json};

/// A small deterministic generator (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

fn options() -> Options {
    Options {
        limits: Limits {
            max_elements: 20_000,
            max_output_bytes: 8 << 20,
            max_millis: 10_000,
            ..Limits::default()
        },
        ..Options::default()
    }
}

fn examples() -> Vec<Value> {
    ["letter", "contract", "report"]
        .iter()
        .map(|name| {
            let path = format!("{}/../../examples/{name}.json", env!("CARGO_MANIFEST_DIR"));
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
        })
        .collect()
}

/// Values that like to break things.
fn nasty(rng: &mut Rng) -> Value {
    let pool = [
        json!(null),
        json!(true),
        json!(-1),
        json!(0),
        json!(1e308),
        json!(-1e308),
        json!(4294967296u64),
        json!(0.000001),
        json!(""),
        json!(" "),
        json!("\u{0}\u{1}\u{b}\u{ffff}\u{feff}"),
        json!("]]><![CDATA[<w:p>&amp;&#0;\"'"),
        json!("999999cm"),
        json!("-5pt"),
        json!("1e9pt"),
        json!("NaNpt"),
        json!("#gggggg"),
        json!("#"),
        json!("accent9"),
        json!("javascript:alert(1)"),
        json!("#nowhere"),
        json!("%1%2%3%9"),
        json!("1.1.1.1.1.1.1.1.1.1.1"),
        json!("\u{202e}\u{200f}\u{1f600}\u{10ffff}"),
        json!([]),
        json!({}),
        json!([[[[[[["deep"]]]]]]]),
        json!({"type": "table", "rows": [[{"content": "x", "colspan": 63, "rowspan": 65535}]]}),
        json!({"type": "table", "columns": 63, "rows": [[], [], []]}),
        json!({"type": "list", "items": [[], [[]], [{"type": "list", "items": []}]]}),
        json!({"type": "section", "content": [{"type": "section", "content": []}]}),
        json!({"type": "heading", "level": 9, "text": {"type": "link", "to": "#x"}}),
        json!({"type": "toc", "depth": 9}),
        json!({"type": "pagebreak"}),
        json!({"type": "colbreak"}),
        json!({"type": "span", "text": {"type": "span", "text": {"type": "page_number"}}}),
        json!("x".repeat(5000)),
    ];
    rng.pick(&pool).clone()
}

const KEYS: &[&str] = &[
    "type",
    "text",
    "content",
    "items",
    "rows",
    "header",
    "columns",
    "style",
    "label",
    "level",
    "page",
    "margin",
    "size",
    "color",
    "fill",
    "stroke",
    "align",
    "numbering",
    "start",
    "to",
    "colspan",
    "rowspan",
    "indent",
    "tabs",
    "width",
    "paper",
    "footer",
    "first_header",
    "marker",
    "line_spacing",
    "extends",
    "kind",
    "theme",
    "styles",
    "info",
    "lang",
    "dir",
    "inset",
];

fn mutate(v: &mut Value, rng: &mut Rng, budget: &mut u32) {
    if *budget == 0 {
        return;
    }
    match rng.below(12) {
        0 => {
            *v = nasty(rng);
            *budget -= 1;
            return;
        }
        1 => {
            if let Value::Object(map) = v {
                let key = (*rng.pick(KEYS)).to_owned();
                map.insert(key, nasty(rng));
                *budget -= 1;
            }
        }
        2 => {
            if let Value::Object(map) = v
                && let Some(key) = map.keys().nth(rng.below(map.len())).cloned()
            {
                map.remove(&key);
                *budget -= 1;
            }
        }
        3 => {
            if let Value::Array(items) = v
                && !items.is_empty()
            {
                let i = rng.below(items.len());
                let copy = items[i].clone();
                for _ in 0..rng.below(4) {
                    items.push(copy.clone());
                }
                *budget -= 1;
            }
        }
        4 => {
            if let Value::Array(items) = v
                && !items.is_empty()
            {
                items.swap_remove(rng.below(items.len()));
                *budget -= 1;
            }
        }
        _ => {}
    }
    match v {
        Value::Object(map) => {
            for child in map.values_mut() {
                mutate(child, rng, budget);
            }
        }
        Value::Array(items) => {
            for child in items.iter_mut() {
                mutate(child, rng, budget);
            }
        }
        _ => {}
    }
}

fn run(json: &[u8], what: &str) -> bool {
    match hieratic::render(json, &options()) {
        Ok(bytes) => {
            let problems = Package::open(&bytes).problems();
            assert!(
                problems.is_empty(),
                "{what}: an unsound file:\n{}\ninput: {}",
                problems.join("\n"),
                String::from_utf8_lossy(json)
                    .chars()
                    .take(4000)
                    .collect::<String>()
            );
            true
        }
        Err(e) => {
            // Every error can be shown.
            assert!(!e.to_string().is_empty());
            false
        }
    }
}

#[test]
fn mutated_documents() {
    let examples = examples();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut rendered = 0;
    let rounds = 1500;
    for round in 0..rounds {
        let mut doc = rng.pick(&examples).clone();
        let mut budget = 1 + rng.below(4) as u32;
        mutate(&mut doc, &mut rng, &mut budget);
        let json = serde_json::to_vec(&doc).unwrap();
        if run(&json, &format!("round {round}")) {
            rendered += 1;
        }
    }
    // The test is only worth something if both outcomes happen often.
    assert!(
        rendered > rounds / 10,
        "only {rendered} of {rounds} documents rendered"
    );
    assert!(
        rendered < rounds * 9 / 10,
        "{rendered} of {rounds} rendered: the mutations are too tame"
    );
}

#[test]
fn damaged_bytes() {
    let path = format!(
        "{}/../../examples/contract.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let good = std::fs::read(path).unwrap();
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for round in 0..600 {
        let mut bytes = good.clone();
        for _ in 0..1 + rng.below(3) {
            let at = rng.below(bytes.len());
            match rng.below(4) {
                0 => bytes[at] = rng.next() as u8,
                1 => {
                    bytes.remove(at);
                }
                2 => bytes.insert(at, *rng.pick(b"{}[]\",:\\0-9e")),
                _ => bytes.truncate(at.max(1)),
            }
        }
        run(&bytes, &format!("damaged {round}"));
    }
}

#[test]
fn every_nasty_value_everywhere() {
    // Each nasty value in each property of a small document of every kind
    // of element.
    let base = json!({
        "hieratic": 1,
        "page": {"header": "h", "numbering": "1"},
        "styles": {"heading": {"numbering": "1.1"}, "S": {"size": 9}},
        "content": [
            {"type": "heading", "text": "h", "label": "l"},
            {"type": "paragraph", "style": "S", "text": ["a", {"type": "link", "to": "#l", "text": "b"}]},
            {"type": "list", "items": ["a", ["b", {"type": "enum", "items": ["c"]}]]},
            {"type": "table", "header": [["a", "b"]], "rows": [[{"content": "c", "colspan": 2}]]},
            {"type": "section", "page": {"landscape": true}, "content": [{"type": "quote", "content": "q"}, {"type": "code", "text": "c"}]},
            {"type": "toc"}
        ]
    });
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut paths: Vec<Vec<String>> = Vec::new();
    fn collect(v: &Value, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
        out.push(path.clone());
        match v {
            Value::Object(map) => {
                for (k, child) in map {
                    path.push(k.clone());
                    collect(child, path, out);
                    path.pop();
                }
            }
            Value::Array(items) => {
                for (i, child) in items.iter().enumerate() {
                    path.push(i.to_string());
                    collect(child, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
    collect(&base, &mut Vec::new(), &mut paths);
    let mut count = 0;
    for path in &paths {
        for _ in 0..12 {
            let mut doc = base.clone();
            let pointer = format!("/{}", path.join("/"));
            let target = if path.is_empty() {
                Some(&mut doc)
            } else {
                doc.pointer_mut(&pointer)
            };
            if let Some(target) = target {
                *target = nasty(&mut rng);
            }
            run(&serde_json::to_vec(&doc).unwrap(), &pointer);
            count += 1;
        }
    }
    assert!(count > 500);
}
