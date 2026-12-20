//! Places to fill in that stand around whole blocks, places the reader can
//! repeat, and the data that places to fill in are bound to.
//!
//! A control of one line is in `model`, beside the text it stands in.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use serde_json::{Map, Value, json};

use crate::decode::{Cx, Decode, Defs, decode_map};
use crate::model::{Choice, Content};
use crate::values::Color;
use crate::{keyword, object};

/// The most controls of a document that can be bound to data.
const MAX_BOUND: usize = 10_000;

/// The longest name of one level of the data, and the most levels.
const MAX_NAME: usize = 64;
const MAX_LEVELS: usize = 8;

/// The namespace of the data a document brings for its controls.
pub const DATA: &str = "urn:hieratic:form";

/// The name of the data in the document.
pub const STORE: &str = "{5B0E9C1A-7D42-4F36-A8C1-3E9D6A70B254}";

keyword! {
    /// What is kept from the reader in a control around blocks.
    pub enum BlockLock {
        /// The control cannot be removed.
        Control = "control",
        /// Its content cannot be changed.
        Content = "content",
        /// Neither.
        Both = "both",
        /// The text is fixed, but the controls in it can be filled in.
        Text = "text",
    }
}

keyword! {
    /// How a control shows itself while the document is worked on.
    pub enum ControlFrame {
        /// A frame around it when it is chosen.
        Box = "box",
        /// Marks at its start and its end, all the time.
        Tags = "tags",
        /// Nothing.
        None = "none" | "hidden",
    }
}

object! {
    /// How a control shows itself on the screen. Nothing of it is printed.
    pub struct Looks {
        /// How it shows itself: "box" (a frame while it is chosen, the default), "tags" (marks at both ends) or "none".
        pub frame: ControlFrame,
        /// The colour of the frame or the marks.
        pub frame_color: Option<Color>,
    }
}

object! {
    /// A control around blocks: a part of the document that can be found by
    /// its name, filled in or locked, or that the reader can repeat.
    pub struct BlockControl {
        /// A name shown above the control while it is worked on.
        pub title: Option<String>,
        /// A name for programs that read the document.
        pub tag: Option<String>,
        /// The blocks in it. Empty, it shows `placeholder`.
        pub content: Content,
        /// In place of `content`: parts of the same kind, each a list of blocks. The reader adds and removes such parts with a click.
        pub items: Option<Items>,
        /// With `items`: what one of them is called, for the menu in Word.
        pub item_title: Option<String>,
        /// With `items`: whether the reader may add and remove them.
        pub adding: bool = true,
        /// With `items`: a name in the data of the document. Each item has data of its own, and the controls in it are bound to names in that.
        pub bind: Option<Bind>,
        /// What is shown, in grey, while the content is empty.
        pub placeholder: Option<String>,
        /// What is kept from the reader: "control" (it cannot be removed), "content" (it cannot be changed), "both", or "text" (the text is fixed, but the controls in it can be filled in).
        pub lock: Option<BlockLock>,
    }
    flatten(looks: Looks)
}

impl BlockControl {
    /// Whether a section stands in it.
    pub fn has_sections(&self) -> bool {
        self.items.is_none()
            && self.content.0.iter().any(|b| match b {
                crate::model::Block::Section(_) => true,
                crate::model::Block::Control(c) => c.has_sections(),
                _ => false,
            })
    }

    /// What stands in it: the content, or every item.
    pub fn parts(&self) -> impl Iterator<Item = &Content> {
        let items = self.items.iter().flat_map(|i| &i.0);
        self.items
            .is_none()
            .then_some(&self.content)
            .into_iter()
            .chain(items)
    }
}

object! {
    /// How the rows of a table can be repeated by the reader.
    pub struct RepeatRows {
        /// Whether they can.
        pub on: bool = true,
        /// A name shown above the rows while they are worked on.
        pub title: Option<String>,
        /// A name for programs that read the document.
        pub tag: Option<String>,
        /// What one row is called, for the menu in Word.
        pub item_title: Option<String>,
        /// Whether the reader may add and remove rows. Without it the rows can only be found and filled in as parts.
        pub adding: bool = true,
        /// A name in the data of the document. Each row has data of its own, and the controls in it are bound to names in that.
        pub bind: Option<Bind>,
    }
    flatten(looks: Looks)
}

/// `true`, or an object that says more.
#[derive(Debug, Clone, PartialEq)]
pub struct RowsRepeated(pub RepeatRows);

impl Decode for RowsRepeated {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let spec = match v {
            Value::Bool(on) => RepeatRows {
                on: *on,
                ..RepeatRows::default()
            },
            Value::Object(map) => decode_map(map, cx, &[]),
            _ => {
                cx.expected("true, or an object with \"title\", \"bind\" and so on", v);
                return None;
            }
        };
        check_names(
            &[
                ("title", &spec.title, 255),
                ("tag", &spec.tag, 64),
                ("item_title", &spec.item_title, 255),
            ],
            cx,
        );
        Some(Self(spec))
    }

    fn schema(defs: &mut Defs) -> Value {
        let spec = RepeatRows::schema(defs);
        json!({ "anyOf": [{ "type": "boolean" }, spec] })
    }
}

/// The parts of a control that can be repeated.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Items(pub Vec<Content>);

impl Decode for Items {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Array(items) = v else {
            cx.expected(
                "an array in which every entry is the content of one part",
                v,
            );
            return None;
        };
        if items.is_empty() {
            cx.error_hint(
                "a control that can be repeated needs at least one part",
                "give one part that shows how they look, with empty controls in it",
            );
            return None;
        }
        let mut out = Vec::with_capacity(items.len().min(1024));
        for (i, item) in items.iter().enumerate() {
            if !cx.count_element() {
                return None;
            }
            out.extend(cx.index(i, |cx| Content::decode(item, cx)));
        }
        Some(Self(out))
    }

    fn schema(defs: &mut Defs) -> Value {
        let content = Content::schema(defs);
        json!({ "type": "array", "items": content, "minItems": 1 })
    }
}

/// Checks texts that Word shows on one line or stores as a name.
fn check_names(texts: &[(&str, &Option<String>, usize)], cx: &mut Cx) {
    for (key, text, most) in texts {
        if text
            .as_ref()
            .is_some_and(|t| !crate::model::one_line(t, *most))
        {
            cx.key(key, |cx| {
                cx.error(format!("this has 1 to {most} characters on one line"), None);
            });
        }
    }
}

/// Whether an element "control" stands around blocks.
pub fn is_around_blocks(map: &Map<String, Value>) -> bool {
    map.contains_key("content") || map.contains_key("items")
}

/// Reads a control around blocks.
pub fn decode_block_control(map: &Map<String, Value>, cx: &mut Cx) -> Option<BlockControl> {
    if let Some(kind) = map.get("kind") {
        cx.key("kind", |cx| {
            cx.error_hint(
                format!(
                    "a control with \"content\" or \"items\" holds blocks and has no \"kind\" {}",
                    match kind {
                        Value::String(s) => format!("\"{}\"", crate::decode::shorten(s)),
                        _ => String::new(),
                    }
                )
                .trim_end()
                .to_owned(),
                "remove \"kind\"; a control that is filled in with a text, a date or a choice stands inside the content",
            );
        });
        return None;
    }
    // Sections and the bibliography may stand in a control of the document
    // itself.
    let path = cx.pointer();
    if !map.contains_key("items") && crate::model::holder(&path, cx).is_some_and(|(_, free)| free) {
        cx.holders.insert(path, true);
    }
    let c: BlockControl = decode_map(map, cx, &["type"]);
    check_names(
        &[
            ("title", &c.title, 255),
            ("tag", &c.tag, 64),
            ("item_title", &c.item_title, 255),
            ("placeholder", &c.placeholder, 255),
        ],
        cx,
    );
    let mut wrong = |key: &str, message: &str, hint: &str| {
        if map.contains_key(key) {
            cx.key(key, |cx| cx.error_hint(message, hint));
        }
    };
    if map.contains_key("items") {
        wrong(
            "content",
            "a control has either \"content\" or \"items\"",
            "put what stands around the items in front of the control or behind it",
        );
        wrong(
            "placeholder",
            "a control with \"items\" is never empty",
            "remove \"placeholder\", or give it to the controls in the items",
        );
        if matches!(c.lock, Some(BlockLock::Text)) {
            wrong(
                "lock",
                "\"text\" goes with \"content\"",
                "put the control with \"items\" into one with \"content\" and the lock \"text\"",
            );
        }
    } else {
        let hint = "use \"items\" for parts the reader can repeat";
        wrong(
            "item_title",
            "only a control with \"items\" has these",
            hint,
        );
        wrong("adding", "only a control with \"items\" has these", hint);
        wrong(
            "bind",
            "blocks cannot be bound to data",
            "bind the controls inside, or use \"items\"",
        );
    }
    if c.placeholder.is_some() && !c.content.0.is_empty() {
        wrong(
            "placeholder",
            "the placeholder is shown while there is no content, and there is some",
            "remove \"placeholder\", or leave \"content\" empty",
        );
    }
    if let (Some(b), Some(items)) = (&c.bind, &c.items) {
        let inner = format!("{}/items/", cx.pointer());
        cx.binds.repeat(b, inner, (0..items.0.len()).collect());
    }
    Some(c)
}

// ---------------------------------------------------------------------------
// Data
// ---------------------------------------------------------------------------

/// The name of a value in the data of the document, such as
/// "customer.name". Controls with the same name show the same value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bind {
    /// The name, level by level.
    pub name: Vec<String>,
    /// Which of the bound controls of the document this is.
    pub serial: usize,
    /// The value of the name, once the whole document is read.
    pub value: Arc<OnceLock<String>>,
}

impl Bind {
    /// Whether a word can be a name of one level.
    pub(crate) fn fits(name: &str) -> bool {
        name.len() <= MAX_NAME
            && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            // XML keeps these to itself.
            && !name
                .get(..3)
                .is_some_and(|start| start.eq_ignore_ascii_case("xml"))
    }
}

impl Decode for Bind {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(s) = v else {
            cx.expected("a name such as \"customer.name\"", v);
            return None;
        };
        let name: Vec<String> = s.split('.').map(str::to_owned).collect();
        if name.len() > MAX_LEVELS || !name.iter().all(|n| Self::fits(n)) {
            cx.error_hint(
                format!("\"{}\" cannot name a value", crate::decode::shorten(s)),
                "a name has up to 8 parts with points between them; a part begins with a letter from a to z and goes on with letters, digits, \"_\" and \"-\", and does not begin with \"xml\": \"customer.name\"",
            );
            return None;
        }
        if cx.binds.bound.len() >= MAX_BOUND {
            cx.error(
                format!("a document binds at most {MAX_BOUND} controls"),
                None,
            );
            return None;
        }
        let serial = cx.binds.bound.len();
        let found = Arc::new(OnceLock::new());
        cx.binds.bound.push(Bound {
            path: cx.pointer(),
            name: name.clone(),
            value: None,
            takes: Takes::Any,
            found: Arc::clone(&found),
        });
        Some(Self {
            name,
            serial,
            value: found,
        })
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "string", "pattern": "^[A-Za-z_][A-Za-z0-9_-]*(\\.[A-Za-z_][A-Za-z0-9_-]*)*$" })
    }
}

/// What a bound control can show.
#[derive(Debug, Clone, PartialEq)]
pub enum Takes {
    /// Not known: the control was refused.
    Any,
    /// Texts, of one line or several.
    Text(bool),
    /// The values of its choices.
    Choice(Vec<Choice>),
    /// A date.
    Date,
    /// A tick.
    Tick,
    /// Parts, as many as are given.
    Parts(usize),
}

impl Takes {
    /// Kinds that can show the same value.
    fn family(&self) -> u8 {
        match self {
            Self::Any => 0,
            Self::Text(_) | Self::Choice(_) => 1,
            Self::Date => 2,
            Self::Tick => 3,
            Self::Parts(_) => 4,
        }
    }
}

/// One bound control, as it was read.
#[derive(Debug, Clone, PartialEq)]
struct Bound {
    /// Where its "bind" stands in the JSON.
    path: String,
    name: Vec<String>,
    /// What it holds, if anything was given.
    value: Option<String>,
    takes: Takes,
    /// Where the control learns the value of its name.
    found: Arc<OnceLock<String>>,
}

/// The bound controls that were read so far.
#[derive(Debug, Default)]
pub struct Binds {
    bound: Vec<Bound>,
    /// Parts that repeat, by the start of the paths inside of them: the
    /// control, and the part each entry belongs to.
    repeats: BTreeMap<String, (usize, Vec<usize>)>,
}

impl Binds {
    /// Notes what a control shows and can show.
    pub fn control(&mut self, bind: &Bind, value: Option<String>, takes: Takes) {
        if let Some(b) = self.bound.get_mut(bind.serial) {
            b.value = value;
            b.takes = takes;
        }
    }

    /// Notes parts that repeat. `inner` is how the paths in them begin, up
    /// to the number of the entry; `parts` is the part of each entry.
    pub fn repeat(&mut self, bind: &Bind, inner: String, parts: Vec<usize>) {
        if let Some(b) = self.bound.get_mut(bind.serial) {
            b.takes = Takes::Parts(parts.last().map_or(0, |p| p + 1));
            self.repeats.insert(inner, (bind.serial, parts));
        }
    }

    /// The part around a path: which one repeats, and the number in it.
    fn around(&self, path: &str) -> Option<(usize, usize)> {
        path.rmatch_indices('/').find_map(|(at, _)| {
            let (serial, parts) = self.repeats.get(&path[..=at])?;
            let number: usize = path[at + 1..].split('/').next()?.parse().ok()?;
            Some((*serial, *parts.get(number)?))
        })
    }
}

/// The data of a document, and where each bound control finds its value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Store {
    /// For each bound control: the XPath of its value, and the value.
    pub places: Vec<(String, Option<String>)>,
    /// The data as XML.
    pub xml: String,
}

#[derive(Debug)]
enum Node {
    Value(Option<String>, u8),
    Branch(BTreeMap<String, Node>),
    Parts(Vec<Node>),
}

/// What a value is that stands in a file already: any control can show it.
const ANY: u8 = u8::MAX;

/// The data a file has, as far as it looks like what Hieratic writes.
fn known(e: &crate::xml::Element, depth: usize) -> Node {
    let local = |name: &str| name.rsplit(':').next().unwrap_or(name).to_owned();
    if e.elements().next().is_none() || depth > 50 {
        let text = e.text();
        return Node::Value((!text.is_empty()).then_some(text), ANY);
    }
    if e.elements().all(|c| local(&c.name) == PART) {
        return Node::Parts(e.elements().map(|c| known(c, depth + 1)).collect());
    }
    let mut map = BTreeMap::new();
    for c in e.elements() {
        map.entry(local(&c.name))
            .or_insert_with(|| known(c, depth + 1));
    }
    Node::Branch(map)
}

/// Puts together the data of the document. `file` is what an existing file
/// has, into which the content goes.
pub fn settle(cx: &mut Cx, file: Option<&crate::xml::Element>) -> Option<Store> {
    let binds = std::mem::take(&mut cx.binds);
    if binds.bound.is_empty() || !cx.is_ok() {
        return None;
    }
    // Parts come before what is inside of them.
    let mut order: Vec<usize> = (0..binds.bound.len()).collect();
    let is_parts = |i: &usize| !matches!(binds.bound[*i].takes, Takes::Parts(_));
    order.sort_by_key(|i| (is_parts(i), binds.bound[*i].path.matches('/').count()));
    let mut root = match file.map(|e| known(e, 0)) {
        Some(root @ Node::Branch(_)) => root,
        _ => Node::Branch(BTreeMap::new()),
    };
    // Where each control stands in the data: names and numbers of parts.
    let mut steps: Vec<Vec<Step>> = vec![Vec::new(); binds.bound.len()];
    for &i in &order {
        let bound = &binds.bound[i];
        let mut place = match binds.around(&bound.path) {
            Some((outer, number)) => {
                let mut place = steps[outer].clone();
                place.push(Step::Part(number));
                place
            }
            None => Vec::new(),
        };
        place.extend(bound.name.iter().cloned().map(Step::Name));
        if place.len() > 40 {
            cx.error_at(
                bound.path.clone(),
                "the parts that repeat are nested too deep",
                None,
            );
            return None;
        }
        if let Err((message, hint)) = put(&mut root, &place, bound) {
            cx.error_at(bound.path.clone(), message, Some(hint.to_owned()));
        }
        steps[i] = place;
    }
    if !cx.is_ok() {
        return None;
    }
    // Every control takes the value of its name.
    let mut places = Vec::with_capacity(steps.len());
    for (bound, place) in binds.bound.iter().zip(&steps) {
        let value = value_at(&root, place).cloned();
        if let Some(value) = &value
            && let Some(message) = refused(&bound.takes, value)
        {
            cx.error_at(
                bound.path.clone(),
                format!(
                    "the value of \"{}\" is \"{}\", {message}",
                    bound.name.join("."),
                    crate::decode::shorten(value)
                ),
                Some("give both controls the same value, or bind them to different names".into()),
            );
        }
        if let Some(value) = &value {
            // Set once: every control is settled once.
            let _ = bound.found.set(value.clone());
        }
        places.push((xpath(place), value));
    }
    let mut x = crate::xml::Xml::new();
    x.open("form", &[("xmlns", DATA)]);
    write(&mut x, &root);
    x.close("form");
    Some(Store {
        places,
        xml: x.finish(),
    })
}

#[derive(Debug, Clone, PartialEq)]
enum Step {
    Name(String),
    Part(usize),
}

/// The name of the element around the data of one part.
const PART: &str = "item";

/// Word for Mac writes the paths in parts that repeat anew with the prefix
/// "ns0", but not what the prefix stands for: so it has to be this one.
fn xpath(place: &[Step]) -> String {
    let mut out = String::from("/ns0:form[1]");
    for step in place {
        match step {
            Step::Name(n) => out.push_str(&format!("/ns0:{n}[1]")),
            Step::Part(i) => out.push_str(&format!("/ns0:{PART}[{}]", i + 1)),
        }
    }
    out
}

/// Puts a value at its place, and says what is in its way.
fn put(root: &mut Node, place: &[Step], bound: &Bound) -> Result<(), (String, &'static str)> {
    const OTHER: &str = "a name stands for one thing: use another name for one of the two";
    let name = bound.name.join(".");
    let used = || {
        (
            format!("\"{name}\" is used for something else as well, or a part of it is"),
            OTHER,
        )
    };
    let mut node = root;
    for (i, step) in place.iter().enumerate() {
        let last = i + 1 == place.len();
        node = match (step, node) {
            (Step::Name(n), Node::Branch(map)) => {
                map.entry(n.clone())
                    .or_insert_with(|| match (&bound.takes, last) {
                        (_, false) => Node::Branch(BTreeMap::new()),
                        (Takes::Parts(count), true) => Node::Parts(
                            (0..*count).map(|_| Node::Branch(BTreeMap::new())).collect(),
                        ),
                        (takes, true) => Node::Value(None, takes.family()),
                    })
            }
            (Step::Part(i), Node::Parts(parts)) => parts.get_mut(*i).ok_or_else(used)?,
            _ => return Err(used()),
        };
    }
    match (node, &bound.takes) {
        (Node::Parts(parts), Takes::Parts(count)) if parts.len() == *count => Ok(()),
        (Node::Parts(parts), Takes::Parts(count)) => Err((
            format!(
                "\"{name}\" has {count} parts here and {} at another place",
                parts.len()
            ),
            "show the same parts at both places, or use another name",
        )),
        (Node::Value(value, family), takes) if *family == ANY || *family == takes.family() => {
            match (&value, &bound.value) {
                (Some(a), Some(b)) if a != b => Err((
                    format!(
                        "\"{name}\" is \"{}\" here and \"{}\" at another place or in the file",
                        crate::decode::shorten(b),
                        crate::decode::shorten(a)
                    ),
                    "controls with the same name show the same value; give it once",
                )),
                (None, Some(b)) => {
                    *value = Some(b.clone());
                    Ok(())
                }
                _ => Ok(()),
            }
        }
        _ => Err(used()),
    }
}

fn value_at<'n>(root: &'n Node, place: &[Step]) -> Option<&'n String> {
    let mut node = root;
    for step in place {
        node = match (step, node) {
            (Step::Name(n), Node::Branch(map)) => map.get(n)?,
            (Step::Part(i), Node::Parts(parts)) => parts.get(*i)?,
            _ => return None,
        };
    }
    match node {
        Node::Value(v, _) => v.as_ref(),
        _ => None,
    }
}

/// Why a control cannot show a value given at another one.
fn refused(takes: &Takes, value: &str) -> Option<&'static str> {
    match takes {
        Takes::Text(false) if value.contains(['\n', '\r']) => {
            Some("which has several lines, and this control takes one")
        }
        Takes::Choice(options) if !options.iter().any(|o| o.value == value) => {
            Some("which is none of the choices here")
        }
        _ => None,
    }
}

fn write(x: &mut crate::xml::Xml, node: &Node) {
    match node {
        Node::Value(v, _) => {
            if let Some(v) = v {
                x.text(v);
            }
        }
        Node::Branch(map) => {
            for (name, node) in map {
                x.open(name, &[]);
                write(x, node);
                x.close(name);
            }
        }
        Node::Parts(parts) => {
            for part in parts {
                x.open(PART, &[]);
                write(x, part);
                x.close(PART);
            }
        }
    }
}

/// The part that names the data.
pub fn store_props() -> String {
    let mut x = crate::xml::Xml::new();
    x.open(
        "ds:datastoreItem",
        &[
            ("ds:itemID", STORE),
            (
                "xmlns:ds",
                "http://schemas.openxmlformats.org/officeDocument/2006/customXml",
            ),
        ],
    );
    x.open("ds:schemaRefs", &[])
        .empty("ds:schemaRef", &[("ds:uri", DATA)])
        .close("ds:schemaRefs")
        .close("ds:datastoreItem");
    x.finish()
}

// ---------------------------------------------------------------------------
// What an empty control shows
// ---------------------------------------------------------------------------

/// The words that ask for input, by what is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    /// A text.
    Text,
    /// One of the choices.
    Choice,
    /// A date.
    Date,
}

/// What an empty control says if nothing was given, in the language of the
/// document.
pub fn hint(lang: Option<&str>, kind: Hint) -> &'static str {
    let lang = lang.unwrap_or("en").to_ascii_lowercase();
    let words = match lang.split('-').next().unwrap_or_default() {
        "de" => [
            "Klicken oder tippen Sie hier, um Text einzugeben.",
            "Wählen Sie ein Element aus.",
            "Klicken oder tippen Sie, um ein Datum einzugeben.",
        ],
        "fr" => [
            "Cliquez ou appuyez ici pour entrer du texte.",
            "Choisissez un élément.",
            "Cliquez ou appuyez ici pour entrer une date.",
        ],
        "es" => [
            "Haga clic o pulse aquí para escribir texto.",
            "Elija un elemento.",
            "Haga clic o pulse aquí para escribir una fecha.",
        ],
        "it" => [
            "Fare clic o toccare qui per immettere il testo.",
            "Scegliere un elemento.",
            "Fare clic o toccare qui per immettere una data.",
        ],
        "nl" => [
            "Klik of tik om tekst in te voeren.",
            "Kies een item.",
            "Klik of tik om een datum in te voeren.",
        ],
        "pt" => [
            "Clique ou toque aqui para introduzir texto.",
            "Escolha um item.",
            "Clique ou toque para introduzir uma data.",
        ],
        "pl" => [
            "Kliknij lub naciśnij tutaj, aby wprowadzić tekst.",
            "Wybierz element.",
            "Kliknij lub naciśnij, aby wprowadzić datę.",
        ],
        "sv" => [
            "Klicka eller tryck här för att ange text.",
            "Välj ett objekt.",
            "Klicka eller tryck här för att ange datum.",
        ],
        "da" => [
            "Klik eller tryk her for at skrive tekst.",
            "Vælg et element.",
            "Klik eller tryk for at angive en dato.",
        ],
        _ => [
            "Click or tap here to enter text.",
            "Choose an item.",
            "Click or tap to enter a date.",
        ],
    };
    words[kind as usize]
}

/// The part that holds the words of empty controls, from which Word takes
/// them when a reader empties one.
pub fn glossary(hints: &[String]) -> String {
    let mut x = crate::xml::Xml::new();
    x.open("w:glossaryDocument", crate::docx::NAMESPACES);
    x.open("w:docParts", &[]);
    for (i, text) in hints.iter().enumerate() {
        x.open("w:docPart", &[]).open("w:docPartPr", &[]);
        x.val("w:name", hint_name(i));
        x.open("w:category", &[])
            .val("w:name", "General")
            .val("w:gallery", "placeholder")
            .close("w:category");
        x.open("w:types", &[])
            .val("w:type", "bbPlcHdr")
            .close("w:types");
        x.open("w:behaviors", &[])
            .val("w:behavior", "content")
            .close("w:behaviors");
        x.val("w:guid", hint_guid(i));
        x.close("w:docPartPr").open("w:docPartBody", &[]);
        x.open("w:p", &[]).open("w:r", &[]);
        x.open("w:rPr", &[]).val("w:color", "666666").close("w:rPr");
        x.leaf("w:t", &[("xml:space", "preserve")], text);
        x.close("w:r").close("w:p");
        x.close("w:docPartBody").close("w:docPart");
    }
    x.close("w:docParts").close("w:glossaryDocument");
    x.finish()
}

/// What tells the words with this number from all others.
pub fn hint_guid(index: usize) -> String {
    format!("{{6D1F8B3E-52C7-4A90-B6E4-{index:012X}}}")
}

/// The name of the words with this number.
pub fn hint_name(index: usize) -> String {
    format!("HieraticHint{}", index + 1)
}
