//! What an element says about the text in it although it has no text of its
//! own: the looks of text and paragraphs go on to its content. Properties
//! that the sibling for PDF names in other words are put into those of Word.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::decode::{Cx, Decode, Defs, Object, SizeFrom, decode_map};
use crate::model::{Inl, Inline, Par, Span, TextProps};
use crate::rough;

/// The elements whose properties for text and paragraphs go on to what is in
/// them, by the names of their types.
const VESSELS: [&str; 12] = [
    "Figure", "Columns", "Quote", "Boxed", "Pad", "Stack", "List", "Enum", "TermList", "Table",
    "Cell", "Note",
];

/// The elements that have no words of their own, or whose words have looks
/// that are set in other ways.
const DEAF: [(&str, &str); 5] = [
    (
        "Chart",
        "a chart has one font, one size and one colour for its words",
    ),
    (
        "Equation",
        "a formula has one font, one size and one colour",
    ),
    (
        "InlineMath",
        "a formula has one font, one size and one colour",
    ),
    (
        "DiagramSpec",
        "a diagram has the fonts and colours of its theme",
    ),
    ("Image", "a picture has no words"),
];

/// The properties of paragraphs that go on, beside those of text.
const OF_PARAGRAPHS: [&str; 12] = [
    "align",
    "justify",
    "first_line_indent",
    "hanging_indent",
    "hyphenate",
    "widow_control",
    "line_spacing",
    "line_numbers",
    "tabs",
    "leading",
    "par_spacing",
    "region",
];

/// Properties that say the same in other ways, or rule each other out: one
/// that is nearer goes before another that comes from around.
const SAME: [&[&str]; 6] = [
    &["bold", "weight"],
    &["align", "justify"],
    &["line_spacing", "leading"],
    &["par_spacing", "below"],
    &["lang", "region"],
    &["first_line_indent", "hanging_indent"],
];

/// Whether `key` is about text or paragraphs.
fn about_text(key: &str) -> bool {
    let mut names = Vec::new();
    TextProps::field_names(&mut names);
    names.contains(&key) || OF_PARAGRAPHS.contains(&key)
}

/// What an element does with a property it has no field for: `None` if it is
/// unknown, otherwise why it has no effect, if it has none.
pub(crate) fn passes(name: &str, key: &str) -> Option<Option<&'static str>> {
    if key == "smart_quotes" {
        let known = VESSELS.contains(&name)
            || ["Par", "Heading", "Title", "InlineQuote", "InlineBox"].contains(&name);
        return known.then_some(None);
    }
    if let Some((_, why)) = DEAF.iter().find(|(n, _)| *n == name) {
        return about_text(key).then_some(Some(*why));
    }
    (VESSELS.contains(&name) && about_text(key)).then_some(None)
}

/// Whether the element with this tag gives looks to what is in it.
pub(crate) fn gives(tag: &str) -> bool {
    matches!(
        tag,
        "figure"
            | "columns"
            | "quote"
            | "block"
            | "pad"
            | "stack"
            | "list"
            | "enum"
            | "terms"
            | "table"
            | "grid"
            | "footnote"
            | "endnote"
            | "rect"
            | "circle"
            | "ellipse"
            | "polygon"
            | "shape"
            | "textbox"
    )
}

/// The schema of the looks that go on from an element to its content.
pub(crate) fn handed_schema(defs: &mut Defs) -> Value {
    Par::schema(defs);
    // What is in it stands in those of a paragraph, which may still be
    // under way here; see `fill_handed`.
    defs.named("HandedOn", |_| json!({}))
}

/// Writes the schema of the looks that go on, when all others are there.
pub(crate) fn fill_handed(defs: &mut Map<String, Value>) {
    if !defs.contains_key("HandedOn") {
        return;
    }
    let par = defs.get("Par").and_then(|d| d["properties"].as_object());
    let mut all = par.cloned().unwrap_or_default();
    for (name, schema) in [
        (
            "leading",
            json!({ "$ref": "#/$defs/Length", "description": "The space between lines, instead of \"line_spacing\": 0.57em is single spacing." }),
        ),
        (
            "par_spacing",
            json!({ "$ref": "#/$defs/Length", "description": "The space below each paragraph, instead of \"below\"." }),
        ),
        (
            "region",
            json!({ "type": "string", "description": "The country of the language, such as \"CH\", where \"lang\" names none." }),
        ),
        (
            "smart_quotes",
            json!({ "type": "boolean", "description": "Whether straight quotation marks become those of the language." }),
        ),
    ] {
        all.entry(name).or_insert(schema);
    }
    if let Some(par) = defs.get_mut("Par") {
        par["properties"] = Value::Object(all.clone());
    }
    all.retain(|k, _| about_text(k) || k == "smart_quotes");
    let schema = json!({
        "description": "How the text in it looks and how its paragraphs are set. Each entry says it for itself where it differs.",
        "type": "object",
        "properties": all,
    });
    defs.insert("HandedOn".into(), schema);
}

/// Whether an element of this type gives looks to what is in it.
pub(crate) fn holds(name: &str) -> bool {
    VESSELS.contains(&name) || DEAF.iter().any(|(n, _)| *n == name)
}

/// The fields of the element with this tag, if it takes looks from around.
fn fields(tag: &str) -> Option<Vec<&'static str>> {
    let mut names = Vec::new();
    match tag {
        "paragraph" => Par::field_names(&mut names),
        "heading" => {
            crate::model::Heading::field_names(&mut names);
            // Its size and its weight say that it is one.
            names.retain(|n| !["size", "weight", "bold", "below"].contains(n));
        }
        "title" => {
            crate::model::Title::field_names(&mut names);
            names.retain(|n| !["size", "weight", "bold", "below"].contains(n));
        }
        "code" => {
            crate::model::Code::field_names(&mut names);
            names.retain(|n| !["font", "align", "justify", "line_numbers"].contains(n));
        }
        "list" => crate::model::List::field_names(&mut names),
        "enum" => crate::model::Enum::field_names(&mut names),
        "table" | "grid" => crate::model::Table::field_names(&mut names),
        "cell" => crate::model::Cell::field_names(&mut names),
        "block" => crate::arrange::Boxed::field_names(&mut names),
        "pad" => crate::arrange::Pad::field_names(&mut names),
        "stack" => crate::arrange::Stack::field_names(&mut names),
        "terms" => crate::arrange::TermList::field_names(&mut names),
        "figure" => crate::model::Figure::field_names(&mut names),
        "columns" => crate::turns::Columns::field_names(&mut names),
        "quote" => crate::model::Quote::field_names(&mut names),
        "footnote" | "endnote" => crate::model::Note::field_names(&mut names),
        "equation" => names.extend(["color", "align", "size"]),
        "chart" | "image" | "diagram" => names.push("align"),
        // Text in them says itself what it says.
        moved if crate::moved::is_moved(moved) && moved != "redact" => {}
        _ => return None,
    }
    Some(names)
}

/// Whether the looks go on to what is in the element.
fn holds_blocks(tag: &str) -> bool {
    matches!(
        tag,
        "list"
            | "enum"
            | "table"
            | "grid"
            | "cell"
            | "block"
            | "pad"
            | "stack"
            | "terms"
            | "figure"
            | "columns"
            | "quote"
            | "footnote"
            | "endnote"
    ) || is_shape(tag)
        || (crate::moved::is_moved(tag) && tag != "redact")
}

/// Whether the element is a shape that may hold text.
fn is_shape(tag: &str) -> bool {
    crate::shape::is_drawn(tag) && !matches!(tag, "group" | "barcode")
}

/// The line spacing of Word for the room between two lines that the sibling
/// measures from the letters of the one to those of the other.
fn lines(v: &Value, cx: &mut Cx) -> Option<Value> {
    let room = crate::values::Length::decode(v, cx)?.0 / cx.em.max(1.0);
    Some(json!(((room + 0.65) / 1.22).clamp(0.25, 10.0)))
}

/// The entry for `key`, however its words are joined.
fn entry<'m>(map: &'m Map<String, Value>, key: &str) -> Option<(&'m String, &'m Value)> {
    map.get_key_value(key)
        .or_else(|| map.get_key_value(&key.replace('_', "-")))
}

/// What the sibling's words for lines, paragraphs and places say in those of
/// Word.
pub(crate) fn translated(
    map: &Map<String, Value>,
    wanted: &dyn Fn(&str) -> bool,
    cx: &mut Cx,
) -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    if wanted("line_spacing")
        && let Some((key, v)) = entry(map, "leading")
        && !v.is_null()
        && entry(map, "line_spacing").is_none()
        && let Some(v) = cx.key(key, |cx| lines(v, cx))
    {
        out.push(("line_spacing", v));
    }
    if wanted("par_spacing")
        && let Some((key, v)) = entry(map, "par_spacing")
        && !v.is_null()
        && let Some(v) = cx.key(key, |cx| crate::values::Size::decode(v, cx))
    {
        out.push(("par_spacing", json!(v.0.0)));
    }
    if wanted("lang")
        && let Some((key, v)) = entry(map, "region")
        && !v.is_null()
    {
        let region = v.as_str().map(str::trim).filter(|r| {
            (r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic()))
                || (r.len() == 3 && r.bytes().all(|b| b.is_ascii_digit()))
        });
        match region {
            Some(region) => {
                let lang = map.get("lang").and_then(Value::as_str);
                let lang = lang.unwrap_or(cx.quoting.lang());
                let lang = lang.split(['-', '_']).next().unwrap_or("en");
                out.push((
                    "lang",
                    json!(format!("{lang}-{}", region.to_ascii_uppercase())),
                ));
            }
            None => cx.key(key, |cx| {
                cx.error_hint(
                    "this is not a region",
                    "write its code of two letters, such as \"CH\"",
                );
            }),
        }
    }
    out
}

/// The language an element says it is in, for its quotation marks.
fn spoken(map: &Map<String, Value>, cx: &Cx) -> Option<String> {
    let of = |key| map.get(key).and_then(Value::as_str).map(str::trim);
    let (lang, region) = (of("lang"), of("region"));
    if lang.is_none() && region.is_none() {
        return None;
    }
    let lang = lang.unwrap_or(cx.quoting.lang());
    Some(match region {
        Some(region) => {
            let lang = lang.split(['-', '_']).next().unwrap_or("en");
            format!("{lang}-{}", region.to_ascii_uppercase())
        }
        None => lang.to_owned(),
    })
}

/// Whether `map` has `key` itself or what says the same.
fn says(map: &Map<String, Value>, key: &str) -> bool {
    let same = SAME.iter().find(|all| all.contains(&key));
    let said = |k: &str| entry(map, k).is_some_and(|(_, v)| !v.is_null());
    said(key) || same.is_some_and(|all| all.iter().any(|k| said(k)))
}

/// Whether the size of what is right here is that of a style around it.
pub(crate) fn in_style(cx: &Cx) -> bool {
    matches!(cx.passed_from, SizeFrom::Style | SizeFrom::GrownStyle)
        && cx.passed.contains_key("size")
}

/// Ends that a style counts: content in a line has the size of that.
pub(crate) fn settle_line(cx: &mut Cx) {
    if in_style(cx) {
        std::sync::Arc::make_mut(&mut cx.passed).remove("size");
        cx.passed_from = SizeFrom::Said;
        cx.size_from = SizeFrom::Said;
    }
}

/// The size of text that no style around counts for.
pub(crate) fn plain_size(cx: &Cx) -> f64 {
    let handed = cx.handed.get("size").and_then(Value::as_f64);
    let normal = || cx.style_sizes.get("normal").copied();
    handed.or_else(normal).unwrap_or(11.0)
}

/// Makes the text that follows larger. `said` tells that an element around
/// says its size.
pub(crate) fn larger(by: f64, em: f64, said: bool, cx: &mut Cx) {
    let round = |size: f64| (size * 100.0).round() / 100.0;
    let plain = if in_style(cx) { plain_size(cx) } else { em };
    std::sync::Arc::make_mut(&mut cx.handed).insert("size".into(), json!(round(plain * by)));
    cx.em = round(em * by);
    if in_style(cx) {
        std::sync::Arc::make_mut(&mut cx.passed).insert("size".into(), json!(cx.em));
        cx.passed_from = SizeFrom::GrownStyle;
    }
    cx.size_from = if said {
        SizeFrom::Said
    } else {
        SizeFrom::Grown
    };
    cx.head_size = cx.head_size.map(|size| size * by);
    cx.box_plain = cx.box_plain.map(|size| round(size * by));
}

/// Takes back that the text around was made larger.
fn smaller(by: f64, cx: &mut Cx) {
    let em = cx.em;
    let back = |looks: &mut std::sync::Arc<Map<String, Value>>| {
        let size = looks
            .get("size")
            .and_then(|v| rough::length(v, em, Some(em)));
        if let Some(size) = size {
            std::sync::Arc::make_mut(looks).insert("size".into(), json!(size / by));
        }
    };
    back(&mut cx.handed);
    back(&mut cx.line_looks);
    back(&mut cx.passed);
    cx.line_em = cx.line_em.map(|em| em / by);
    cx.head_size = cx.head_size.map(|size| size / by);
    cx.em /= by;
}

/// Reads an element with the looks from around, and gives its own to what is
/// in it.
pub(crate) fn around<T>(
    tag: &str,
    map: &Map<String, Value>,
    cx: &mut Cx,
    read: impl FnOnce(&mut Cx) -> T,
) -> T {
    let smart = entry(map, "smart_quotes")
        .filter(|(_, v)| !v.is_null() && !crate::model::is_span(tag))
        .and_then(|(key, v)| cx.key(key, |cx| Decode::decode(v, cx)))
        .map(|smart| cx.quoting.switch(smart));
    let spoken = (!crate::model::is_span(tag))
        .then(|| spoken(map, cx))
        .flatten()
        .map(|lang| cx.quoting.speak(lang));
    let drawn = is_shape(tag);
    let known = fields(tag);
    let before = cx.handed.clone();
    let em = cx.em;
    let looks = cx.line_looks.clone();
    let passed = cx.passed.clone();
    let line_em = cx.line_em;
    let grown = cx.grown;
    let from = (cx.size_from, cx.passed_from, cx.line_from, cx.head_size);
    let says_size = says(map, "size");
    if let Some(by) = crate::moved::enlarged_by(map) {
        // It is read in the size the text around had before, and made larger
        // with all that is in it then.
        smaller(by, cx);
    }
    if holds_blocks(tag)
        && !is_shape(tag)
        && !crate::moved::is_moved(tag)
        && rough::styled(tag).is_none()
        && (tag != "figure" || says_size)
        && matches!(cx.passed_from, SizeFrom::Style | SizeFrom::GrownStyle)
    {
        // Word does not hand the size of a style on to what is in such.
        std::sync::Arc::make_mut(&mut cx.passed).remove("size");
        cx.passed_from = SizeFrom::Said;
        cx.em = plain_size(cx);
    }
    let listed = cx.box_plain;
    if let Some(size) = listed
        && !matches!(tag, "textbox" | "figure")
    {
        if holds_blocks(tag) && !crate::moved::is_moved(tag) {
            cx.box_plain = None;
        }
        let own_share = says_size && rough::styled(tag).is_some();
        if holds_blocks(tag) && !drawn && !crate::moved::is_moved(tag) && !own_share {
            std::sync::Arc::make_mut(&mut cx.handed).insert("size".into(), json!(size));
            cx.em = size;
        }
    }
    let plain = tag == "paragraph" && !map.contains_key("style");
    if matches!(tag, "paragraph" | "heading" | "title") {
        cx.line_em = None;
    }
    if crate::model::is_span(tag) || tag == "link" {
        in_line(tag, map, cx);
        if says_size {
            cx.line_from = SizeFrom::Said;
        }
    }
    if known.is_some() || drawn {
        let known = known.unwrap_or_default();
        let (given, mut rest): (Map<_, _>, Map<_, _>) =
            (*cx.handed).clone().into_iter().partition(|(k, _)| {
                known.contains(&k.as_str())
                    || (k == "par_spacing" && !holds_blocks(tag) && known.contains(&"above"))
            });
        // What the element says itself is not asked of those around it.
        cx.given = given.into_iter().filter(|(k, _)| !says(map, k)).collect();
        let of_style = cx.passed.get("size").and_then(Value::as_f64);
        let of_style = of_style
            .filter(|_| plain && matches!(cx.passed_from, SizeFrom::Style | SizeFrom::GrownStyle));
        if let Some(size) = of_style {
            // A share of the size counts in that.
            cx.em = size;
            if !says_size && cx.size_from != SizeFrom::Said {
                cx.given.remove("size");
            }
            if !says_size && cx.passed_from == SizeFrom::GrownStyle {
                cx.given.insert("size".into(), json!(size));
            }
        }
        if matches!(tag, "paragraph" | "heading" | "title") {
            let em = cx.em;
            let own = words(map, &cx.given);
            let size = own.get("size").and_then(|v| rough::length(v, em, Some(em)));
            // What is drawn in the line takes the size of a style as well.
            cx.line_from = if !says_size
                && of_style.is_none()
                && size.is_some()
                && cx.size_from == SizeFrom::Grown
            {
                SizeFrom::Grown
            } else {
                SizeFrom::Said
            };
            let usual = rough::usual(tag, map, &cx.style_sizes);
            let of_a_style = in_style(cx);
            // In a quotation paragraphs have the style of that.
            let passed = || cx.passed.get("size").and_then(Value::as_f64);
            cx.line_em = size.or_else(|| {
                if plain {
                    passed().or(usual)
                } else if matches!(tag, "heading" | "title") {
                    cx.head_size.or(usual)
                } else {
                    // What an element around says counts for more.
                    passed().filter(|_| !of_a_style).or(usual)
                }
            });
            cx.line_looks = std::sync::Arc::new(own);
            if !says_size
                && !plain
                && !cx.given.contains_key("size")
                && let Some(size) = cx.line_em
            {
                // A share counts in the size its style has.
                cx.em = size;
            }
        }
        let moved = crate::moved::is_moved(tag) && tag != "redact";
        if moved && cx.line_em.is_none() && in_style(cx) {
            // It stays where the style counts, also for what is in it.
            cx.has_size = false;
        } else if is_shape(tag) || moved {
            // What elements of Word hand on by themselves ends at the edge of
            // a shape.
            if in_style(cx) && cx.line_em.is_none() {
                // That of plain text does not count here.
                rest.remove("size");
            }
            let around = cx.line_looks.iter().chain(cx.passed.iter());
            for (k, v) in around.filter(|(k, _)| !NOT_IN_SHAPES.contains(&k.as_str())) {
                if !rest.contains_key(k) && !says(&rest, k) {
                    rest.insert(k.clone(), v.clone());
                }
            }
            let has_size = cx.line_em.is_some() || cx.passed.contains_key("size");
            let passed = cx.passed.get("size").and_then(Value::as_f64);
            let normal = || cx.style_sizes.get("normal").copied();
            let size = cx.line_em.or(passed);
            let size =
                size.or_else(|| normal().filter(|_| !has_size && !rest.contains_key("size")));
            if let Some(size) = size {
                cx.em = size;
            }
            if has_size && !says_size {
                let from = if cx.line_em.is_some() {
                    cx.line_from
                } else {
                    cx.passed_from
                };
                cx.size_from = match from {
                    // What a shape holds has it from that, not from a style.
                    SizeFrom::Style | SizeFrom::GrownStyle => SizeFrom::Said,
                    from => from,
                };
            }
            cx.line_em = None;
            // Content that stays in its line has the size of that already.
            if is_shape(tag) && has_size && !rest.contains_key("size") {
                rest.insert("size".into(), json!(cx.em));
            }
            if is_shape(tag) {
                cx.head_size = None;
            }
            cx.has_size = has_size;
            cx.line_looks = Default::default();
            cx.passed = Default::default();
        } else if holds_blocks(tag) {
            let all = words(map, &cx.given);
            let given = if says_size {
                SizeFrom::Said
            } else {
                cx.size_from
            };
            let size = all.get("size").or(rest.get("size")).cloned();
            let own = all.into_iter().filter(|(k, _)| known.contains(&k.as_str()));
            let mut own: Map<_, _> = own.collect();
            let mut boxed = own.contains_key("size");
            if let Some(name) = rough::styled(tag) {
                let passed = || cx.passed.get("size").cloned();
                let style = |size: &f64| (json!(size), SizeFrom::Style);
                // Where it was noted, the style counts.
                let grown = map.get(rough::QUOTED).cloned();
                let grown = grown.map(|size| (size, SizeFrom::GrownStyle));
                let found = match size {
                    _ if grown.is_some() => grown,
                    Some(size) if given == SizeFrom::Said => Some((size, given)),
                    size => passed()
                        .filter(|_| cx.passed_from == SizeFrom::Said)
                        .map(|size| (size, SizeFrom::Said))
                        .or_else(|| cx.style_sizes.get(name).map(style))
                        .or_else(|| size.map(|size| (size, given))),
                };
                if let Some((size, from)) = found {
                    if matches!(from, SizeFrom::Style | SizeFrom::GrownStyle)
                        && let Some(size) = size.as_f64()
                    {
                        cx.em = size;
                        boxed = false;
                    }
                    own.insert("size".into(), size);
                    cx.passed_from = from;
                } else if in_style(cx) {
                    // It has a style of its own, which says nothing.
                    std::sync::Arc::make_mut(&mut cx.passed).remove("size");
                    cx.passed_from = SizeFrom::Said;
                    cx.em = plain_size(cx);
                }
            } else if own.contains_key("size") {
                cx.passed_from = given;
            }
            boxed &= tag != "quote";
            hand_on(own, cx);
            if boxed {
                let size = cx.passed.get("size").and_then(Value::as_f64);
                cx.head_size = size.filter(|_| given == SizeFrom::Said);
            }
        }
        if holds_blocks(tag) {
            if rough::styled(tag).is_some()
                && in_style(cx)
                && let Some(size) = cx.given.remove("size")
            {
                // It only counts where the style does not.
                rest.insert("size".into(), size);
            }
            rest.retain(|k, _| !says(map, k));
            if says_size {
                cx.size_from = SizeFrom::Said;
            }
            own(tag, &known, map, &mut rest, cx);
            if tag == "terms" {
                // Its paragraphs are set by the list.
                rest.retain(|k, _| !["first_line_indent", "hanging_indent"].contains(&k.as_str()));
            }
            if let Some(size) = rest.get("size").and_then(Value::as_f64)
                && !in_style(cx)
            {
                cx.em = size;
            }
        } else {
            rest.clear();
        }
        cx.handed = std::sync::Arc::new(rest);
    }
    let out = read(cx);
    cx.given = Map::new();
    cx.handed = before;
    cx.em = em;
    cx.line_looks = looks;
    cx.passed = passed;
    cx.line_em = line_em;
    cx.grown = grown;
    (cx.size_from, cx.passed_from, cx.line_from, cx.head_size) = from;
    cx.box_plain = listed;
    if let Some(smart) = smart {
        cx.quoting.switch(smart);
    }
    if let Some(lang) = spoken {
        cx.quoting.speak(lang);
    }
    out
}

/// What a shape does not take from the line it stands in: what belongs to a
/// line as a whole, and the size, which is worked out.
const NOT_IN_SHAPES: [&str; 3] = ["overline", "word_spacing", "size"];

/// Notes what a piece of a line says about the words in it.
fn in_line(tag: &str, map: &Map<String, Value>, cx: &mut Cx) {
    let mut own = words(map, &Map::new());
    let usual = match tag {
        "strong" => Some("bold"),
        "emph" => Some("italic"),
        "underline" => Some("underline"),
        "strike" => Some("strike"),
        "smallcaps" => Some("smallcaps"),
        _ => None,
    };
    if let Some(key) = usual
        && !says(&own, key)
    {
        own.insert(key.into(), json!(true));
    }
    let around = cx.line_em.unwrap_or(cx.em);
    if let Some(size) = own
        .get("size")
        .and_then(|v| rough::length(v, around, Some(around)))
    {
        cx.line_em = Some(size);
    }
    if own.is_empty() {
        return;
    }
    for (k, v) in cx.line_looks.iter() {
        if !says(&own, k) {
            own.insert(k.clone(), v.clone());
        }
    }
    cx.line_looks = std::sync::Arc::new(own);
}

/// Reads a row of a table, whose looks go on to its cells.
pub(crate) fn in_row<T>(
    map: &Map<String, Value>,
    cx: &mut Cx,
    read: impl FnOnce(&mut Cx) -> T,
) -> T {
    let looks = (cx.handed.clone(), cx.passed.clone());
    let from = (cx.passed_from, cx.head_size);
    let own = words(map, &Map::new());
    let said = own.contains_key("size");
    if !own.is_empty() {
        std::sync::Arc::make_mut(&mut cx.handed).retain(|k, _| !says(map, k));
    }
    hand_on(own, cx);
    if said {
        cx.passed_from = SizeFrom::Said;
        cx.head_size = cx.passed.get("size").and_then(Value::as_f64);
    }
    let out = read(cx);
    (cx.handed, cx.passed) = looks;
    (cx.passed_from, cx.head_size) = from;
    out
}

/// Reads the content of a header or a footer, which has the size of its
/// style.
pub(crate) fn in_edge<T>(name: &str, cx: &mut Cx, read: impl FnOnce(&mut Cx) -> T) -> T {
    let size = cx.style_sizes.get(name).copied();
    let Some(size) = size.or((cx.template.is_none()).then_some(9.0)) else {
        return read(cx);
    };
    let before = (cx.em, cx.passed.clone(), cx.passed_from);
    cx.em = size;
    std::sync::Arc::make_mut(&mut cx.passed).insert("size".into(), json!(size));
    cx.passed_from = SizeFrom::Style;
    let out = read(cx);
    (cx.em, cx.passed, cx.passed_from) = before;
    out
}

/// Reads a note, whose text has the size of its style wherever it is
/// referred to. Nothing that stands there counts for it.
pub(crate) fn in_note<T>(name: &str, cx: &mut Cx, read: impl FnOnce(&mut Cx) -> T) -> T {
    let own = cx.style_sizes.get(name).copied().unwrap_or(9.0);
    let styles = cx.style_sizes.clone();
    let around = (cx.handed.clone(), cx.passed.clone(), cx.line_looks.clone());
    let sizes = (cx.em, cx.line_em, cx.box_plain);
    let from = (cx.size_from, cx.passed_from, cx.line_from, cx.head_size);
    let known = &mut cx.note_sizes[usize::from(name == "endnote")];
    let within = known.get_or_insert_with(|| {
        let mut within = (*styles).clone();
        within.insert("normal".into(), own);
        within.remove("list");
        within.remove("quote");
        std::sync::Arc::new(within)
    });
    cx.style_sizes = within.clone();
    (cx.em, cx.line_em, cx.box_plain) = (own, None, None);
    for looks in [&mut cx.handed, &mut cx.passed, &mut cx.line_looks] {
        if looks.contains_key("size") {
            std::sync::Arc::make_mut(looks).remove("size");
        }
    }
    (cx.size_from, cx.passed_from) = (SizeFrom::Style, SizeFrom::Style);
    (cx.line_from, cx.head_size) = (SizeFrom::Said, None);
    let out = read(cx);
    cx.style_sizes = styles;
    (cx.handed, cx.passed, cx.line_looks) = around;
    (cx.em, cx.line_em, cx.box_plain) = sizes;
    (cx.size_from, cx.passed_from, cx.line_from, cx.head_size) = from;
    out
}

/// Notes looks that Word hands on from an element to the text in it.
pub(crate) fn hand_on(own: Map<String, Value>, cx: &mut Cx) {
    if own.is_empty() {
        return;
    }
    let mut passed = (*cx.passed).clone();
    for k in own.keys() {
        passed.retain(|old, _| {
            !SAME
                .iter()
                .any(|s| s.contains(&&**old) && s.contains(&&**k))
        });
    }
    passed.extend(own);
    // It counts in the size that is around here.
    let size = passed
        .get("size")
        .filter(|v| v.is_string())
        .and_then(|v| rough::length(v, cx.em, Some(cx.em)));
    if let Some(size) = size {
        passed.insert("size".into(), json!(size));
    }
    cx.passed = std::sync::Arc::new(passed);
}

/// What a paragraph says about its words, itself or by what is around it.
pub(crate) fn words(map: &Map<String, Value>, given: &Map<String, Value>) -> Map<String, Value> {
    let mut names = Vec::new();
    TextProps::field_names(&mut names);
    let mut out = Map::new();
    for (k, v) in map.iter().chain(given) {
        let k = k.replace('-', "_");
        if names.contains(&k.as_str()) && !v.is_null() {
            out.entry(k).or_insert_with(|| v.clone());
        }
    }
    out
}

/// Adds what the element says about its content to `rest`.
fn own(
    tag: &str,
    known: &[&str],
    map: &Map<String, Value>,
    rest: &mut Map<String, Value>,
    cx: &mut Cx,
) {
    let mut probe = Par::default();
    // All else is measured in the size, so that comes first.
    let size = map.iter().filter(|(k, _)| *k == "size");
    for (key, v) in size.chain(map.iter().filter(|(k, _)| *k != "size")) {
        let k = key.replace('-', "_");
        if known.contains(&k.as_str())
            || ["leading", "par_spacing", "region"].contains(&k.as_str())
            || v.is_null()
            || !about_text(&k)
            || (is_shape(tag) && crate::shape::takes(tag, &k))
            || (tag == "place" && k == "align")
        {
            continue;
        }
        let before = cx.problem_count();
        cx.key(key, |cx| probe.set_field(&k, v, cx));
        if cx.problem_count() > before {
            continue;
        }
        let v = match (&probe.props.size, k.as_str()) {
            // A share of the size around is worked out here.
            (Some(size), "size") => {
                cx.em = size.0.0;
                json!(size.0.0)
            }
            _ => v.clone(),
        };
        rest.insert(k, v);
    }
    for (key, v) in translated(map, &|k| !known.contains(&k), cx) {
        rest.insert(key.into(), v);
    }
}

/// Sets what came from around, once the element has read its own.
pub(crate) fn settle<T: Object>(out: &mut T, given: Map<String, Value>, cx: &mut Cx) {
    for (key, v) in given {
        let key = if key == "par_spacing" { "below" } else { &key };
        // It was checked where it was written.
        let told = cx.told.len();
        out.set_field(key, &v, cx);
        cx.told.truncate(told);
    }
}

/// Text in a line with the looks from around.
pub(crate) fn dressed(text: Inline, cx: &mut Cx) -> Inline {
    if cx.handed.is_empty() || text.0.is_empty() {
        return text;
    }
    let mut names = Vec::new();
    TextProps::field_names(&mut names);
    let looks = (*cx.handed).clone().into_iter();
    let looks: Map<String, Value> = looks.filter(|(k, _)| names.contains(&k.as_str())).collect();
    if looks.is_empty() {
        return text;
    }
    let told = cx.told.len();
    let props: TextProps = decode_map(&looks, cx, &[]);
    cx.told.truncate(told);
    Inline(vec![Inl::Span(Span {
        text,
        kind: AROUND.into(),
        props,
        ..Span::default()
    })])
}

/// The kind of a piece of text that only has the looks from around.
pub(crate) const AROUND: &str = "around";

/// The looks from around that a whole text has.
pub(crate) fn dress(text: &Inline) -> Option<&TextProps> {
    match &text.0[..] {
        [Inl::Span(whole)] if whole.kind == AROUND => Some(&whole.props),
        _ => None,
    }
}

/// Reads a paragraph that is written as a list of its pieces.
pub(crate) fn pieces<T>(cx: &mut Cx, read: impl FnOnce(&mut Cx) -> T) -> (Par, T) {
    let nothing = Map::new();
    around("paragraph", &nothing, cx, |cx| {
        let par = decode_map(&nothing, cx, &[]);
        (par, read(cx))
    })
}

/// A paragraph of plain text with the looks from around.
pub(crate) fn paragraph(cx: &mut Cx) -> Par {
    if cx.handed.is_empty() && cx.passed_from != SizeFrom::GrownStyle {
        return Par::default();
    }
    let nothing = Map::new();
    around("paragraph", &nothing, cx, |cx| {
        decode_map(&nothing, cx, &[])
    })
}

/// What Word knows only at the words themselves, as a style or the whole
/// document says it.
pub(crate) const AT_WORDS: [&str; 3] = ["overline", "word_spacing", "case"];

fn at_words(map: &Map<String, Value>) -> Map<String, Value> {
    AT_WORDS
        .iter()
        .filter_map(|k| entry(map, k).map(|(_, v)| ((*k).to_owned(), v.clone())))
        .collect()
}

/// Looks at the document before it is read: what it and its styles say about
/// words.
pub(crate) fn prepare(document: &Map<String, Value>, cx: &mut Cx) {
    let mut whole = at_words(document);
    let styles = document.get("styles").and_then(Value::as_object);
    // Word knows capitals by itself. Only small letters are written, and then
    // whatever takes them back counts as well.
    let lower = |m: &Map<String, Value>| {
        let case = m.get("case").and_then(Value::as_str);
        case.is_some_and(|c| c.trim().to_ascii_lowercase().starts_with("lower"))
    };
    let small = lower(document)
        || styles.is_some_and(|s| s.values().filter_map(Value::as_object).any(lower));
    if !lower(document) {
        whole.remove("case");
    }
    cx.handed = std::sync::Arc::new(whole);
    let nothing = Map::new();
    let styles = styles.unwrap_or(&nothing);
    cx.style_sizes = std::sync::Arc::new(sizes(document, styles, cx));
    if let Some(size) = cx.style_sizes.get("normal") {
        cx.em = *size;
    }
    for (name, style) in styles.iter().take(crate::model::MAX_STYLES) {
        let mut all = Map::new();
        let mut next = style.as_object();
        // A style may be built on others; a circle is reported elsewhere.
        for _ in 0..16 {
            let Some(map) = next else { break };
            for (k, v) in at_words(map) {
                all.entry(k).or_insert(v);
            }
            next = map
                .get("extends")
                .and_then(Value::as_str)
                .and_then(|n| styles.get(n))
                .and_then(Value::as_object);
        }
        if !small {
            all.remove("case");
        }
        if !all.is_empty() {
            cx.word_looks.insert(name.clone(), all);
        }
    }
}

/// The size the document says for all its text, and the name of the style
/// that says it, the last one counting.
fn whole_size(document: &Map<String, Value>, cx: &Cx) -> Option<(Option<&'static str>, f64)> {
    let styles = document.get("styles").and_then(Value::as_object);
    let base = cx.template.as_ref().and_then(|t| t.letters_of("normal"));
    let size = |v: &Value, em: f64| crate::rough::length(v, em, None);
    let mut found = document
        .get("size")
        .filter(|_| cx.template.is_none())
        .and_then(|v| size(v, 11.0))
        .map(|size| (None, size));
    for name in ["paragraph", "normal"] {
        let own = styles.and_then(|s| s.get(name)).and_then(|s| s.get("size"));
        let em = found.map(|f| f.1).or(base).unwrap_or(11.0);
        if let Some(size) = own.and_then(|v| size(v, em)) {
            found = Some((Some(name), size));
        }
    }
    found
}

/// The document with the sizes of plain text in points, if it says a share:
/// all else is a share of those.
pub(crate) fn in_points(document: &Map<String, Value>, cx: &Cx) -> Option<Map<String, Value>> {
    let share = |v: Option<&Value>| {
        let text = v.and_then(|v| v.get("size")).and_then(Value::as_str);
        text.is_some_and(|s| s.trim().ends_with("em"))
    };
    let styles = document.get("styles");
    let named = |name: &str| share(styles.and_then(|s| s.get(name)));
    let own = document.get("size").and_then(Value::as_str);
    let own = own.is_some_and(|s| s.trim().ends_with("em"));
    if !own && !named("paragraph") && !named("normal") {
        return None;
    }
    let mut out = document.clone();
    for name in ["paragraph", "normal"] {
        if !named(name) {
            continue;
        }
        // What comes later does not count for this one.
        let mut until = document.clone();
        if name == "paragraph"
            && let Some(Value::Object(styles)) = until.get_mut("styles")
        {
            styles.remove("normal");
        }
        if let Some((Some(_), size)) = whole_size(&until, cx)
            && let Some(Value::Object(styles)) = out.get_mut("styles")
            && let Some(Value::Object(style)) = styles.get_mut(name)
        {
            style.insert("size".into(), json!(size));
        }
    }
    if own {
        let size = document.get("size");
        if let Some(size) = size.and_then(|v| crate::rough::length(v, 11.0, None)) {
            out.insert("size".into(), json!(size));
        }
    }
    Some(out)
}

/// The sizes of letters that styles set, also those they are built on.
fn sizes(
    document: &Map<String, Value>,
    styles: &Map<String, Value>,
    cx: &Cx,
) -> BTreeMap<String, f64> {
    let template = cx.template.as_ref();
    let old = template.map_or_else(BTreeMap::new, |t| t.letters());
    let mut out = old.clone();
    if let Some((_, size)) = whole_size(document, cx) {
        out.insert("normal".into(), size);
    }
    let em = out.get("normal").copied().unwrap_or(11.0);
    let said = |name: &str| {
        let v = styles.get(name)?.get("size")?;
        crate::rough::length(v, em, None)
    };
    let of = |name: &str| -> Option<f64> {
        let mut next = Some(name);
        for _ in 0..16 {
            let name = next?;
            // The levels of headings have a style in common.
            let level = name.strip_prefix("heading").is_some_and(|n| !n.is_empty());
            let known = said(name)
                .or_else(|| said("heading").filter(|_| level))
                .or_else(|| old.get(name).copied())
                .or_else(|| crate::rough::built_in(name));
            if known.is_some() {
                return known;
            }
            next = styles.get(name)?.get("extends").and_then(Value::as_str);
        }
        None
    };
    for name in styles.keys().take(crate::model::MAX_STYLES) {
        if !(name == "normal" && out.contains_key("normal"))
            && let Some(size) = of(name)
        {
            out.insert(name.clone(), size);
        }
    }
    out
}

/// What the style of an element says about words.
pub(crate) fn of_style(name: &str, map: &Map<String, Value>, cx: &Cx) -> Map<String, Value> {
    if cx.word_looks.is_empty() {
        return Map::new();
    }
    let style = map.get("style").and_then(Value::as_str);
    let found = match (name, style) {
        ("Par" | "Heading" | "Title" | "Code" | "Span" | "List" | "Enum", Some(style)) => {
            let style = if style == "paragraph" {
                "normal"
            } else {
                style
            };
            cx.word_looks.get(style)
        }
        ("Par", None) => cx.word_looks.get("normal"),
        ("Title", None) => cx.word_looks.get("title"),
        ("Code", None) => cx.word_looks.get("code"),
        ("Heading", None) => {
            let level = map.get("level").and_then(Value::as_u64).unwrap_or(1);
            let own = cx.word_looks.get(&format!("heading{level}"));
            own.or_else(|| cx.word_looks.get("heading"))
        }
        _ => None,
    };
    let mut found = found.cloned().unwrap_or_default();
    found.retain(|k, _| entry(map, k).is_none());
    found
}
