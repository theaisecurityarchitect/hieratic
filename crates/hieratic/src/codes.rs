//! Codes to scan, as drawings: the bars or squares as one outline, and the
//! digits below them as text.

use serde_json::{Map, Value, json};

use crate::barcode::{Kind, Level, Symbol};
use crate::curve::Point;
use crate::decode::{Cx, decode_map};
use crate::model::{Floating, ParProps};
use crate::shape::{Form, Group, Part};
use crate::values::{Color, HAlign, Size, Width};
use crate::{keyword, object};

keyword! {
    /// The kind of a code to scan.
    pub enum CodeKind {
        /// A QR code.
        Qr = "qr" | "qrcode" | "qr_code",
        /// Code 128: letters, digits and simple signs.
        Code128 = "code128" | "code_128",
        /// The number of an article.
        Ean13 = "ean13" | "ean_13" | "ean",
        /// The short number of an article.
        Ean8 = "ean8" | "ean_8",
        /// The number of an article in North America.
        UpcA = "upca" | "upc_a" | "upc",
        /// Capitals, digits and a few signs.
        Code39 = "code39" | "code_39",
        /// Digits in pairs.
        Itf = "itf",
        /// The number of a trading unit.
        Itf14 = "itf14" | "itf_14",
        /// Code 128 with marked parts.
        Gs1128 = "gs1_128",
        /// Small squares.
        DataMatrix = "datamatrix" | "data_matrix",
        /// Data Matrix with marked parts.
        Gs1DataMatrix = "gs1_datamatrix" | "gs1_data_matrix",
        /// As on tickets.
        Aztec = "aztec",
        /// As on boarding passes.
        Pdf417 = "pdf417",
    }
}

keyword! {
    /// How much of a code may be covered.
    pub enum CodeLevel {
        /// About 15 percent.
        Medium = "medium",
        /// About 7 percent.
        Low = "low",
        /// About 25 percent.
        Quartile = "quartile",
        /// About 30 percent.
        High = "high",
    }
}

keyword! {
    /// The form of a Data Matrix code.
    pub enum CodeShape {
        /// As wide as high.
        Square = "square",
        /// Two to four times as wide as high.
        Rectangle = "rectangle",
    }
}

object! {
    /// A QR code or bar code.
    pub struct Barcode {
        /// What it says. "qr", "datamatrix", "aztec" and "pdf417" hold any text; "code128" holds letters, digits and simple signs, "code39" only capitals, and "itf" digits. "ean13", "ean8", "upca" and "itf14" are numbers, with or without their check digit. The kinds of GS1 take parts with their identifiers in brackets: "(01)04012345678901(10)AB1".
        pub value: String,
        /// The kind of code: "qr" (the default), "code128", "ean13", "ean8", "upca", "code39", "itf", "itf14", "gs1_128", "datamatrix", "gs1_datamatrix", "aztec" or "pdf417".
        pub kind: CodeKind,
        /// How much of a code may be damaged or covered: "low", "medium", "quartile" or "high". Only for "qr", "aztec" and "pdf417"; others have it fixed.
        pub level: CodeLevel,
        /// The form of "datamatrix" and "gs1_datamatrix". A "rectangle" is for narrow places and holds less.
        pub shape: CodeShape,
        /// The width, with the free space around. By default large enough to be scanned from close by.
        pub width: Option<Width>,
        /// The length of the bars, 2 cm by default and 32 mm for "itf14". For a code of squares, how high it is with its free space, if there is no `width`.
        pub height: Option<Width>,
        /// Whether what it says stands below the bars for people to read. By default only for "ean13", "ean8", "upca" and "itf14".
        pub show_value: Option<bool>,
        /// The colour of the dark parts, black by default. Scanners need it dark on light.
        pub color: Option<Color>,
        /// What is behind the code and its free space. By default nothing.
        pub background: Option<Color>,
        /// Whether the free space that scanners need is kept around the code.
        pub quiet: bool = true,
        /// A description for those who cannot see it. By default what the code says.
        pub alt: Option<String>,
        /// The name Word shows for it.
        pub name: Option<String>,
        /// For a code that stands as a block: where it stands across the width.
        pub align: Option<HAlign>,
        /// For a code that stands as a block: the space above.
        pub above: Option<Size>,
        /// For a code that stands as a block: the space below.
        pub below: Option<Size>,
    }
    flatten(place: Floating)
    required(value)
}

/// What the drawing is made of by itself; everything else is said of the
/// group it becomes.
const OWN: &[&str] = &[
    "type",
    "value",
    "kind",
    "level",
    "shape",
    "width",
    "height",
    "show_value",
    "color",
    "background",
    "quiet",
];

/// Points in a millimetre.
const MM: f64 = 72.0 / 25.4;

/// Reads a code, which becomes a group of shapes.
pub(crate) fn decode(
    map: &Map<String, Value>,
    cx: &mut Cx,
    block: bool,
) -> Option<(Group, ParProps)> {
    let before = cx.problem_count();
    let b: Barcode = decode_map(map, cx, &["type"]);
    if cx.problem_count() > before {
        return None;
    }
    let rgb = |c: Option<Color>, usual: [u8; 3]| match c {
        None => Some(usual),
        Some(Color::Rgb(r, g, b)) => Some([r, g, b]),
        Some(_) => None,
    };
    if let (Some(dark), Some(light)) = (rgb(b.color, [0; 3]), rgb(b.background, [255; 3])) {
        let [dark, light] = [dark, light].map(|[r, g, b]| format!("{r:02x}{g:02x}{b:02x}"));
        let apart = crate::access::contrast(&dark, &light).unwrap_or(21.0);
        // From 0 to 21: above, the darker is the code.
        let turned =
            crate::access::contrast(&dark, "000000") > crate::access::contrast(&light, "000000");
        if turned || apart < 3.0 {
            let key = if map.contains_key("color") {
                "color"
            } else {
                "background"
            };
            cx.key(key, |cx| {
                cx.warn(
                    "scanners may not read this: a code is dark on a light ground",
                    None,
                );
            });
        }
    }
    let symbol = match b.symbol() {
        Ok(s) => s,
        Err(why) => {
            cx.key("value", |cx| cx.error(why, None));
            return None;
        }
    };
    if !cx.count_elements(symbol.cost() / 64) {
        return None;
    }
    let (elements, module, sizes) = b.drawing(&symbol, map, cx)?;
    let mut group: Map<String, Value> = map
        .iter()
        .filter(|(k, _)| !OWN.contains(&k.replace('-', "_").as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if !map.contains_key("alt") && !map.contains_key("decorative") {
        group.insert("alt".into(), json!(symbol.words));
    }
    if matches!(b.width, Some(Width::Ratio(_)))
        && let Some(v) = map.get("width")
    {
        group.insert("width".into(), v.clone());
    }
    group.insert("elements".into(), Value::Array(elements));
    // Its figures look as they do on every code.
    let looks = (cx.handed.clone(), cx.passed.clone(), cx.line_looks.clone());
    (cx.handed, cx.passed, cx.line_looks) = Default::default();
    let line_em = cx.line_em.take();
    let made = crate::shape::decode_group(&group, cx, block);
    (cx.handed, cx.passed, cx.line_looks) = looks;
    cx.line_em = line_em;
    let (mut group, par) = made?;
    // The outline is our own, and as long as it has to be.
    if let Some(Part::Shape(s)) = group.spec.elements.0.get_mut(1)
        && let Form::Outline(items, ..) = &mut s.form
    {
        s.spec.fill_rule = crate::shape::FillRule::EvenOdd;
        *items = symbol.path(Point::ZERO, module, sizes.0, sizes.1);
    }
    Some((group, par))
}

impl Barcode {
    fn symbol(&self) -> Result<Symbol, String> {
        use CodeKind as K;
        let wide = self.shape == CodeShape::Rectangle;
        let kind = match self.kind {
            K::Gs1DataMatrix if wide => Kind::WideGs1DataMatrix,
            K::DataMatrix if wide => Kind::WideDataMatrix,
            K::Qr => Kind::Qr,
            K::Code128 => Kind::Code128,
            K::Ean13 => Kind::Ean13,
            K::Ean8 => Kind::Ean8,
            K::UpcA => Kind::UpcA,
            K::Code39 => Kind::Code39,
            K::Itf => Kind::Itf,
            K::Itf14 => Kind::Itf14,
            K::Gs1128 => Kind::Gs1128,
            K::Gs1DataMatrix => Kind::Gs1DataMatrix,
            K::DataMatrix => Kind::DataMatrix,
            K::Aztec => Kind::Aztec,
            K::Pdf417 => Kind::Pdf417,
        };
        let level = match self.level {
            CodeLevel::Low => Level::Low,
            CodeLevel::Medium => Level::Medium,
            CodeLevel::Quartile => Level::Quartile,
            CodeLevel::High => Level::High,
        };
        Symbol::new(kind, level, &self.value)
    }

    /// The elements of the group, the size of a module, how long bars are and
    /// how much shorter some of them.
    fn drawing(
        &self,
        symbol: &Symbol,
        map: &Map<String, Value>,
        cx: &mut Cx,
    ) -> Option<(Vec<Value>, f64, (f64, f64))> {
        let before = cx.problem_count();
        // Sizes usual for reading from close by: 0.42 mm for the squares of
        // a QR code, 0.33 mm for the thinnest bar. ITF-14 stands on cartons
        // and is larger by the rules of GS1.
        let squares = symbol.height == Some(symbol.width) || self.shape == CodeShape::Rectangle;
        let natural = match (squares, symbol.bearers) {
            (true, _) => 1.2,
            (_, true) => 0.495 * MM,
            _ => 0.935,
        };
        let labelled = symbol.height.is_none()
            && self
                .show_value
                .unwrap_or(symbol.has_digits() || symbol.bearers);
        let (left, right, above) = if self.quiet {
            symbol.quiet
        } else if labelled {
            symbol.overhang()
        } else {
            (0, 0, 0)
        };
        let across = (symbol.width + left + right) as f64;
        let mut given = |key: &str, w: Option<Width>| match w {
            Some(Width::Fixed(l)) if l.0 > 0.0 => Some(l.0.min(crate::shape::MAX_SIDE)),
            None | Some(Width::Auto) => None,
            Some(Width::Ratio(_)) if key == "width" => None,
            Some(_) => {
                cx.key(key, |cx| {
                    cx.error_hint(
                        format!("the {key} of a code is a length above zero"),
                        "write for example \"3cm\"",
                    );
                });
                None
            }
        };
        let width = given("width", self.width);
        let height = given("height", self.height);
        if cx.problem_count() > before {
            return None;
        }
        let width = width
            // The height of a square code gives its width as well.
            .or_else(|| {
                let high = symbol.height? + 2 * above;
                height.map(|h| h * across / high as f64)
            })
            .unwrap_or((across * natural).min(16.0 * 10.0 * MM))
            .min(crate::shape::MAX_SIDE);
        let module = width / across;
        let length = match symbol.height {
            Some(h) => h as f64 * module,
            None => height.unwrap_or(if symbol.bearers { 32.0 } else { 20.0 } * MM),
        };
        let top = above as f64 * module;
        let mut high = length + 2.0 * top;
        let mut shorter = 0.0;
        let mut texts = Vec::new();
        let colour = |key: &str, usual: &str| match map.get(key) {
            Some(v) => v.clone(),
            None => json!(usual),
        };
        let pt = |v: f64| json!(format!("{v:.3}pt"));
        if labelled {
            let own = symbol.has_digits();
            let size = if own {
                shorter = (5.0 * module).min(length / 2.0);
                11.0 * module
            } else {
                // A line as wide as the code at most.
                let signs = symbol.below.iter().map(|(_, t)| t.chars().count());
                let signs = signs.max().unwrap_or(1).max(1);
                (width / (signs as f64 * 0.6)).min(10.0)
            }
            // Word knows sizes from one point on.
            .max(1.0);
            let line = length - shorter + if own { module } else { 0.3 * size };
            // Figures are about two thirds of the size high, and a line
            // begins about a quarter above them.
            let y = line - 0.22 * size;
            let deep = 1.35 * size;
            high = high.max(y + deep);
            for (middle, text) in &symbol.below {
                let wide = if own { 9.0 * module } else { width };
                let x = (left as f64 + middle) * module - wide / 2.0;
                texts.push(json!({
                    "type": "textbox",
                    "x": pt(x.max(0.0)), "y": pt(y),
                    "width": pt(wide), "height": pt(deep),
                    "inset": 0,
                    "fill": "none", "stroke": "none",
                    "content": [{
                        "type": "paragraph", "align": "center", "dir": "ltr",
                        "above": 0, "below": 0, "line_spacing": 1,
                        "first_line_indent": 0,
                        // On a dark ground programs would turn it white.
                        "size": pt(size), "color": colour("color", "black"),
                        "text": [{ "type": "span", "text": text }],
                    }],
                }));
            }
        }
        let at = Point::new(left as f64 * module, top);
        let wide = symbol.width as f64 * module;
        let mut elements = vec![
            json!({
                "type": "rect", "decorative": true,
                "width": pt(width), "height": pt(high),
                "fill": colour("background", "none"), "stroke": "none",
            }),
            json!({
                "type": "curve",
                "x": pt(at.x), "y": pt(at.y),
                "width": pt(wide), "height": pt(length),
                "path": format!("M0 0H{wide:.3}V{length:.3}H0Z"),
                "fill": colour("color", "black"), "stroke": "none",
            }),
        ];
        // Bars along the ends of the others. They are shapes of their own: in
        // one outline, what is covered twice would be left out.
        let thick = if symbol.bearers {
            (2.0 * module).min(length / 4.0)
        } else {
            0.0
        };
        if thick > 0.0 {
            for y in [at.y, at.y + length - thick] {
                elements.push(json!({
                    "type": "rect", "decorative": true,
                    "x": pt(at.x), "y": pt(y), "width": pt(wide), "height": pt(thick),
                    "fill": colour("color", "black"), "stroke": "none",
                }));
            }
        }
        elements.append(&mut texts);
        Some((elements, module, (length, shorter)))
    }
}
