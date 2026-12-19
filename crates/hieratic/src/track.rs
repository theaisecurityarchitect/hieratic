//! Tracked changes of whole blocks, rows of tables and of the look.
//!
//! What was added or taken out is written as usual first. Then the marks
//! are set in the finished XML: at every run, at the end of every paragraph
//! and at every row, as Word does.

use serde_json::{Map, Value, json};

use crate::decode::{Cx, Decode, Defs, decode_map};
use crate::model::{Content, ParProps, StyleRef, TextProps, normal_date, one_line};
use crate::object;
use crate::xml::{Element, Node};

object! {
    /// Blocks marked as added or as taken out: a tracked change, which the
    /// reader accepts or refuses.
    pub struct BlockChange {
        /// The blocks.
        pub content: Content,
        /// Who made the change. By default the first author of the document.
        pub author: Option<String>,
        /// When, as "2026-01-31" or "2026-01-31T12:00:00Z". No date by default.
        pub date: Option<String>,
        /// Set by the element: "deleted" takes blocks out, "inserted" adds them.
        pub deleted: bool,
    }
    required(content)
}

object! {
    /// How a row of a table was changed.
    pub struct RowChange {
        /// "inserted" or "deleted".
        pub kind: String,
        /// Who made the change. By default the first author of the document.
        pub author: Option<String>,
        /// When, as "2026-01-31" or "2026-01-31T12:00:00Z". No date by default.
        pub date: Option<String>,
    }
    required(kind)
}

/// "inserted", "deleted", or an object that says who and when as well.
#[derive(Debug, Clone, PartialEq)]
pub struct RowChanged {
    /// Whether the row was taken out.
    pub deleted: bool,
    /// Who and when.
    pub by: RowChange,
}

/// Whether a row says that it was taken out (`true`) or added. What is
/// wrong with it is said when it is read.
pub fn row_kind(change: &Value) -> Option<bool> {
    let kind = change.get("kind").unwrap_or(change);
    match kind.as_str()? {
        "deleted" => Some(true),
        "inserted" => Some(false),
        _ => None,
    }
}

impl Decode for RowChanged {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let mut by = match v {
            Value::String(kind) => RowChange {
                kind: kind.clone(),
                ..RowChange::default()
            },
            Value::Object(map) => decode_map(map, cx, &[]),
            _ => {
                cx.expected("\"inserted\" or \"deleted\"", v);
                return None;
            }
        };
        check_signature(&by.author, &mut by.date, cx);
        let deleted = match by.kind.as_str() {
            "inserted" => false,
            "deleted" => true,
            _ => {
                cx.error_hint(
                    "a row is \"inserted\" or \"deleted\"",
                    "write \"change\": \"inserted\"",
                );
                return None;
            }
        };
        Some(Self { deleted, by })
    }

    fn schema(defs: &mut Defs) -> Value {
        let by = RowChange::schema(defs);
        json!({ "anyOf": [{ "enum": ["inserted", "deleted"] }, by] })
    }
}

object! {
    /// The look of a text before a tracked change of its look.
    pub struct SpanWas {
        /// Who made the change. By default the first author of the document.
        pub author: Option<String>,
        /// When, as "2026-01-31" or "2026-01-31T12:00:00Z". No date by default.
        pub date: Option<String>,
    }
    flatten(props: TextProps)
}

object! {
    /// The look of a paragraph before a tracked change of its look.
    pub struct ParWas {
        /// The paragraph style it had.
        pub style: Option<StyleRef>,
        /// Who made the change. By default the first author of the document.
        pub author: Option<String>,
        /// When, as "2026-01-31" or "2026-01-31T12:00:00Z". No date by default.
        pub date: Option<String>,
    }
    flatten(par: ParProps)
}

/// Checks who signs a change, and when. The date is put into the form Word
/// stores.
pub fn check_signature(author: &Option<String>, date: &mut Option<String>, cx: &mut Cx) {
    if author.as_ref().is_some_and(|a| !one_line(a, 255)) {
        cx.key("author", |cx| {
            cx.error("this has 1 to 255 characters on one line", None);
        });
    }
    if let Some(given) = date {
        match normal_date(given) {
            Some(normal) => *date = Some(normal),
            None => {
                let message = format!("\"{}\" is not a date", crate::decode::shorten(given));
                cx.key("date", |cx| {
                    cx.error_hint(message, "write \"2026-01-31\" or \"2026-01-31T12:00:00Z\"");
                });
            }
        }
    }
}

/// Says that changes do not stand in one another.
pub fn nested(cx: &mut Cx) {
    cx.error_hint(
        "a tracked change cannot stand in another one",
        "put the two beside each other",
    );
}

/// The elements that deleted content can hold.
const PLAIN: &[&str] = &[
    "paragraph",
    "heading",
    "list",
    "enum",
    "table",
    "grid",
    "block",
    "pad",
    "stack",
    "terms",
    "quote",
    "code",
    "divider",
    "space",
    "link",
    "linebreak",
    "tab",
];

/// Whether an element can stand where it does: deleted content is not part
/// of the document any more, so nothing in it is counted or referred to.
pub fn allowed(tag: &str, span: bool, cx: &mut Cx) -> bool {
    let Some(deleted) = cx.in_tracked else {
        return true;
    };
    if matches!(tag, "inserted" | "deleted") {
        nested(cx);
        return false;
    }
    if deleted && !span && !PLAIN.contains(&tag) {
        cx.error_hint(
            format!("content that is marked as deleted cannot hold the element \"{tag}\""),
            "it can hold paragraphs, headings, lists, tables, quotes, code and links",
        );
        return false;
    }
    if matches!(tag, "section" | "bibliography" | "toc" | "index") {
        cx.error_hint(
            format!("content that is marked as inserted cannot hold the element \"{tag}\""),
            "put it beside the change",
        );
        return false;
    }
    true
}

/// Reads blocks that were added or taken out.
pub fn decode_block_change(
    map: &Map<String, Value>,
    deleted: bool,
    cx: &mut Cx,
) -> Option<BlockChange> {
    if map.contains_key("text") {
        cx.key("text", |cx| {
            cx.error_hint(
                "a tracked change has \"text\" or \"content\", not both",
                "use \"content\" for whole blocks and \"text\" for words in a line",
            );
        });
        return None;
    }
    if cx.in_tracked.is_some() {
        nested(cx);
        return None;
    }
    cx.in_tracked = Some(deleted);
    let mut change: BlockChange = decode_map(map, cx, &["type", "deleted"]);
    cx.in_tracked = None;
    change.deleted = deleted;
    check_signature(&change.author, &mut change.date, cx);
    if change.content.0.is_empty() && cx.is_ok() {
        cx.key("content", |cx| {
            cx.error("a tracked change needs content", None)
        });
    }
    Some(change)
}

// ---------------------------------------------------------------------------
// Marks in finished XML
// ---------------------------------------------------------------------------

/// Who made a change, when, and whether it took something out.
#[derive(Debug, Clone, Copy)]
pub struct Mark<'a> {
    /// Whether it took something out.
    pub deleted: bool,
    /// Who.
    pub author: &'a str,
    /// When, as Word stores it.
    pub date: Option<&'a str>,
}

impl Mark<'_> {
    fn element(&self, id: u32, children: Vec<Node>) -> Element {
        let name = if self.deleted { "w:del" } else { "w:ins" };
        Element {
            name: name.into(),
            attrs: signature(id, self.author, self.date),
            children,
        }
    }
}

impl Mark<'_> {
    /// The two ends of a range that says that the edge of a control in it
    /// was added or taken out.
    fn around_control(&self, id: u32) -> [Node; 2] {
        let kind = if self.deleted { "Del" } else { "Ins" };
        let one = |end: &str, attrs| {
            Node::Element(Element {
                name: format!("w:customXml{kind}Range{end}"),
                attrs,
                children: Vec::new(),
            })
        };
        [
            one("Start", signature(id, self.author, self.date)),
            one("End", vec![("w:id".to_owned(), id.to_string())]),
        ]
    }
}

/// The attributes of a tracked change.
pub fn signature(id: u32, author: &str, date: Option<&str>) -> Vec<(String, String)> {
    let mut attrs = vec![
        ("w:id".to_owned(), id.to_string()),
        ("w:author".to_owned(), author.to_owned()),
    ];
    attrs.extend(date.map(|d| ("w:date".to_owned(), d.to_owned())));
    attrs
}

/// Marks blocks: paragraphs, tables, and what stands in controls. `id`
/// gives a new number for every mark.
pub fn blocks(nodes: &mut [Node], mark: &Mark, id: &mut impl FnMut() -> u32) {
    for node in nodes {
        let Node::Element(e) = node else { continue };
        match e.name.as_str() {
            "w:p" => paragraph(e, mark, id),
            "w:tr" => row(e, mark, id),
            "w:tbl" | "w:sdt" | "w:sdtContent" | "w:tc" | "w:customXml" => {
                blocks(&mut e.children, mark, id);
            }
            _ => {}
        }
    }
}

/// Marks a paragraph: its runs, and its end.
fn paragraph(p: &mut Element, mark: &Mark, id: &mut impl FnMut() -> u32) {
    let children = std::mem::take(&mut p.children);
    p.children = runs(children, mark, id);
    end_mark(p, mark, id());
}

/// The look of the sign at the end of a paragraph, new if it has none.
pub(crate) fn sign_props(p: &mut Element) -> &mut Element {
    let props = child_at(p, "w:pPr", |_| 0);
    child_at(props, "w:rPr", |props| {
        props
            .children
            .iter()
            .position(|n| {
                matches!(n, Node::Element(e) if matches!(e.name.as_str(), "w:sectPr" | "w:pPrChange"))
            })
            .unwrap_or(props.children.len())
    })
}

/// Marks the end of a paragraph as added or taken out.
pub(crate) fn end_mark(p: &mut Element, mark: &Mark, id: u32) {
    let look = sign_props(p);
    let new = mark.element(id, Vec::new());
    let has =
        |name: &str| matches!(look.children.first(), Some(Node::Element(e)) if e.name == name);
    if look.child(&new.name).is_some() {
        return;
    }
    // What was added and then taken out is said in this order.
    let at = usize::from(mark.deleted && has("w:ins"));
    look.children.insert(at, Node::Element(new));
}

/// Marks a row of a table and what stands in its cells.
pub fn row(tr: &mut Element, mark: &Mark, id: &mut impl FnMut() -> u32) {
    blocks(&mut tr.children, mark, id);
    let props = child_at(tr, "w:trPr", |tr| {
        usize::from(matches!(tr.children.first(), Some(Node::Element(e)) if e.name == "w:tblPrEx"))
    });
    let name = if mark.deleted { "w:del" } else { "w:ins" };
    // Somebody has marked it so already: a row says it once.
    if props.child(name).is_some() {
        return;
    }
    // That it was added comes before that it was taken out.
    let end = props
        .children
        .iter()
        .position(|n| {
            matches!(n, Node::Element(e) if e.name == "w:trPrChange"
                || !mark.deleted && e.name == "w:del")
        })
        .unwrap_or(props.children.len());
    props
        .children
        .insert(end, Node::Element(mark.element(id(), Vec::new())));
}

/// Makes the text of a run deleted text, also in the reading aids in it.
fn delete_text(run: &mut Element) {
    for n in &mut run.children {
        if let Node::Element(t) = n {
            match t.name.as_str() {
                "w:t" => t.name = "w:delText".into(),
                "w:instrText" => t.name = "w:delInstrText".into(),
                "w:ruby" | "w:rt" | "w:rubyBase" | "w:r" => delete_text(t),
                _ => {}
            }
        }
    }
}

/// A field that is one element, as the runs of a full one: only these can
/// be marked as a whole.
fn full_field(mut field: Element) -> Vec<Node> {
    let run = |children| {
        Node::Element(Element {
            name: "w:r".into(),
            attrs: Vec::new(),
            children,
        })
    };
    let sign = |kind: &str| Element {
        name: "w:fldChar".into(),
        attrs: vec![("w:fldCharType".into(), kind.into())],
        children: Vec::new(),
    };
    let mut begin = sign("begin");
    let mut words = String::new();
    for (key, value) in std::mem::take(&mut field.attrs) {
        match key.as_str() {
            "w:instr" => words = value,
            "w:dirty" | "w:fldLock" => begin.attrs.push((key, value)),
            _ => {}
        }
    }
    let (data, shown): (Vec<Node>, Vec<Node>) = field
        .children
        .into_iter()
        .partition(|n| matches!(n, Node::Element(e) if e.name == "w:fldData"));
    begin.children = data;
    let mut instr = crate::edit::new_text(&words);
    if let Node::Element(e) = &mut instr {
        e.name = "w:instrText".into();
    }
    let mut out = vec![
        run(vec![Node::Element(begin)]),
        run(vec![instr]),
        run(vec![Node::Element(sign("separate"))]),
    ];
    out.extend(shown);
    out.push(run(vec![Node::Element(sign("end"))]));
    out
}

/// The child with this name; a new one at the place `at` gives if there is
/// none.
pub(crate) fn child_at<'e>(
    e: &'e mut Element,
    name: &str,
    at: impl Fn(&Element) -> usize,
) -> &'e mut Element {
    let found = e
        .children
        .iter()
        .position(|n| matches!(n, Node::Element(c) if c.name == name));
    let i = found.unwrap_or_else(|| {
        let i = at(e);
        let new = Element {
            name: name.into(),
            ..Element::default()
        };
        e.children.insert(i, Node::Element(new));
        i
    });
    match &mut e.children[i] {
        Node::Element(c) => c,
        // Not so: an element was found or put there above.
        Node::Text(_) => unreachable!(),
    }
}

/// Puts marks around the runs among the children of a paragraph, a link or
/// a control in a line.
pub(crate) fn runs(children: Vec<Node>, mark: &Mark, id: &mut impl FnMut() -> u32) -> Vec<Node> {
    let mut out = Vec::with_capacity(children.len());
    let mut open: Vec<Node> = Vec::new();
    let full = children.into_iter().flat_map(|node| match node {
        Node::Element(e) if e.name == "w:fldSimple" => full_field(e),
        node => vec![node],
    });
    for node in full {
        let Node::Element(mut e) = node else {
            out.push(node);
            continue;
        };
        // The number in front of a note belongs to the note.
        let number = e.name == "w:r"
            && e.elements().any(|c| {
                matches!(
                    c.name.as_str(),
                    "w:footnoteRef" | "w:endnoteRef" | "w:annotationRef"
                )
            });
        match e.name.as_str() {
            _ if number => {}
            "w:r" | "m:oMath" | "m:oMathPara" => {
                if mark.deleted {
                    delete_text(&mut e);
                }
                open.push(Node::Element(e));
                continue;
            }
            // New content may hold what is taken out of it at once.
            "w:del" | "w:moveFrom" if !mark.deleted => {
                open.push(Node::Element(e));
                continue;
            }
            // Added is added, whoever says so.
            "w:ins" | "w:moveTo" if !mark.deleted => {}
            // What somebody has added can be taken out again.
            // A control is added and taken out by ranges around its
            // beginning and its end; without them only its text is.
            "w:sdt" => {
                if !open.is_empty() {
                    out.push(Node::Element(mark.element(id(), std::mem::take(&mut open))));
                }
                let [first, behind_first] = mark.around_control(id());
                let [last, behind_last] = mark.around_control(id());
                for content in e.children.iter_mut() {
                    if let Node::Element(content) = content
                        && content.name == "w:sdtContent"
                    {
                        let inner = std::mem::take(&mut content.children);
                        content.children.push(behind_first.clone());
                        content.children.extend(runs(inner, mark, id));
                        content.children.push(last.clone());
                    }
                }
                let whole = e.child("w:sdtContent").is_some();
                out.extend(whole.then_some(first));
                out.push(Node::Element(e));
                out.extend(whole.then_some(behind_last));
                continue;
            }
            "w:hyperlink" | "w:sdtContent" | "w:smartTag" | "w:customXml" | "w:ins"
            | "w:moveTo" | "w:dir" | "w:bdo" => {
                let inner = std::mem::take(&mut e.children);
                e.children = runs(inner, mark, id);
            }
            _ => {}
        }
        if !open.is_empty() {
            out.push(Node::Element(mark.element(id(), std::mem::take(&mut open))));
        }
        out.push(Node::Element(e));
    }
    if !open.is_empty() {
        out.push(Node::Element(mark.element(id(), open)));
    }
    out
}

/// Notes in every run the look it had. `old` are the same runs as they were
/// before. Gives false if the two do not match.
pub fn look(
    new: &mut [Node],
    old: &[Node],
    attrs: &mut impl FnMut() -> Vec<(String, String)>,
) -> bool {
    if new.len() != old.len() {
        return false;
    }
    new.iter_mut().zip(old).all(|(new, old)| {
        let (Node::Element(new), Node::Element(old)) = (new, old) else {
            return false;
        };
        if new.name != "w:r" || old.name != "w:r" {
            return false;
        }
        let was = old.child("w:rPr").cloned().unwrap_or_else(|| Element {
            name: "w:rPr".into(),
            ..Element::default()
        });
        let props = child_at(new, "w:rPr", |_| 0);
        props.children.push(Node::Element(Element {
            name: "w:rPrChange".into(),
            attrs: attrs(),
            children: vec![Node::Element(was)],
        }));
        true
    })
}
