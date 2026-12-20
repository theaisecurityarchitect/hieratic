//! Forms in the words of Medu: a `field` with a name that is filled in. Word
//! has content controls for this; what they lack is said as a warning.

use serde_json::{Map, Value, json};

use crate::control::{Bind, Looks};
use crate::decode::{Cx, Decode, decode_map};
use crate::finer::Underline;
use crate::model::{Choice, Control, ControlKind, ControlLock, Inl, Inline, Span, TextProps};
use crate::values::{Color, Stroke, Width};
use crate::{keyword, object};

keyword! {
    /// What a field of a form takes.
    pub enum FormKind {
        /// Text.
        Text = "text",
        /// A box to tick.
        Checkbox = "checkbox",
        /// One of several buttons of the same name.
        Radio = "radio",
        /// A list that folds out.
        Choice = "choice",
        /// A list. In Word it folds out as well.
        List = "list",
        /// Room for a signature.
        Signature = "signature",
    }
}

object! {
    /// A field of a form that the reader fills in: a `field` with a `kind`,
    /// or with another property that only such a field has.
    pub struct FormField {
        /// What the field is called for programs that read the document. Fields of text and lists of the same name show the same value.
        pub name: String,
        /// "text" (the default), "checkbox", "radio", "choice" (a list that folds out), "list" or "signature".
        pub kind: FormKind,
        /// What to fill in, in words: shown above the field while it is filled in, and in it while it is empty.
        pub description: Option<String>,
        /// What the field holds at first. For a radio button, what it stands for.
        pub value: Option<String>,
        /// Whether a checkbox or radio button is chosen at first.
        pub checked: bool,
        /// What there is to choose from: texts, or objects with a value and a text to be shown.
        pub options: Vec<Choice>,
        /// Whether a choice can also be answered with words of one's own.
        pub editable: bool,
        /// The lines of text there is room for. More than one lets the text go on in new lines.
        pub lines: u32 = 1,
        /// The most characters that can be written. Word does not watch over it.
        pub max_length: Option<u32>,
        /// Whether each character has a place of its own. Not in Word.
        pub comb: bool,
        /// Whether what is written is shown as dots. Not in Word.
        pub password: bool,
        /// Whether the field has to be filled in. Word does not watch over it.
        pub required: bool,
        /// Whether the field can only be read.
        pub read_only: bool,
        /// The width of an empty field of text or a signature; "1fr" takes the rest of the line.
        pub width: Width,
        /// The height of a signature.
        pub height: Width,
        /// The colour behind the field.
        pub fill: Option<Color>,
        /// The line around it.
        pub stroke: Option<Stroke>,
    }
    flatten(props: TextProps)
    required(name)
}

/// What says that a field belongs to a form.
const OWN: &[&str] = &[
    "kind",
    "description",
    "value",
    "checked",
    "options",
    "editable",
    "lines",
    "max_length",
    "comb",
    "password",
    "required",
    "read_only",
    "width",
    "height",
    "fill",
    "stroke",
];

/// Whether a `field` is filled in by the reader rather than by Word.
pub(crate) fn is_form(map: &Map<String, Value>) -> bool {
    map.keys()
        .any(|k| OWN.contains(&k.replace('-', "_").as_str()))
}

/// Reads such a field.
pub(crate) fn decode(map: &Map<String, Value>, cx: &mut Cx) -> Option<Inl> {
    use FormKind as K;
    let before = cx.problem_count();
    let f: FormField = decode_map(map, cx, &["type"]);
    f.check(cx);
    if cx.problem_count() > before {
        return None;
    }
    f.say_what_lacks(cx);
    if f.kind == K::Signature {
        return f.signature(map, cx);
    }
    let mut props = f.props.clone();
    if f.fill.is_some() || f.stroke.is_some() {
        let mut look = Map::new();
        for key in ["fill", "stroke"] {
            if let Some(v) = map.get(key)
                && v.as_str() != Some("none")
            {
                look.insert(key.into(), v.clone());
            }
        }
        if !look.is_empty() {
            props.highlight = crate::finer::Highlight::decode(&Value::Object(look), cx);
        }
    }
    let name = f.name.trim();
    let ticked = matches!(f.kind, K::Checkbox | K::Radio);
    // A button says which of its group it is.
    let tag = match &f.value {
        Some(v) if f.kind == K::Radio => format!("{name}={}", v.trim()),
        _ => name.to_owned(),
    };
    let tag: String = tag.chars().take(64).collect();
    let rest = matches!(f.width, Width::Fraction(_)) && f.kind == K::Text;
    let wide = match f.width {
        Width::Fixed(l) if f.kind == K::Text => Some(l.0),
        _ => None,
    };
    // Room to write in: as many spaces as fit, on a line.
    let blank = wide.map(|w| {
        let size = props.size.map_or(11.0, |s| s.0.0);
        let count = (w / (size * 0.5)).round().clamp(1.0, 120.0);
        // The last one is hard, or Word would draw no line below them.
        "\u{2002}".repeat(count as usize) + "\u{A0}"
    });
    if blank.is_some() && f.stroke.is_none() {
        props.underline.get_or_insert(Underline {
            kind: Some("single"),
            color: None,
        });
    }
    // LibreOffice shows the value of a bound choice, not its text.
    let alike = f.options.iter().all(|o| o.text == o.value);
    let bind = (!ticked && alike && Bind::fits(name) && !crate::model::in_margin(cx))
        .then(|| Bind::decode(&json!(name), cx))
        .flatten();
    let control = Control {
        kind: match f.kind {
            K::Checkbox => ControlKind::Checkbox,
            K::Radio => ControlKind::Radio,
            K::Choice | K::List if f.editable => ControlKind::Combo,
            K::Choice | K::List => ControlKind::Choice,
            _ => ControlKind::Text,
        },
        title: f.description.clone(),
        tag: Some(tag),
        value: f.value.clone().filter(|_| !ticked),
        placeholder: blank.or_else(|| f.description.clone()).filter(|_| !ticked),
        options: f.options.clone(),
        checked: f.checked,
        multiline: f.lines > 1,
        lock: f.read_only.then_some(ControlLock::Content),
        bind,
        props: props.clone(),
        looks: Looks::default(),
        ..Control::default()
    };
    let control = control.finish(map, cx)?;
    if !rest {
        return Some(control);
    }
    // The line goes on to the margin behind what is written.
    Some(Inl::Span(Span {
        text: Inline(vec![
            control,
            Inl::Repeat(crate::model::Leader::Line, Box::new(props)),
        ]),
        kind: "span".into(),
        ..Span::default()
    }))
}

impl FormField {
    fn check(&self, cx: &mut Cx) {
        use FormKind as K;
        let name = self.name.trim();
        let sound = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-');
        let mut wrong = |key: &str, on: bool, message: &str| {
            if on {
                cx.key(key, |cx| cx.error(message, None));
            }
        };
        wrong(
            "name",
            name.is_empty() || name.chars().count() > 64 || !name.chars().all(sound),
            "the name of a field has 1 to 64 letters, digits, spaces, \"-\" or \"_\"",
        );
        let open = matches!(self.kind, K::Choice | K::List);
        let text = self.kind == K::Text;
        let button = matches!(self.kind, K::Checkbox | K::Radio);
        wrong(
            "options",
            !self.options.is_empty() && !open,
            "\"options\" is for a \"choice\" or a \"list\"",
        );
        wrong(
            "editable",
            self.editable && !open,
            "\"editable\" is for a \"choice\"",
        );
        wrong(
            "checked",
            self.checked && !button,
            "\"checked\" is for a \"checkbox\" or a \"radio\" button",
        );
        for (key, on) in [
            ("comb", self.comb),
            ("password", self.password),
            ("max_length", self.max_length.is_some()),
        ] {
            wrong(key, on && !text, "this is for a field of text");
        }
        wrong(
            "value",
            self.value.is_some() && self.kind == K::Signature,
            "\"value\" is for fields that hold text or a choice",
        );
        wrong(
            "lines",
            !(1..=200).contains(&self.lines),
            "a field has 1 to 200 lines",
        );
        wrong(
            "width",
            matches!(self.width, Width::Ratio(_)),
            "the width of a field is a length or \"1fr\"",
        );
        wrong(
            "height",
            !matches!(self.height, Width::Auto | Width::Fixed(_)),
            "the height of a field is a length",
        );
        if self.kind == K::Radio && self.value.as_deref().is_none_or(|v| v.trim().is_empty()) {
            cx.error_hint(
                "a radio button needs a \"value\" that says what it stands for",
                "write for example \"value\": \"card\"",
            );
        }
        if self.password && self.value.is_some() {
            cx.key("value", |cx| {
                cx.error(
                    "the value of a password could be read by everybody in the file",
                    None,
                );
            });
        }
    }

    /// Names what Word has nothing for.
    fn say_what_lacks(&self, cx: &mut Cx) {
        for (key, on, why) in [
            (
                "required",
                self.required,
                "Word does not watch over whether a field is filled in",
            ),
            (
                "max_length",
                self.max_length.is_some(),
                "Word does not count what is written into a field",
            ),
            (
                "comb",
                self.comb,
                "Word has no place of its own for each character",
            ),
            (
                "password",
                self.password,
                "Word shows what is written into a field, also a password",
            ),
            (
                "height",
                self.height != Width::Auto && self.kind != FormKind::Signature,
                "in Word a field is as high as what is written into it",
            ),
        ] {
            if on {
                cx.key(key, |cx| cx.warn(why, None));
            }
        }
        if self.kind == FormKind::List {
            cx.key("kind", |cx| cx.warn("in Word a list folds out", None));
        }
        if self.kind == FormKind::Radio {
            cx.key("kind", |cx| {
                cx.warn(
                    "Word has no buttons of which one lets go of the others; the reader takes out the old mark",
                    Some("a \"choice\" lets only one be chosen".into()),
                );
            });
        }
    }

    /// Room to sign in, above a line.
    fn signature(&self, map: &Map<String, Value>, cx: &mut Cx) -> Option<Inl> {
        let length = |w: Width, usual: &str| match w {
            Width::Fixed(l) => json!(format!("{}pt", l.0)),
            Width::Fraction(f) => json!(format!("{f}fr")),
            _ => json!(usual),
        };
        let mut room = Map::new();
        room.insert("type".into(), json!("box"));
        room.insert("width".into(), length(self.width, "6cm"));
        if !matches!(self.width, Width::Fraction(_)) {
            room.insert("height".into(), length(self.height, "1.2cm"));
        }
        let line = match map.get("stroke") {
            Some(v) if v.as_str() != Some("none") => v.clone(),
            _ => json!("0.5pt"),
        };
        room.insert("stroke".into(), json!({ "bottom": line }));
        if let Some(fill) = map.get("fill") {
            room.insert("fill".into(), fill.clone());
        }
        crate::inline_box::decode(&room, cx)
    }
}
