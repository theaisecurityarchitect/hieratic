//! Writes the properties of text and of paragraphs. The order of the
//! elements is the one the schema of the file format demands.

use crate::finer::Highlight;
use crate::model::{Case, Leader, ParProps, Script, TabAlign, TextProps, Theme};
use crate::values::{Color, Dir, HAlign, LineSpacing, Sides, Size, Stroke};
use crate::xml::Xml;

/// The longest way Word knows, 22 inches, in twips.
const MOST_TWIPS: i32 = 31_680;

/// What a run has beyond its text properties.
#[derive(Debug, Clone, Copy, Default)]
pub struct RunExtra<'a> {
    /// The identifier of a character style.
    pub style: Option<&'a str>,
    /// Use the heading font of the theme where no font is set.
    pub major_font: bool,
    /// Use the body font of the theme where no font is set.
    pub minor_font: bool,
    /// Do not check spelling.
    pub no_proof: bool,
}

/// Writes a colour attribute set: the value, and the theme colour if it is one.
fn color_attrs(c: Color, theme: &Theme) -> (String, Option<&'static str>) {
    (c.hex_string(theme), c.theme_name())
}

/// Writes the children of `w:rPr`. Returns whether anything was written.
pub fn run_props(x: &mut Xml, p: &TextProps, extra: RunExtra, theme: &Theme) {
    if let Some(style) = extra.style {
        x.val("w:rStyle", style);
    }
    if let Some(font) = &p.font {
        let f = font.0.as_str();
        x.empty(
            "w:rFonts",
            &[
                ("w:ascii", f),
                ("w:eastAsia", f),
                ("w:hAnsi", f),
                ("w:cs", f),
            ],
        );
    } else if extra.major_font {
        x.empty(
            "w:rFonts",
            &[
                ("w:asciiTheme", "majorHAnsi"),
                ("w:eastAsiaTheme", "majorEastAsia"),
                ("w:hAnsiTheme", "majorHAnsi"),
                ("w:cstheme", "majorBidi"),
            ],
        );
    } else if extra.minor_font {
        x.empty(
            "w:rFonts",
            &[
                ("w:asciiTheme", "minorHAnsi"),
                ("w:eastAsiaTheme", "minorEastAsia"),
                ("w:hAnsiTheme", "minorHAnsi"),
                ("w:cstheme", "minorBidi"),
            ],
        );
    }
    if let Some(b) = p.is_bold() {
        x.flag("w:b", b).flag("w:bCs", b);
    }
    if let Some(i) = p.italic {
        x.flag("w:i", i).flag("w:iCs", i);
    }
    if let Some(case) = p.case {
        x.flag("w:caps", case == Case::Upper);
    }
    if let Some(sc) = p.smallcaps {
        x.flag("w:smallCaps", sc);
    }
    if let Some(s) = p.strike {
        x.flag("w:strike", s.0);
    }
    if let Some(s) = p.double_strike {
        x.flag("w:dstrike", s);
    }
    if extra.no_proof {
        x.empty("w:noProof", &[]);
    }
    if let Some(h) = p.hidden {
        x.flag("w:vanish", h);
    }
    if let Some(c) = p.color {
        let (hex, theme_name) = color_attrs(c.flat, theme);
        match theme_name {
            Some(t) => x.empty("w:color", &[("w:val", &hex), ("w:themeColor", t)]),
            None => x.empty("w:color", &[("w:val", &hex)]),
        };
    }
    if let Some(t) = p.tracking {
        x.val("w:spacing", t.twips());
    }
    if let Some(w) = p.finer.font_width {
        x.val("w:w", w.0);
    }
    if let Some(on) = p.finer.kerning {
        // From which size on, in half points; 0 is off.
        x.val("w:kern", if on { 2 } else { 0 });
    }
    if let Some(shift) = p.baseline_shift {
        x.val("w:position", shift.half_points());
    }
    if let Some(size) = p.size {
        let hp = size.0.half_points().clamp(2, 3276);
        x.val("w:sz", hp).val("w:szCs", hp);
    }
    match p.highlight {
        Some(Highlight::Marker(m)) => {
            x.val("w:highlight", m);
        }
        Some(Highlight::None) => {
            x.val("w:highlight", "none");
        }
        _ => {}
    }
    if let Some(u) = p.underline {
        let kind = u.kind.unwrap_or("none");
        match u.color.map(|c| color_attrs(c, theme)) {
            Some((hex, Some(t))) => x.empty(
                "w:u",
                &[("w:val", kind), ("w:color", &hex), ("w:themeColor", t)],
            ),
            Some((hex, None)) => x.empty("w:u", &[("w:val", kind), ("w:color", &hex)]),
            None => x.val("w:u", kind),
        };
    }
    match &p.highlight {
        Some(Highlight::Shade(c)) => shading(x, *c, theme),
        Some(Highlight::Framed(fill, line)) => {
            border(x, "w:bdr", &Stroke::Line(line.clone()), 0, theme);
            if let Some(c) = fill {
                shading(x, *c, theme);
            }
        }
        _ => {}
    }
    if let Some(script) = p.script {
        x.val(
            "w:vertAlign",
            match script {
                Script::Normal => "baseline",
                Script::Super => "superscript",
                Script::Sub => "subscript",
            },
        );
    }
    if let Some(dir) = p.dir {
        x.flag("w:rtl", dir == Dir::Rtl);
    }
    if let Some(lang) = &p.lang {
        x.empty(
            "w:lang",
            &[
                ("w:val", &lang.0),
                ("w:eastAsia", &lang.0),
                ("w:bidi", &lang.0),
            ],
        );
    }
    crate::finer::write(x, p, theme);
}

/// Writes `w:rPr` if there is anything to say.
pub fn rpr(x: &mut Xml, p: &TextProps, extra: RunExtra, theme: &Theme) {
    let mut inner = Xml::fragment();
    run_props(&mut inner, p, extra, theme);
    if !inner.is_empty() {
        x.open("w:rPr", &[]).raw(&inner.finish()).close("w:rPr");
    }
}

/// Writes `w:shd` with a solid background.
pub fn shading(x: &mut Xml, c: Color, theme: &Theme) {
    let (hex, theme_name) = color_attrs(c, theme);
    match theme_name {
        Some(t) => x.empty(
            "w:shd",
            &[
                ("w:val", "clear"),
                ("w:color", "auto"),
                ("w:fill", &hex),
                ("w:themeFill", t),
            ],
        ),
        None => x.empty(
            "w:shd",
            &[("w:val", "clear"), ("w:color", "auto"), ("w:fill", &hex)],
        ),
    };
}

/// Writes one border element such as `w:top`. `space` is the distance to
/// the content in points.
pub fn border(x: &mut Xml, name: &str, stroke: &Stroke, space: i32, theme: &Theme) {
    match stroke {
        Stroke::Unset => {}
        Stroke::None => {
            x.empty(name, &[("w:val", "nil")]);
        }
        Stroke::Line(line) => {
            let (hex, theme_name) = match line.paint {
                Some(c) => color_attrs(c, theme),
                None => ("auto".to_owned(), None),
            };
            let sz = line.eighths().to_string();
            let space = space.to_string();
            let mut attrs = vec![
                ("w:val", line.dash.border()),
                ("w:sz", sz.as_str()),
                ("w:space", space.as_str()),
                ("w:color", hex.as_str()),
            ];
            if let Some(t) = theme_name {
                attrs.push(("w:themeColor", t));
            }
            x.empty(name, &attrs);
        }
    }
}

/// What a paragraph has beyond its own properties.
#[derive(Debug, Clone, Default)]
pub struct ParExtra<'a> {
    /// The identifier of the paragraph style.
    pub style: Option<&'a str>,
    /// A numbering: the identifier of the list and the level from 0.
    pub num: Option<(u32, u8)>,
    /// Whether its lines are passed over where lines are numbered.
    pub uncounted: bool,
    /// A section that ends with this paragraph, as ready XML.
    pub sect: Option<&'a str>,
    /// The properties of the paragraph mark, as ready XML of `w:rPr`.
    pub mark: Option<&'a str>,
    /// Keep with the next paragraph, whatever the properties say.
    pub keep_next: bool,
    /// The outline level from 0, for styles.
    pub outline: Option<u8>,
    /// The frame of a large first letter: how many lines it is high,
    /// whether it stands in the margin, and its distance in twips.
    pub drop_cap: Option<(u32, bool, i32)>,
    /// The look before a tracked change, as ready XML.
    pub was: Option<&'a str>,
}

fn jc_word(align: HAlign, rtl: bool) -> &'static str {
    // In Word "left" means the side where a line starts, so in right-to-left
    // paragraphs the two sides change places.
    match (align, rtl) {
        (HAlign::Start, _) | (HAlign::Left, false) | (HAlign::Right, true) => "left",
        (HAlign::End, _) | (HAlign::Right, false) | (HAlign::Left, true) => "right",
        (HAlign::Center, _) => "center",
        (HAlign::Justify, _) => "both",
    }
}

fn inset_pt(inset: Option<Sides<Size>>, pick: impl Fn(&Sides<Size>) -> Size, default: i32) -> i32 {
    inset.map_or(default, |s| (pick(&s).0.0.round() as i32).clamp(0, 31))
}

/// Writes the children of `w:pPr`.
pub fn par_props(x: &mut Xml, p: &ParProps, dir: Option<Dir>, extra: &ParExtra, theme: &Theme) {
    if let Some(style) = extra.style {
        x.val("w:pStyle", style);
    }
    if extra.keep_next {
        x.empty("w:keepNext", &[]);
    } else if let Some(s) = p.sticky {
        x.flag("w:keepNext", s);
    }
    if let Some(b) = p.breakable {
        x.flag("w:keepLines", !b);
    }
    if let Some(b) = p.page_break_before {
        x.flag("w:pageBreakBefore", b);
    }
    if let Some((lines, margin, gap)) = extra.drop_cap {
        let (lines, gap) = (lines.to_string(), gap.to_string());
        let mut attrs = vec![
            ("w:dropCap", if margin { "margin" } else { "drop" }),
            ("w:lines", lines.as_str()),
        ];
        if gap != "0" {
            attrs.push(("w:hSpace", &gap));
        }
        attrs.extend([
            ("w:wrap", "around"),
            ("w:vAnchor", "text"),
            ("w:hAnchor", if margin { "page" } else { "text" }),
        ]);
        x.empty("w:framePr", &attrs);
    }
    if let Some(w) = p.widow_control {
        x.flag("w:widowControl", w);
    }
    if let Some((num, level)) = extra.num {
        x.open("w:numPr", &[]);
        if num != 0 {
            x.val("w:ilvl", level);
        }
        x.val("w:numId", num);
        x.close("w:numPr");
    }
    if extra.uncounted {
        x.empty("w:suppressLineNumbers", &[]);
    }
    if p.stroke.is_some() || (p.fill.is_some() && p.inset.is_some()) {
        let unset = Sides::<Stroke>::default();
        let stroke = p.stroke.as_ref().unwrap_or(&unset);
        let mut inner = Xml::fragment();
        let sides: [(&str, &Stroke, i32); 4] = [
            ("w:top", &stroke.top, inset_pt(p.inset, |s| s.top, 1)),
            ("w:left", &stroke.left, inset_pt(p.inset, |s| s.left, 4)),
            (
                "w:bottom",
                &stroke.bottom,
                inset_pt(p.inset, |s| s.bottom, 1),
            ),
            ("w:right", &stroke.right, inset_pt(p.inset, |s| s.right, 4)),
        ];
        for (name, line, space) in sides {
            match (line, p.fill) {
                // Word lets the background reach as far as the lines. A
                // side that has a distance but no line gets a hairline in
                // the colour of the background, so the distance shows.
                (Stroke::Unset | Stroke::None, Some(fill)) if p.inset.is_some() && space > 0 => {
                    let (hex, theme_name) = color_attrs(fill, theme);
                    let space = space.to_string();
                    let mut attrs = vec![
                        ("w:val", "single"),
                        ("w:sz", "2"),
                        ("w:space", space.as_str()),
                        ("w:color", hex.as_str()),
                    ];
                    if let Some(t) = theme_name {
                        attrs.push(("w:themeColor", t));
                    }
                    inner.empty(name, &attrs);
                }
                _ => border(&mut inner, name, line, space, theme),
            }
        }
        if !inner.is_empty() {
            x.open("w:pBdr", &[]).raw(&inner.finish()).close("w:pBdr");
        }
    }
    if let Some(fill) = p.fill {
        shading(x, fill, theme);
    }
    if let Some(tabs) = &p.tabs
        && !tabs.is_empty()
    {
        x.open("w:tabs", &[]);
        let mut sorted: Vec<_> = tabs.iter().collect();
        sorted.sort_by_key(|t| t.at.0.twips());
        for tab in sorted {
            let pos = tab.at.0.twips().to_string();
            let val = match tab.align {
                TabAlign::Left => "left",
                TabAlign::Center => "center",
                TabAlign::Right => "right",
                TabAlign::Decimal => "decimal",
                TabAlign::Bar => "bar",
                TabAlign::Clear => "clear",
            };
            let leader = match tab.leader {
                Leader::None => None,
                Leader::Dots => Some("dot"),
                Leader::Dashes => Some("hyphen"),
                Leader::Line => Some("underscore"),
                Leader::MiddleDots => Some("middleDot"),
            };
            match leader {
                Some(l) => x.empty("w:tab", &[("w:val", val), ("w:leader", l), ("w:pos", &pos)]),
                None => x.empty("w:tab", &[("w:val", val), ("w:pos", &pos)]),
            };
        }
        x.close("w:tabs");
    }
    if let Some(h) = p.hyphenate {
        x.flag("w:suppressAutoHyphens", !h);
    }
    if let Some(d) = dir {
        x.flag("w:bidi", d == Dir::Rtl);
    }
    if p.above.is_some() || p.below.is_some() || p.line_spacing.is_some() {
        let before = p.above.map(|s| s.0.twips().to_string());
        let after = p.below.map(|s| s.0.twips().to_string());
        let line = p.line_spacing.map(|l| match l {
            LineSpacing::Multiple(m) => (((m * 240.0).round() as i32).to_string(), "auto"),
            LineSpacing::Exact(len) => (len.twips().to_string(), "exact"),
            LineSpacing::AtLeast(len) => (len.twips().to_string(), "atLeast"),
        });
        let mut attrs: Vec<(&str, &str)> = Vec::new();
        if let Some(b) = &before {
            attrs.push(("w:before", b));
        }
        if let Some(a) = &after {
            attrs.push(("w:after", a));
        }
        if let Some((l, rule)) = &line {
            attrs.push(("w:line", l));
            attrs.push(("w:lineRule", rule));
        }
        x.empty("w:spacing", &attrs);
    }
    if p.indent.is_some()
        || p.indent_end.is_some()
        || p.first_line_indent.is_some()
        || p.hanging_indent.is_some()
    {
        // A hanging indent moves the lines after the first one inwards;
        // the first line stays where "indent" puts it.
        let left = match (p.indent, p.hanging_indent) {
            // Word knows no longer way than 22 inches.
            (i, Some(h)) => Some(
                i.map_or(0, |l| l.twips())
                    .saturating_add(h.0.twips())
                    .clamp(-MOST_TWIPS, MOST_TWIPS),
            ),
            (i, None) => i.map(|l| l.twips()),
        }
        .map(|v| v.to_string());
        let right = p.indent_end.map(|l| l.twips().to_string());
        let first = p.first_line_indent.map(|l| l.0.twips().to_string());
        let hanging = p.hanging_indent.map(|l| l.0.twips().to_string());
        let mut attrs: Vec<(&str, &str)> = Vec::new();
        if let Some(v) = &left {
            attrs.push(("w:left", v));
        }
        if let Some(v) = &right {
            attrs.push(("w:right", v));
        }
        if let Some(v) = &hanging {
            attrs.push(("w:hanging", v));
        } else if let Some(v) = &first {
            attrs.push(("w:firstLine", v));
        }
        x.empty("w:ind", &attrs);
    }
    if let Some(t) = p.tight {
        x.flag("w:contextualSpacing", t);
    }
    if let Some(a) = p.alignment() {
        x.val("w:jc", jc_word(a, dir == Some(Dir::Rtl)));
    }
    if let Some(level) = extra
        .outline
        .or(p.outline_level.map(|l| l.saturating_sub(1)))
    {
        x.val("w:outlineLvl", level.min(9));
    }
    if let Some(mark) = extra.mark {
        x.raw(mark);
    }
    if let Some(sect) = extra.sect {
        x.raw(sect);
    }
    if let Some(was) = extra.was {
        x.raw(was);
    }
}

/// Writes `w:pPr` if there is anything to say.
pub fn ppr(x: &mut Xml, p: &ParProps, dir: Option<Dir>, extra: &ParExtra, theme: &Theme) {
    let mut inner = Xml::fragment();
    par_props(&mut inner, p, dir, extra, theme);
    if !inner.is_empty() {
        x.open("w:pPr", &[]).raw(&inner.finish()).close("w:pPr");
    }
}
