//! Writes formulas as formulas of Word, which can be changed there.
//!
//! Word keeps a formula as a tree of its own: fractions, roots, sums with
//! what they run over, and so on. Two things differ from the notation a
//! formula is read from. A sum and a function such as "sin" hold what they
//! apply to, so it is worked out here where that ends; and nothing may be
//! empty, or Word shows a dotted box for the reader to fill in.

use crate::math::{
    Alphabet, Class, ColumnAlign, Edge, Limits, Math, Size, Table, TextStyle, Variant, class_of,
    is_variable,
};
use crate::model::{FontName, TextProps, Theme};
use crate::values::Color;
use crate::xml::Xml;

use super::props::{RunExtra, rpr};

/// The address of the language of formulas.
pub const NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
/// The font of formulas, which every Word brings.
const FONT: &str = "Cambria Math";
/// The font of text in a formula that is meant to look typed.
const TYPED: &str = "Courier New";
/// Takes no room, and keeps a place from being empty.
const NOTHING: &str = "\u{200b}";
/// How deep sums and functions may hold one another. Beyond this they stand
/// side by side, which looks the same.
const MAX_HELD: usize = 24;
/// How deep brackets that grow may be nested. They are as high above the
/// middle of the line as below it, so with a fraction in each the height
/// doubles from one to the next, and Word gives up where it overflows.
/// From here on they are plain signs.
const MAX_FENCES: usize = 6;
/// The most columns a matrix of Word has.
pub const MAX_COLUMNS: usize = 64;
/// The most cells of one matrix, with those that fill up its rows.
const MAX_CELLS: usize = 10_000;

/// What a formula holds that Word has no formula for.
pub fn unsupported(m: &Math) -> Option<(&'static str, &'static str)> {
    let all = |parts: &[&Math]| parts.iter().find_map(|m| unsupported(m));
    let either = |a: &Option<Box<Math>>, b: &Option<Box<Math>>| {
        a.iter().chain(b).find_map(|m| unsupported(m))
    };
    match m {
        Math::Row(parts) => parts.iter().find_map(unsupported),
        Math::Group(b)
        | Math::Line(b, _)
        | Math::Class(b, ..)
        | Math::Size(b, _)
        | Math::Color(b, _)
        | Math::Cancel(b, ..)
        | Math::Boxed(b)
        | Math::Phantom(b, ..)
        | Math::Smash(b, ..)
        | Math::Accent { base: b, .. } => unsupported(b),
        Math::Symbol(..) | Math::Text(..) | Math::Operator(..) | Math::Space(..) => None,
        Math::Sized(..) => None,
        Math::Fraction { above, below, .. } => all(&[above, below]),
        Math::Root { body, index } => unsupported(body).or_else(|| either(index, &None)),
        Math::Scripts { base, below, above } => unsupported(base).or_else(|| either(below, above)),
        Math::Fenced { parts, .. } => parts.iter().find_map(unsupported),
        Math::Arrow { above, below, .. } => unsupported(above).or_else(|| either(below, &None)),
        Math::Stack {
            base, above, below, ..
        } => unsupported(base).or_else(|| either(above, below)),
        Math::Table(t) => {
            let width = t.rows.iter().map(Vec::len).max().unwrap_or(0).max(
                // Lines between columns reach over all that are named.
                if t.vertical.is_empty() {
                    0
                } else {
                    t.align.len()
                },
            );
            if !t.lines && width > MAX_COLUMNS {
                return Some((
                    "a matrix in Word has at most 64 columns",
                    "divide it, or write a \"table\"",
                ));
            }
            // Each is a box of its own, and Word takes long over many.
            if t.horizontal.len() > 200 {
                return Some((
                    "a formula has at most 200 lines between rows",
                    "divide it, or write a \"table\" with formulas in its cells",
                ));
            }
            // Rows that are shorter are filled up.
            if t.rows.len().saturating_mul(width) > MAX_CELLS {
                return Some((
                    "a matrix has at most 10000 cells",
                    "divide it, or write a \"table\"",
                ));
            }
            t.rows.iter().flatten().find_map(unsupported)
        }
    }
}

/// How the letters of a run look. Runs that look alike are written as one.
#[derive(Debug, Clone, PartialEq, Default)]
struct Look {
    /// The alphabet, if it is not the usual one.
    scr: Option<&'static str>,
    /// Upright or bold, if it is not what Word does by itself.
    sty: Option<&'static str>,
    /// Ordinary text.
    text: Option<TextStyle>,
    /// Signs that mean something to Word are meant as they are.
    literal: bool,
    color: Option<Color>,
}

/// Writes one formula.
pub struct Formulas<'a> {
    x: &'a mut Xml,
    theme: &'a Theme,
    /// The look of the text around, as far as it holds for formulas.
    props: TextProps,
    /// The font of the text around, for words in the formula.
    words: Option<FontName>,
    bold: bool,
    /// Whether this stands on a line of its own, where limits go above and
    /// below.
    display: bool,
    color: Option<Color>,
    look: Look,
    pending: String,
    held: usize,
    fences: usize,
    /// How many parts may still be written twice.
    struts: usize,
}

impl<'a> Formulas<'a> {
    /// A writer into `x` for a formula in text that looks like `props`.
    pub fn new(
        x: &'a mut Xml,
        props: &TextProps,
        font: Option<&FontName>,
        display: bool,
        theme: &'a Theme,
    ) -> Self {
        let math = font.cloned().or_else(|| Some(FontName(FONT.into())));
        Self {
            x,
            theme,
            words: props.font.clone(),
            bold: props.is_bold() == Some(true),
            props: TextProps {
                font: math,
                // These say how letters look, which a formula says itself.
                bold: None,
                weight: None,
                italic: None,
                case: None,
                smallcaps: None,
                script: None,
                tracking: None,
                baseline_shift: None,
                ..props.clone()
            },
            display,
            color: None,
            look: Look::default(),
            pending: String::new(),
            held: 0,
            fences: 0,
            struts: 20_000,
        }
    }

    /// Writes the formula.
    pub fn write(mut self, body: &Math) {
        self.x.open("m:oMath", &[]);
        self.filled(body);
        self.x.close("m:oMath");
    }

    // -- Runs ----------------------------------------------------------------

    fn run_props(&self) -> TextProps {
        let mut p = self.props.clone();
        if let Some(color) = self.color {
            p.color = Some(color.into());
        }
        p
    }

    /// Writes the letters that were gathered.
    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.pending);
        let look = std::mem::take(&mut self.look);
        let mut p = self.run_props();
        p.color = look.color.map(Into::into).or(self.props.color);
        self.x.open("m:r", &[]);
        if look
            != (Look {
                color: look.color,
                ..Look::default()
            })
        {
            self.x.open("m:rPr", &[]);
            if look.literal {
                self.x.empty("m:lit", &[]);
            }
            if look.text.is_some() {
                self.x.empty("m:nor", &[]);
            }
            if let Some(scr) = look.scr {
                self.x.empty("m:scr", &[("m:val", scr)]);
            }
            if let Some(sty) = look.sty {
                self.x.empty("m:sty", &[("m:val", sty)]);
            }
            self.x.close("m:rPr");
        }
        if let Some(style) = look.text {
            p.font = if style.mono {
                Some(FontName(TYPED.into()))
            } else {
                self.words.clone()
            };
            p.bold = (style.bold || self.bold).then_some(true);
            p.italic = style.italic.then_some(true);
        }
        rpr(self.x, &p, RunExtra::default(), self.theme);
        self.x
            .leaf("m:t", &[("xml:space", "preserve")], &text)
            .close("m:r");
    }

    fn push(&mut self, text: &str, mut look: Look) {
        look.color = self.color;
        if look != self.look {
            self.flush();
            self.look = look;
        }
        self.pending.push_str(text);
    }

    /// A sign that looks the same in every look, such as a plus.
    fn neutral(&mut self, c: char) {
        let fits = self.look.text.is_none()
            && !self.look.literal
            && self.look.scr.is_none()
            && self.look.color == self.color
            && matches!(self.look.sty, None | Some("p"));
        if fits {
            self.pending.push(c);
        } else {
            self.push(c.encode_utf8(&mut [0; 4]), Look::default());
        }
    }

    fn symbol(&mut self, c: char, v: Variant) {
        if c == '&' {
            // In lines that are aligned it would be the sign for that, also
            // where it is marked as meant literally; only text is safe.
            return self.push(
                "&",
                Look {
                    text: Some(TextStyle::default()),
                    literal: true,
                    ..Look::default()
                },
            );
        }
        let bold = v.bold || self.bold;
        let plain = v.alphabet == Alphabet::Plain;
        if !c.is_alphabetic() && !bold && (plain || !c.is_ascii_digit()) {
            return self.neutral(c);
        }
        let italic = v.italic.unwrap_or_else(|| plain && is_variable(c));
        let scr = match v.alphabet {
            Alphabet::Plain => None,
            Alphabet::Double => Some("double-struck"),
            Alphabet::Calligraphic | Alphabet::Script => Some("script"),
            Alphabet::Fraktur => Some("fraktur"),
            Alphabet::Sans => Some("sans-serif"),
            Alphabet::Mono => Some("monospace"),
        };
        let sty = match (bold, italic) {
            (true, true) => Some("bi"),
            (true, false) => Some("b"),
            (false, false) => Some("p"),
            // Word slants letters by itself.
            (false, true) if plain => None,
            (false, true) => Some("i"),
        };
        self.push(
            c.encode_utf8(&mut [0; 4]),
            Look {
                scr,
                sty,
                ..Look::default()
            },
        );
    }

    /// Space, made of the spaces letters have.
    fn space(&mut self, width: f64, points: bool) {
        const WIDTHS: [(f64, char); 7] = [
            (1.0, '\u{2003}'),
            (0.5, '\u{2002}'),
            (1.0 / 3.0, '\u{2004}'),
            (0.25, '\u{2005}'),
            (2.0 / 9.0, '\u{205f}'),
            (1.0 / 6.0, '\u{2009}'),
            (1.0 / 12.0, '\u{200a}'),
        ];
        let size = self.props.size.map_or(11.0, |s| s.0.0.max(1.0));
        let mut left = if points { width / size } else { width }.min(100.0);
        for (w, c) in WIDTHS {
            while left >= w - 0.02 {
                self.neutral(c);
                left -= w;
            }
        }
    }

    // -- Structures ----------------------------------------------------------

    /// Opens a structure and writes its properties.
    fn open(&mut self, name: &str, props: &[(&str, &str)]) {
        self.flush();
        let pr = format!("{name}Pr");
        self.x.open(name, &[]).open(&pr, &[]);
        for (key, value) in props {
            self.x.empty(key, &[("m:val", value)]);
        }
        self.control();
        self.x.close(&pr);
    }

    /// The look of the signs a structure draws itself, such as the line of a
    /// fraction.
    fn control(&mut self) {
        let p = self.run_props();
        self.x.open("m:ctrlPr", &[]);
        rpr(self.x, &p, RunExtra::default(), self.theme);
        self.x.close("m:ctrlPr");
    }

    fn close(&mut self, name: &str) {
        self.flush();
        self.x.close(name);
    }

    /// A part of a structure. What is small has its limits beside it.
    fn part(&mut self, name: &str, m: &Math, small: bool) {
        self.part_of(name, &[m], small);
    }

    fn part_of(&mut self, name: &str, parts: &[&Math], small: bool) {
        let outer = self.display;
        self.display &= !small;
        self.x.open(name, &[]);
        self.all_filled(parts);
        self.close(name);
        self.display = outer;
    }

    /// Writes something, or a sign without room where there is nothing.
    fn filled(&mut self, m: &Math) {
        self.all_filled(&[m]);
    }

    fn all_filled(&mut self, parts: &[&Math]) {
        self.flush();
        let before = self.x.len();
        self.row(parts);
        self.flush();
        if self.x.len() == before {
            self.push(NOTHING, Look::default());
            self.flush();
        }
    }

    /// Writes parts one after the other.
    fn row(&mut self, parts: &[&Math]) {
        let mut items = Vec::new();
        for m in parts {
            flatten(m, &mut items);
        }
        self.items(&items);
    }

    fn items(&mut self, items: &[&Math]) {
        let mut i = 0;
        while let Some(m) = items.get(i) {
            i += 1;
            let Some(head) = Head::of(m) else {
                if self.fences < MAX_FENCES
                    && let Math::Sized(open, _, Class::Opening) = m
                    && let Some(end) = matching(items, i)
                    && let Some(Math::Sized(close, ..)) = items.get(end)
                {
                    let inner = items.get(i..end).unwrap_or_default();
                    self.open(
                        "m:d",
                        &[
                            ("m:begChr", open.encode_utf8(&mut [0; 4])),
                            ("m:endChr", close.encode_utf8(&mut [0; 4])),
                        ],
                    );
                    self.x.open("m:e", &[]);
                    self.fences += 1;
                    self.all_filled(inner);
                    self.fences -= 1;
                    self.x.close("m:e");
                    self.close("m:d");
                    i = end + 1;
                    continue;
                }
                self.one(m);
                continue;
            };
            let end = if self.held < MAX_HELD {
                held_by(items, i, head.large)
            } else {
                i
            };
            let held = items.get(i..end).unwrap_or_default();
            self.held += 1;
            self.head(&head, held);
            self.held -= 1;
            i = end;
        }
    }

    /// Writes a sum or a function, and what it applies to.
    fn head(&mut self, head: &Head, held: &[&Math]) {
        let aside = match head.limits {
            Limits::Never => true,
            Limits::Display => !self.display,
            Limits::Always => false,
        };
        if let Some(c) = head.sign {
            let on = |there: bool| if there { "0" } else { "1" };
            self.open(
                "m:nary",
                &[
                    ("m:chr", c.encode_utf8(&mut [0; 4])),
                    ("m:limLoc", if aside { "subSup" } else { "undOvr" }),
                    ("m:subHide", on(head.below.is_some())),
                    ("m:supHide", on(head.above.is_some())),
                ],
            );
            for (name, part) in [("m:sub", head.below), ("m:sup", head.above)] {
                match part {
                    Some(m) => self.part(name, m, true),
                    None => {
                        self.x.empty(name, &[]);
                    }
                }
            }
            self.part_of("m:e", held, false);
            return self.close("m:nary");
        }
        let spaces = held
            .iter()
            .take_while(|m| matches!(m, Math::Space(..)))
            .count();
        let held = held.get(spaces..).unwrap_or_default();
        if held.is_empty() {
            return self.scripts(head.base, head.below, head.above, aside);
        }
        self.open("m:func", &[]);
        self.x.open("m:fName", &[]);
        self.scripts(head.base, head.below, head.above, aside);
        self.close("m:fName");
        self.part_of("m:e", held, false);
        self.close("m:func");
    }

    fn scripts(&mut self, base: &Math, below: Option<&Math>, above: Option<&Math>, aside: bool) {
        if aside {
            let (name, parts): (&str, &[(&str, Option<&Math>)]) = match (below, above) {
                (Some(_), Some(_)) => ("m:sSubSup", &[("m:sub", below), ("m:sup", above)]),
                (Some(_), None) => ("m:sSub", &[("m:sub", below)]),
                (None, Some(_)) => ("m:sSup", &[("m:sup", above)]),
                (None, None) => return self.one(base),
            };
            self.open(name, &[]);
            self.base(base);
            for (part, m) in parts {
                if let Some(m) = m {
                    self.part(part, m, true);
                }
            }
            return self.close(name);
        }
        match (below, above) {
            (None, None) => self.one(base),
            (Some(lim), above) => {
                self.open("m:limLow", &[]);
                if above.is_none() {
                    self.base(base);
                } else {
                    self.x.open("m:e", &[]);
                    self.scripts(base, None, above, false);
                    self.close("m:e");
                }
                self.part("m:lim", lim, true);
                self.close("m:limLow");
            }
            (None, Some(lim)) => {
                self.open("m:limUpp", &[]);
                self.base(base);
                self.part("m:lim", lim, true);
                self.close("m:limUpp");
            }
        }
    }

    /// What scripts belong to. Sums and functions stand here alone.
    fn base(&mut self, m: &Math) {
        self.x.open("m:e", &[]);
        let before = self.x.len();
        match m {
            Math::Row(_) | Math::Group(_) | Math::Size(..) => self.filled(m),
            _ => self.one(m),
        }
        self.flush();
        if self.x.len() == before {
            self.push(NOTHING, Look::default());
        }
        self.close("m:e");
    }

    /// Something that acts as a sign between two things.
    fn acting(&mut self, class: Class, f: impl FnOnce(&mut Self)) {
        if !matches!(class, Class::Binary | Class::Relation) {
            return f(self);
        }
        self.open("m:box", &[("m:opEmu", "1")]);
        self.x.open("m:e", &[]);
        f(self);
        self.close("m:e");
        self.close("m:box");
    }

    fn one(&mut self, m: &Math) {
        match m {
            Math::Row(_) | Math::Group(_) | Math::Size(..) => self.row(&[m]),
            Math::Symbol(c, _, v, _) => self.symbol(*c, *v),
            Math::Text(text, style) => self.push(
                text,
                Look {
                    text: Some(*style),
                    literal: text.contains('&'),
                    ..Look::default()
                },
            ),
            Math::Operator(name, _, v) => {
                for c in name.chars() {
                    let v = Variant {
                        italic: v.italic.or(Some(false)),
                        ..*v
                    };
                    self.symbol(c, v);
                }
            }
            Math::Space(w, points) => self.space(*w, *points),
            Math::Fraction {
                above,
                below,
                line,
                size,
                brackets,
            } => {
                if *brackets {
                    self.open("m:d", &[("m:begChr", "("), ("m:endChr", ")")]);
                    self.x.open("m:e", &[]);
                }
                let kind = if *line { "bar" } else { "noBar" };
                self.open("m:f", &[("m:type", kind)]);
                let small = *size != Some(Size::Display);
                self.part("m:num", above, small);
                self.part("m:den", below, small);
                self.close("m:f");
                if *brackets {
                    self.close("m:e");
                    self.close("m:d");
                }
            }
            Math::Root { body, index } => {
                let hide = if index.is_some() { "0" } else { "1" };
                self.open("m:rad", &[("m:degHide", hide)]);
                match index {
                    Some(index) => self.part("m:deg", index, true),
                    None => {
                        self.x.empty("m:deg", &[]);
                    }
                }
                self.part("m:e", body, false);
                self.close("m:rad");
            }
            Math::Scripts { base, below, above } => {
                let (below, above) = (below.as_deref(), above.as_deref());
                // The label of a brace stands at its tip.
                let (below, above, aside) = match base.as_ref() {
                    Math::Accent {
                        brace: true,
                        below: under,
                        ..
                    } => {
                        let label = if *under { below } else { above };
                        (below, above, label.is_none())
                    }
                    Math::Class(_, Class::Large, Limits::Always) | Math::Stack { .. } => {
                        (below, above, false)
                    }
                    Math::Class(_, Class::Large, Limits::Display) => (below, above, !self.display),
                    _ => (below, above, true),
                };
                self.scripts(base, below, above, aside);
            }
            Math::Accent {
                base,
                mark,
                below,
                brace,
                ..
            } => {
                let mut buf = [0; 4];
                if !*below && !*brace {
                    self.open("m:acc", &[("m:chr", mark.encode_utf8(&mut buf))]);
                    self.part("m:e", base, false);
                    return self.close("m:acc");
                }
                // Marks that are set on letters have a sign of their own
                // that grows.
                let sign = match mark {
                    '\u{20ef}' => '→',
                    '\u{20ee}' => '←',
                    c => *c,
                };
                let (pos, other) = if *below {
                    ("bot", "top")
                } else {
                    ("top", "bot")
                };
                self.open(
                    "m:groupChr",
                    &[
                        ("m:chr", sign.encode_utf8(&mut buf)),
                        ("m:pos", pos),
                        ("m:vertJc", other),
                    ],
                );
                self.part("m:e", base, false);
                self.close("m:groupChr");
            }
            Math::Line(base, over) => {
                self.open("m:bar", &[("m:pos", if *over { "top" } else { "bot" })]);
                self.part("m:e", base, false);
                self.close("m:bar");
            }
            Math::Fenced {
                open,
                parts,
                bars,
                close,
            } => self.fenced(*open, parts, bars, *close),
            Math::Sized(c, ..) => self.symbol(*c, Variant::default()),
            Math::Arrow { mark, above, below } => self.acting(Class::Relation, |w| {
                if below.is_some() {
                    w.open("m:limLow", &[]);
                    w.x.open("m:e", &[]);
                }
                // What stands above is the content, and the arrow the sign
                // that grows with it.
                w.open(
                    "m:groupChr",
                    &[
                        ("m:chr", mark.encode_utf8(&mut [0; 4])),
                        ("m:pos", "bot"),
                        ("m:vertJc", "bot"),
                    ],
                );
                w.part("m:e", above, true);
                w.close("m:groupChr");
                if let Some(below) = below {
                    w.close("m:e");
                    w.part("m:lim", below, true);
                    w.close("m:limLow");
                }
            }),
            Math::Stack {
                base,
                above,
                below,
                class,
            } => self.acting(*class, |w| {
                w.scripts(base, below.as_deref(), above.as_deref(), false);
            }),
            Math::Table(t) => self.table(t),
            Math::Class(b, class, _) => match b.as_ref() {
                // A sign struck out by \not.
                Math::Cancel(inner, ..) if matches!(inner.as_ref(), Math::Symbol(..)) => {
                    self.one(inner);
                    self.pending.push('\u{338}');
                }
                Math::Symbol(c, own, v, _) if own == class || class_of(*c) == *class => {
                    self.symbol(*c, *v);
                }
                Math::Operator(..) if *class == Class::Binary => {
                    self.neutral('\u{2005}');
                    self.one(b);
                    self.neutral('\u{2005}');
                }
                b => self.acting(*class, |w| w.filled(b)),
            },
            Math::Color(b, color) => {
                self.flush();
                let outer = self.color.replace(*color);
                self.row(&[b]);
                self.flush();
                self.color = outer;
            }
            Math::Cancel(b, up, down) => {
                let mut props = HIDDEN.to_vec();
                if *up {
                    props.push(("m:strikeBLTR", "1"));
                }
                if *down {
                    props.push(("m:strikeTLBR", "1"));
                }
                self.open("m:borderBox", &props);
                self.part("m:e", b, false);
                self.close("m:borderBox");
            }
            Math::Boxed(b) => {
                self.open("m:borderBox", &[]);
                self.part("m:e", b, false);
                self.close("m:borderBox");
            }
            Math::Phantom(b, width, height) => {
                let mut props = vec![("m:show", "0")];
                if !*width {
                    props.push(("m:zeroWid", "1"));
                }
                if !*height {
                    props.extend([("m:zeroAsc", "1"), ("m:zeroDesc", "1")]);
                }
                self.open("m:phant", &props);
                self.part("m:e", b, false);
                self.close("m:phant");
            }
            Math::Smash(b, height, depth) => {
                let mut props = vec![("m:show", "1")];
                if *height {
                    props.push(("m:zeroAsc", "1"));
                }
                if *depth {
                    props.push(("m:zeroDesc", "1"));
                }
                self.open("m:phant", &props);
                self.part("m:e", b, false);
                self.close("m:phant");
            }
        }
    }

    fn fenced(
        &mut self,
        open: Option<char>,
        parts: &[Math],
        bars: &[Option<char>],
        close: Option<char>,
    ) {
        if self.fences >= MAX_FENCES {
            let plain = |w: &mut Self, c: Option<char>| {
                if let Some(c) = c {
                    w.symbol(c, Variant::default());
                }
            };
            plain(self, open);
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    plain(self, bars.get(i - 1).copied().flatten());
                }
                self.row(&[part]);
            }
            return plain(self, close);
        }
        self.fences += 1;
        self.growing(open, parts, bars, close);
        self.fences -= 1;
    }

    fn growing(
        &mut self,
        open: Option<char>,
        parts: &[Math],
        bars: &[Option<char>],
        close: Option<char>,
    ) {
        let sign = |c: Option<char>| c.map_or(String::new(), String::from);
        let bar = bars.first().copied().flatten();
        // Word has one kind of bar for all places. Where they differ, what
        // follows the first one is set between brackets of its own.
        let alike = bars.iter().all(|b| *b == bar);
        let shown = if alike { parts.len() } else { 1 };
        let (beg, sep) = (sign(open), sign(bar));
        let end = if alike { sign(close) } else { String::new() };
        let mut props = vec![("m:begChr", beg.as_str())];
        if alike && bar.is_some() {
            props.push(("m:sepChr", &sep));
        }
        props.push(("m:endChr", &end));
        self.open("m:d", &props);
        for part in parts.iter().take(shown) {
            self.part("m:e", part, false);
        }
        self.close("m:d");
        if !alike {
            // At most as many as there are bars in the text of the formula,
            // one after the other.
            for (i, part) in parts.iter().enumerate().skip(1) {
                let beg = sign(bars.get(i - 1).copied().flatten());
                let end = if i + 1 == parts.len() {
                    sign(close)
                } else {
                    String::new()
                };
                self.open("m:d", &[("m:begChr", &beg), ("m:endChr", &end)]);
                self.part("m:e", part, false);
                self.close("m:d");
            }
        }
    }

    fn table(&mut self, t: &Table) {
        let line = match t.on_line {
            Some(Edge::First) => "top",
            Some(Edge::Last) => "bot",
            None => "center",
        };
        if t.lines {
            self.open("m:eqArr", &[("m:baseJc", line)]);
            for (at, row) in t.rows.iter().enumerate() {
                self.flush();
                self.x.open("m:e", &[]);
                let before = self.x.len();
                for (i, cell) in row.iter().enumerate() {
                    if i > 0 {
                        // Every other sign parts two columns, between which
                        // LaTeX keeps room and Word does not.
                        if i % 2 == 0 {
                            self.space(2.0, false);
                        }
                        // The sign that aligns lines, as Word writes it.
                        self.neutral('&');
                    }
                    self.row(&[cell]);
                }
                self.flush();
                if self.x.len() == before {
                    self.push(NOTHING, Look::default());
                }
                let all: Vec<&Math> = row.iter().collect();
                self.room_below(t, at, &all);
                self.close("m:e");
            }
            return self.close("m:eqArr");
        }
        let columns = t.rows.iter().map(Vec::len).max().unwrap_or(0);
        let columns = if t.vertical.is_empty() {
            columns
        } else {
            t.align.len()
        };
        let outer = |at: usize| t.vertical.contains(&at).then_some('|');
        let open = t.open.or_else(|| outer(0));
        let close = t.close.or_else(|| outer(columns));
        let inner: Vec<usize> = t
            .vertical
            .iter()
            .copied()
            .filter(|v| *v > 0 && *v < columns)
            .collect();
        let fence = open.is_some() || close.is_some() || !inner.is_empty();
        if fence {
            let sign = |c: Option<char>| c.map_or(String::new(), String::from);
            self.open(
                "m:d",
                &[
                    ("m:begChr", &sign(open)),
                    ("m:sepChr", "|"),
                    ("m:endChr", &sign(close)),
                ],
            );
        }
        // A line between columns stands between two matrices.
        let mut from = 0;
        for to in inner.into_iter().chain([columns]) {
            if fence {
                self.x.open("m:e", &[]);
            }
            self.matrix(t, from, to, line);
            if fence {
                self.close("m:e");
            }
            from = to;
        }
        if fence {
            self.close("m:d");
        }
    }

    /// Begins a row that goes on behind a line. Both sides are matrices of
    /// their own for Word, so this one gets the height of the whole row, or
    /// the rows would not stand beside one another.
    fn strut(&mut self, row: &[Math]) {
        self.open("m:phant", &[("m:show", "0"), ("m:zeroWid", "1")]);
        self.x.open("m:e", &[]);
        self.symbol('(', Variant::default());
        // Each side of a line writes the row again.
        let all: Vec<&Math> = row.iter().collect();
        if self.again(&all) {
            for m in row {
                self.row(&[m]);
            }
        }
        self.close("m:e");
        self.close("m:phant");
    }

    /// Whether a part of a formula may be written once more, where it only
    /// takes room. There is an end to how much of that there is.
    fn again(&mut self, parts: &[&Math]) -> bool {
        let most = self.struts.min(200);
        let mut left = most;
        let small = parts.iter().all(|m| is_small(m, &mut left));
        self.struts = self.struts.saturating_sub(most - left.min(most));
        small
    }

    /// Lines one below the other without room between them, the first of
    /// which is on the line of what is around.
    fn pile(&mut self) {
        self.open(
            "m:eqArr",
            &[("m:baseJc", "top"), ("m:rSpRule", "3"), ("m:rSp", "0")],
        );
    }

    /// Adds room below a row: something unseen that hangs down as far as
    /// the row does and then as much further as is asked for.
    fn room_below(&mut self, t: &Table, at: usize, row: &[&Math]) {
        let size = self.props.size.map_or(11.0, |s| s.0.0);
        let room: f64 = t
            .extra
            .iter()
            .filter(|(r, ..)| *r == at)
            .map(|(_, room, points)| if *points { *room } else { *room * size })
            .sum();
        // Less room than usual is nothing Word knows.
        if room < 0.5 {
            return;
        }
        self.flush();
        self.open(
            "m:phant",
            &[("m:show", "0"), ("m:zeroWid", "1"), ("m:zeroAsc", "1")],
        );
        self.x.open("m:e", &[]);
        self.pile();
        self.x.open("m:e", &[]);
        self.symbol('x', Variant::default());
        if self.again(row) {
            for m in row {
                self.row(&[m]);
            }
        }
        self.close("m:e");
        self.x.open("m:e", &[]);
        self.open("m:phant", &[("m:show", "0"), ("m:zeroDesc", "1")]);
        self.x.open("m:e", &[]).open("m:r", &[]);
        // An x of Cambria Math is this share of its size high.
        let letters = (room / 0.466 * 2.0).round().clamp(2.0, 3276.0);
        let font = "Cambria Math";
        self.x.open("w:rPr", &[]);
        self.x
            .empty("w:rFonts", &[("w:ascii", font), ("w:hAnsi", font)]);
        self.x.empty("w:sz", &[("w:val", &letters.to_string())]);
        self.x.close("w:rPr").leaf("m:t", &[], "x").close("m:r");
        self.close("m:e");
        self.close("m:phant");
        self.close("m:e");
        self.close("m:eqArr");
        self.close("m:e");
        self.close("m:phant");
    }

    /// Writes rows and columns. Word has no lines between rows, but boxes
    /// that show single sides: the rows above a line are a matrix of their
    /// own in a box with a line below.
    fn matrix(&mut self, t: &Table, from: usize, to: usize, line: &str) {
        let count = t.rows.len();
        let ruled = |at: usize| t.horizontal.contains(&at);
        let mut ends: Vec<usize> = (1..count).filter(|at| ruled(*at)).collect();
        ends.push(count);
        if !ruled(0) && !ruled(count) && ends.len() == 1 {
            return self.rows(t, from, to, line, 0..count, false);
        }
        let parted = ends.len() > 1;
        if parted {
            self.flush();
            self.x.open("m:m", &[]).open("m:mPr", &[]);
            self.x.empty("m:baseJc", &[("m:val", line)]);
            self.x.empty("m:plcHide", &[("m:val", "1")]);
            self.x.empty("m:rSpRule", &[("m:val", "3")]);
            self.x.empty("m:rSp", &[("m:val", "0")]);
            self.x.open("m:mcs", &[]).open("m:mc", &[]);
            self.x.open("m:mcPr", &[]);
            self.x.empty("m:count", &[("m:val", "1")]);
            self.x.empty("m:mcJc", &[("m:val", "center")]);
            self.x.close("m:mcPr").close("m:mc").close("m:mcs");
            self.control();
            self.x.close("m:mPr");
        }
        let mut start = 0;
        for end in ends {
            if parted {
                self.x.open("m:mr", &[]).open("m:e", &[]);
            }
            let (above, below) = (start == 0 && ruled(0), ruled(end));
            let boxed = above || below;
            if boxed {
                let mut hidden = Vec::new();
                if !above {
                    hidden.push(("m:hideTop", "1"));
                }
                if !below {
                    hidden.push(("m:hideBot", "1"));
                }
                hidden.extend([("m:hideLeft", "1"), ("m:hideRight", "1")]);
                self.open("m:borderBox", &hidden);
                self.x.open("m:e", &[]);
            }
            self.rows(t, from, to, line, start..end, parted);
            if boxed {
                self.close("m:e");
                self.close("m:borderBox");
            }
            if parted {
                self.close("m:e");
                self.x.close("m:mr");
            }
            start = end;
        }
        if parted {
            self.close("m:m");
        }
    }

    /// Writes some of the rows as one matrix. If they are `parted` from the
    /// others by a line, unseen cells of those make the columns as wide.
    fn rows(
        &mut self,
        t: &Table,
        from: usize,
        to: usize,
        line: &str,
        which: std::ops::Range<usize>,
        parted: bool,
    ) {
        self.flush();
        self.x.open("m:m", &[]).open("m:mPr", &[]);
        self.x.empty("m:baseJc", &[("m:val", line)]);
        self.x.empty("m:plcHide", &[("m:val", "1")]);
        self.x.open("m:mcs", &[]);
        for i in from..to.max(from + 1) {
            let align = t.align.get(i).or(t.align.last());
            self.x.open("m:mc", &[]).open("m:mcPr", &[]);
            self.x.empty("m:count", &[("m:val", "1")]);
            self.x.empty(
                "m:mcJc",
                &[(
                    "m:val",
                    match align {
                        Some(ColumnAlign::Left) => "left",
                        Some(ColumnAlign::Right) => "right",
                        _ => "center",
                    },
                )],
            );
            self.x.close("m:mcPr").close("m:mc");
        }
        self.x.close("m:mcs");
        self.control();
        self.x.close("m:mPr");
        let none = Math::Row(Vec::new());
        let divided = from > 0 || to < t.align.len() && !t.vertical.is_empty();
        for at in which.clone() {
            let row = &t.rows[at];
            self.x.open("m:mr", &[]);
            for i in from..to.max(from + 1) {
                let cell = row.get(i).unwrap_or(&none);
                let first = i == from;
                let strut = if parted && at + 1 == which.end {
                    Some(self.widest(t, i, &which))
                } else {
                    None
                };
                if strut.is_none() && !first {
                    self.part("m:e", cell, true);
                    continue;
                }
                let outer = std::mem::replace(&mut self.display, false);
                self.flush();
                self.x.open("m:e", &[]);
                let align = t.align.get(i).or(t.align.last());
                let sides = match (&strut, align) {
                    (Some(_), Some(ColumnAlign::Left)) => (true, false),
                    (Some(_), Some(ColumnAlign::Right)) => (false, true),
                    _ => (false, false),
                };
                if strut.is_some() {
                    self.pile();
                    self.x.open("m:e", &[]);
                }
                if sides.0 {
                    self.neutral('&');
                }
                if divided && first {
                    self.strut(row);
                }
                let before = self.x.len();
                self.row(&[cell]);
                if first {
                    let all: Vec<&Math> = row.iter().collect();
                    self.room_below(t, at, &all);
                }
                if sides.1 {
                    self.neutral('&');
                }
                self.flush();
                if strut.is_some() && self.x.len() == before {
                    self.push(NOTHING, Look::default());
                    self.flush();
                }
                if let Some(strut) = strut {
                    self.close("m:e");
                    self.flush();
                    self.x.open("m:e", &[]);
                    if sides.0 {
                        self.neutral('&');
                    }
                    self.open(
                        "m:phant",
                        &[("m:show", "0"), ("m:zeroAsc", "1"), ("m:zeroDesc", "1")],
                    );
                    self.part("m:e", strut, false);
                    self.close("m:phant");
                    // LibreOffice passes over what is unseen and takes an
                    // empty line for a mistake.
                    self.push(NOTHING, Look::default());
                    if sides.1 {
                        self.neutral('&');
                    }
                    self.close("m:e");
                    self.close("m:eqArr");
                }
                self.close("m:e");
                self.display = outer;
            }
            self.x.close("m:mr");
        }
        self.close("m:m");
    }

    /// The cell of a column that is likely the widest, of the rows that
    /// stand on other sides of a line.
    fn widest<'m>(
        &mut self,
        t: &'m Table,
        column: usize,
        but: &std::ops::Range<usize>,
    ) -> &'m Math {
        static NARROW: Math = Math::Symbol(
            '1',
            Class::Normal,
            Variant {
                alphabet: Alphabet::Plain,
                bold: false,
                italic: None,
                own_family: false,
                own_bold: false,
            },
            Limits::Never,
        );
        let cells = t.rows.iter().enumerate();
        let widest = cells
            // There may be thousands, each with a line of its own.
            .take(200)
            .filter(|(at, _)| !but.contains(at))
            .filter_map(|(_, row)| row.get(column))
            .max_by(|a, b| width(a).total_cmp(&width(b)));
        // All columns have one, so that they stand at the same height.
        match widest {
            Some(m) if width(m) > 0.0 && self.again(&[m]) => m,
            _ => &NARROW,
        }
    }
}

/// How wide a part is in heights of its letters, roughly.
fn width(m: &Math) -> f64 {
    let some = |m: &Option<Box<Math>>| m.as_ref().map_or(0.0, |m| width(m));
    match m {
        Math::Row(parts) => parts.iter().map(width).sum(),
        Math::Fenced { parts, .. } => parts.iter().map(|m| width(m) + 0.4).sum::<f64>() + 0.4,
        Math::Symbol(c, class, ..) => {
            let around = match class {
                Class::Relation | Class::Binary => 0.5,
                _ => 0.0,
            };
            crate::shape::rough_width(c.encode_utf8(&mut [0; 4])) + around
        }
        Math::Text(s, _) | Math::Operator(s, ..) => crate::shape::rough_width(s),
        Math::Space(w, points) => {
            if *points {
                w / 11.0
            } else {
                *w
            }
        }
        Math::Sized(..) => 0.5,
        Math::Group(b)
        | Math::Line(b, _)
        | Math::Class(b, ..)
        | Math::Size(b, _)
        | Math::Color(b, _)
        | Math::Cancel(b, ..)
        | Math::Boxed(b)
        | Math::Smash(b, ..)
        | Math::Accent { base: b, .. } => width(b),
        Math::Phantom(b, wide, _) => {
            if *wide {
                width(b)
            } else {
                0.0
            }
        }
        Math::Fraction { above, below, .. } => width(above).max(width(below)) * 0.75 + 0.1,
        Math::Root { body, .. } => width(body) + 0.7,
        Math::Scripts { base, below, above } => width(base) + some(below).max(some(above)) * 0.72,
        Math::Stack {
            base, above, below, ..
        } => width(base).max(some(above).max(some(below)) * 0.72),
        Math::Arrow { above, below, .. } => width(above).max(some(below)) * 0.72 + 1.0,
        Math::Table(t) => {
            let rows = t
                .rows
                .iter()
                .map(|r| r.iter().map(|m| width(m) + 1.0).sum());
            rows.fold(0.0, f64::max)
        }
    }
}

/// How wide the cells of a line are, each in sizes of its letters, roughly.
pub fn widths(cells: &[Math]) -> impl Iterator<Item = f64> {
    cells.iter().map(width)
}

/// Whether a part holds no matrix, so that it may be written twice.
fn is_small(m: &Math, left: &mut usize) -> bool {
    if *left == 0 {
        return false;
    }
    *left -= 1;
    let mut all = |m: &Math| is_small(m, left);
    match m {
        // Doubled in each of several levels it would be too much for Word.
        Math::Table(_) => false,
        Math::Row(parts) | Math::Fenced { parts, .. } => parts.iter().all(all),
        Math::Symbol(..) | Math::Text(..) | Math::Operator(..) | Math::Space(..) => true,
        Math::Sized(..) => true,
        Math::Group(b)
        | Math::Line(b, _)
        | Math::Class(b, ..)
        | Math::Size(b, _)
        | Math::Color(b, _)
        | Math::Cancel(b, ..)
        | Math::Boxed(b)
        | Math::Phantom(b, ..)
        | Math::Smash(b, ..)
        | Math::Accent { base: b, .. } => all(b),
        Math::Fraction { above, below, .. } => all(above) && all(below),
        Math::Root { body, index } => all(body) && index.iter().all(|m| all(m)),
        Math::Scripts { base, below, above }
        | Math::Stack {
            base, above, below, ..
        } => all(base) && below.iter().chain(above).all(|m| all(m)),
        Math::Arrow { above, below, .. } => all(above) && below.iter().all(|m| all(m)),
    }
}

/// A frame without its four sides, for lines through something.
const HIDDEN: [(&str, &str); 4] = [
    ("m:hideTop", "1"),
    ("m:hideBot", "1"),
    ("m:hideLeft", "1"),
    ("m:hideRight", "1"),
];

/// The parts of a row, with the rows in it opened up.
fn flatten<'m>(m: &'m Math, out: &mut Vec<&'m Math>) {
    match m {
        Math::Row(parts) => parts.iter().for_each(|p| flatten(p, out)),
        Math::Group(b) | Math::Size(b, _) => flatten(b, out),
        m => out.push(m),
    }
}

/// A sum or a function, which holds what follows it.
struct Head<'m> {
    /// The large sign, or nothing for a function.
    sign: Option<char>,
    base: &'m Math,
    below: Option<&'m Math>,
    above: Option<&'m Math>,
    limits: Limits,
    large: bool,
}

impl<'m> Head<'m> {
    fn of(m: &'m Math) -> Option<Self> {
        let mut stacked = false;
        let (base, below, above) = match m {
            Math::Scripts { base, below, above } => {
                (base.as_ref(), below.as_deref(), above.as_deref())
            }
            // "\underset" under a function is its limit.
            Math::Stack {
                base, below, above, ..
            } if below.is_some() != above.is_some() => {
                stacked = true;
                (base.as_ref(), below.as_deref(), above.as_deref())
            }
            m => (m, None, None),
        };
        // A large sign in braces is still one.
        let mut inner = base;
        while let Math::Group(b) = inner {
            inner = b;
        }
        let (sign, limits) = match inner {
            Math::Symbol(c, Class::Large, _, limits) => (Some(*c), *limits),
            Math::Operator(_, limits, _) => (None, *limits),
            Math::Class(b, Class::Large, limits) if matches!(b.as_ref(), Math::Line(..)) => {
                (None, *limits)
            }
            _ => return None,
        };
        let limits = if stacked { Limits::Always } else { limits };
        Some(Self {
            sign,
            base: inner,
            below,
            above,
            limits,
            large: sign.is_some(),
        })
    }
}

/// What a part does in the row it stands in.
fn class(m: &Math) -> Class {
    match m {
        Math::Symbol(_, class, ..)
        | Math::Class(_, class, _)
        | Math::Sized(_, _, class)
        | Math::Stack { class, .. } => *class,
        Math::Operator(..) => Class::Large,
        Math::Scripts { base, .. } => class(base),
        Math::Arrow { .. } => Class::Relation,
        _ => Class::Normal,
    }
}

/// Where the bracket that was opened before `from` is closed.
fn matching(items: &[&Math], from: usize) -> Option<usize> {
    let mut open = 0usize;
    // A bracket is looked for nearby only, so that many that are never
    // closed cost little.
    for (i, m) in items.iter().enumerate().skip(from).take(2000) {
        match class(m) {
            Class::Opening => open += 1,
            Class::Closing if matches!(m, Math::Symbol('!' | '?', ..)) => {}
            Class::Closing if open == 0 => return Some(i),
            Class::Closing => open -= 1,
            _ => {}
        }
    }
    None
}

/// Where the bar at `from` is closed, if there is one: by the next of its
/// kind, with something between them.
fn bars(items: &[&Math], from: usize) -> Option<usize> {
    let bar = |m: &Math| match m {
        Math::Symbol(c @ ('|' | '‖' | '∣' | '∥'), ..) => Some(*c),
        _ => None,
    };
    let own = bar(items.get(from)?)?;
    (from + 2..items.len().min(from + 2000)).find(|i| bar(items[*i]) == Some(own))
}

/// Where what a sum (`large`) or a function applies to ends. It begins at
/// `from`.
fn held_by(items: &[&Math], from: usize, large: bool) -> usize {
    let mut i = from;
    while matches!(items.get(i), Some(Math::Space(w, false)) if *w < 0.9) {
        i += 1;
    }
    let first = i;
    let mut start = i;
    while let Some(m) = items.get(i) {
        if matches!(m, Math::Table(t) if t.lines) || matches!(m, Math::Text(..)) && i > start {
            break;
        }
        if let Math::Space(w, points) = m {
            // A wide space sets things apart.
            if *points || *w >= 0.9 {
                break;
            }
            i += 1;
            continue;
        }
        // Bars that are not told apart by their look: the first opens,
        // the next one of its kind closes.
        if let Some(end) = bars(items, i) {
            let begins = i == start
                || matches!(class(items[i - 1]), Class::Binary | Class::Opening)
                || matches!(items[i - 1], Math::Space(..));
            if begins {
                i = end + 1;
                if !large {
                    break;
                }
                continue;
            }
        }
        // The "d" of an integral ends what a function applies to.
        if !large
            && i > start
            && matches!(m, Math::Symbol('d', ..))
            && matches!(items[i - 1], Math::Space(..))
            && matches!(items.get(i + 1), Some(Math::Symbol(c, ..)) if c.is_alphabetic())
        {
            break;
        }
        match class(m) {
            // A factorial belongs to what stands before it.
            Class::Closing if i > start && matches!(m, Math::Symbol('!', ..)) => {}
            Class::Relation | Class::Punctuation | Class::Closing => break,
            Class::Binary => {
                // A minus in front, or a product within a sum.
                let sign = matches!(m, Math::Symbol('−' | '-' | '+' | '±' | '∓', ..));
                if i > start && (!large || sign) {
                    break;
                }
            }
            Class::Opening => {
                let Some(end) = matching(items, i + 1) else {
                    break;
                };
                i = end + 1;
                if !large {
                    break;
                }
                continue;
            }
            // A function ends where the next one begins, unless it applies
            // to that one.
            Class::Large if !large && i > start => break,
            Class::Large if !large => {
                i += 1;
                while matches!(items.get(i), Some(Math::Space(w, false)) if *w < 0.9) {
                    i += 1;
                }
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
        if !large && matches!(m, Math::Fenced { .. }) {
            break;
        }
    }
    // Spaces at the end stand after the whole.
    while i > start && matches!(items.get(i - 1), Some(Math::Space(..))) {
        i -= 1;
    }
    if i == first { from } else { i }
}
