//! Pictures: the files a document may name, and what is read from a
//! picture without decoding it — its format and its size.
//!
//! Hieratic opens no files and no web addresses. A picture is handed over
//! by the caller in [`Files`], or stands in the JSON as a `data:` address.
//! The bytes go into the document as they are; nothing in them is run.
//!
//! The recognising of formats is to be replaced by the shared crate
//! `kheru-ooxml` when the package layer is.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::xml::{self, XmlLimits};

/// The most files that can be handed over.
pub const MAX_FILES: usize = 1000;
/// The longest name of a file.
pub const MAX_FILE_NAME: usize = 255;

/// The files a document may name, such as pictures: bytes under a name.
#[derive(Debug, Clone, Default)]
pub struct Files(Arc<BTreeMap<String, Arc<[u8]>>>);

impl Files {
    /// No files.
    pub fn new() -> Self {
        Self::default()
    }

    /// Hands over a file under a name. Returns `false`, and leaves the
    /// file out, if the name is empty or too long or there are too many
    /// files. A second file under the same name takes the place of the
    /// first.
    pub fn insert(&mut self, name: impl Into<String>, data: impl Into<Arc<[u8]>>) -> bool {
        let name = name.into();
        if name.is_empty() || name.len() > MAX_FILE_NAME {
            return false;
        }
        if self.0.len() >= MAX_FILES && !self.0.contains_key(&name) {
            return false;
        }
        Arc::make_mut(&mut self.0).insert(name, data.into());
        true
    }

    /// The file under a name.
    pub fn get(&self, name: &str) -> Option<&Arc<[u8]>> {
        self.0.get(name)
    }

    /// The names of the files, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// How many files there are.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are no files.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A picture format that Word shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Format {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
    /// GIF. Word shows the first frame.
    Gif,
    /// BMP.
    Bmp,
    /// SVG. Word before 2016 needs a bitmap next to it.
    Svg,
}

impl Format {
    /// The file extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Gif => "gif",
            Self::Bmp => "bmp",
            Self::Svg => "svg",
        }
    }

    /// The content type.
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Bmp => "image/bmp",
            Self::Svg => "image/svg+xml",
        }
    }
}

/// What is known about a picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Info {
    /// The format.
    pub format: Format,
    /// The width in pixels; for SVG in its own units.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// Pixels per inch across and down, if the file says.
    pub dpi: Option<(f64, f64)>,
}

impl Info {
    /// The size the picture has by itself, in points: by the resolution
    /// the file states, or at 72 pixels to the inch if it states none.
    pub fn size_pt(&self) -> (f64, f64) {
        let (dx, dy) = self
            .dpi
            .filter(|(x, y)| (10.0..=10_000.0).contains(x) && (10.0..=10_000.0).contains(y))
            .unwrap_or((72.0, 72.0));
        (
            f64::from(self.width) * 72.0 / dx,
            f64::from(self.height) * 72.0 / dy,
        )
    }
}

fn be16(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(u32::from(u16::from_be_bytes([s[0], s[1]])))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn le16(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(u32::from(u16::from_le_bytes([s[0], s[1]])))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn png(data: &[u8]) -> Option<Info> {
    if data.get(12..16)? != b"IHDR" {
        return None;
    }
    let (width, height) = (be32(data, 16)?, be32(data, 20)?);
    // The resolution stands in a chunk before the picture data.
    let mut dpi = None;
    let mut at = 8usize;
    // A file has few chunks before its data; the bound guards against one
    // made of nothing but tiny chunks.
    for _ in 0..10_000 {
        let Some(len) = be32(data, at) else { break };
        let Some(kind) = data.get(at + 4..at + 8) else {
            break;
        };
        if kind == b"IDAT" || kind == b"IEND" {
            break;
        }
        if kind == b"pHYs" && len == 9 && data.get(at + 16) == Some(&1) {
            let per_metre = (be32(data, at + 8)?, be32(data, at + 12)?);
            dpi = Some((
                f64::from(per_metre.0) * 0.0254,
                f64::from(per_metre.1) * 0.0254,
            ));
        }
        at = at.checked_add(12)?.checked_add(len as usize)?;
    }
    Some(Info {
        format: Format::Png,
        width,
        height,
        dpi,
    })
}

fn jpeg(data: &[u8]) -> Option<Info> {
    let mut dpi = None;
    let mut at = 2usize;
    // Every step moves on by at least two bytes, so the loop ends.
    loop {
        // Segments start with FF, possibly padded with more FF.
        if *data.get(at)? != 0xFF {
            return None;
        }
        let mut marker = *data.get(at + 1)?;
        while marker == 0xFF {
            at += 1;
            marker = *data.get(at + 1)?;
        }
        at += 2;
        match marker {
            // Markers without a length.
            0x01 | 0xD0..=0xD8 => continue,
            // The end of the picture, or its data, before any size.
            0xD9 | 0xDA => return None,
            _ => {}
        }
        let len = be16(data, at)? as usize;
        if len < 2 {
            return None;
        }
        let is_frame = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_frame {
            return Some(Info {
                format: Format::Jpeg,
                height: be16(data, at + 3)?,
                width: be16(data, at + 5)?,
                dpi,
            });
        }
        if marker == 0xE0 && data.get(at + 2..at + 7) == Some(b"JFIF\0") {
            let (x, y) = (be16(data, at + 10)?, be16(data, at + 12)?);
            dpi = match *data.get(at + 9)? {
                1 => Some((f64::from(x), f64::from(y))),
                2 => Some((f64::from(x) * 2.54, f64::from(y) * 2.54)),
                _ => None,
            };
        }
        at = at.checked_add(len)?;
    }
}

/// A length in an SVG, in pixels of 96 to the inch.
fn svg_length(s: &str) -> Option<f64> {
    let t = s.trim();
    let split = t
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .unwrap_or(t.len());
    // "em" and "ex" start with a letter that may stand in a number.
    let split = if t[..split].ends_with(['e', 'E']) {
        split - 1
    } else {
        split
    };
    let (number, unit) = t.split_at(split);
    let n: f64 = number.parse().ok()?;
    let factor = match unit.trim() {
        "" | "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "mm" => 96.0 / 25.4,
        "cm" => 96.0 / 2.54,
        _ => return None,
    };
    let v = n * factor;
    (v.is_finite() && v > 0.0).then_some(v)
}

/// The namespace of SVG.
const SVG_NS: &str = "http://www.w3.org/2000/svg";
/// The namespace of links between elements.
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

/// The elements of SVG that only draw. Everything else is refused: what
/// runs, what moves, what links, and what loads.
const SVG_ELEMENTS: &[&str] = &[
    "svg",
    "g",
    "defs",
    "symbol",
    "use",
    "title",
    "desc",
    "metadata",
    "switch",
    "view",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "textPath",
    "image",
    "style",
    "linearGradient",
    "radialGradient",
    "stop",
    "pattern",
    "clipPath",
    "mask",
    "marker",
    "filter",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
];

/// Namespaces of notes that drawing programs leave in their files. No
/// program that shows the picture acts on them.
const NOTE_NAMESPACES: &[&str] = &[
    "http://www.inkscape.org/namespaces/inkscape",
    "http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd",
    "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
    "http://creativecommons.org/ns#",
    "http://web.resource.org/cc/",
    "http://purl.org/dc/elements/1.1/",
    "http://ns.adobe.com/",
    "http://www.bohemiancoding.com/sketch/ns",
    "http://www.serif.com/",
    "http://www.figma.com/figma/ns",
];

/// The most namespaces an SVG declares.
const MAX_SVG_NAMESPACES: usize = 64;

fn is_note_namespace(uri: &str) -> bool {
    NOTE_NAMESPACES
        .iter()
        .any(|n| uri == *n || (n.ends_with('/') && uri.starts_with(n)))
}

/// Checks text that a program may read as CSS or as an address: nothing
/// in it may load or run anything. `sheet` says that it is a whole style
/// sheet and not one value, `note` that it is a note of a drawing program,
/// where paths of files are common.
fn svg_value(value: &str, sheet: bool, note: bool) -> Result<(), String> {
    // White space and control characters are passed over when an address
    // is read, so they are taken out before looking.
    let mut text: String = value
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect::<String>()
        .to_lowercase();
    // What stands in a comment is not looked at by anyone.
    while let Some(start) = text.find("/*") {
        match text[start + 2..].find("*/") {
            Some(end) => text.replace_range(start..start + 2 + end + 2, ""),
            None => text.truncate(start),
        }
    }
    let loads = || {
        Err("the SVG loads or runs something; only references to its own parts, as \"url(#…)\", are allowed".to_owned())
    };
    for word in [
        "javascript:",
        "vbscript:",
        "livescript:",
        "image-set(",
        "image(",
        "src(",
        "element(",
        "cross-fade(",
        "expression(",
        "-moz-binding",
        "behavior:",
        "@import",
    ] {
        if text.contains(word) {
            return loads();
        }
    }
    let mut rest = text.as_str();
    while let Some(at) = rest.find("url(") {
        rest = &rest[at + 4..];
        if !rest.trim_start_matches(['\'', '"']).starts_with('#') {
            return loads();
        }
    }
    if sheet && (text.contains('\\') || text.contains('@')) {
        return Err(
            "the style sheet of the SVG has a backslash or an \"@\" rule; such sheets can hide what they load and are refused"
                .into(),
        );
    }
    if !sheet && !note && text.contains('\\') {
        return Err(
            "an attribute of the SVG has a backslash; such values can hide what they load and are refused"
                .into(),
        );
    }
    Ok(())
}

/// Whether an address inside an SVG is a small bitmap carried along.
fn svg_bitmap_address(value: &str) -> bool {
    let lower = value.trim_start().to_ascii_lowercase();
    [
        "data:image/png;base64,",
        "data:image/jpeg;base64,",
        "data:image/gif;base64,",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

/// Reads the size of an SVG and refuses what could reach outside the
/// file or run. Only elements that draw are let through, only in the
/// namespace of SVG, and every address must point into the picture
/// itself.
fn svg(data: &[u8]) -> Result<Info, String> {
    if data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF]) || data.contains(&0) {
        return Err("the SVG must be stored as UTF-8".into());
    }
    let limits = XmlLimits {
        max_depth: 128,
        max_nodes: 500_000,
        max_attrs: 256,
    };
    // Instructions to the program that reads the file can name style
    // sheets, and the reader below passes them over: look for them here.
    let body = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    let start = body
        .iter()
        .position(|c| !c.is_ascii_whitespace())
        .unwrap_or(0);
    let mut after = &body[start..];
    if after.starts_with(b"<?xml") && after.get(5).is_some_and(u8::is_ascii_whitespace) {
        let end = after
            .windows(2)
            .position(|w| w == b"?>")
            .ok_or("the SVG cannot be read: its first line does not end")?;
        let declaration = String::from_utf8_lossy(&after[..end]).to_ascii_lowercase();
        if let Some(at) = declaration.find("encoding") {
            let named: String = declaration[at + 8..]
                .chars()
                .filter(|c| !c.is_whitespace() && !matches!(c, '=' | '"' | '\''))
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .collect();
            if !matches!(named.as_str(), "utf-8" | "utf8" | "us-ascii" | "ascii") {
                return Err("the SVG must be stored as UTF-8".into());
            }
        }
        after = &after[end + 2..];
    }
    if after.windows(2).any(|w| w == b"<?") {
        return Err(
            "the SVG holds a processing instruction (\"<?…?>\"); such pictures can load style sheets and are refused"
                .into(),
        );
    }
    let root = xml::parse_bytes(data, limits).map_err(|e| {
        if e.contains("document type") {
            format!("the SVG cannot be read: {e}; remove the \"<!DOCTYPE …>\" line")
        } else {
            format!("the SVG cannot be read: {e}")
        }
    })?;

    // Namespaces in force: each entry names the one before it in the same
    // chain, so nothing is copied from element to element.
    let mut scopes: Vec<(usize, &str, &str)> =
        vec![(0, "xml", "http://www.w3.org/XML/1998/namespace")];
    let resolve = |scopes: &[(usize, &str, &str)], mut at: usize, prefix: &str| -> Option<String> {
        loop {
            let (parent, p, uri) = scopes[at];
            if p == prefix {
                return (!uri.is_empty()).then(|| uri.to_owned());
            }
            if at == 0 {
                return None;
            }
            at = parent;
        }
    };
    let split = |name: &str| -> (String, String) {
        match name.split_once(':') {
            Some((prefix, local)) => (prefix.to_owned(), local.to_owned()),
            None => (String::new(), name.to_owned()),
        }
    };
    // Walk every element without recursion.
    let mut stack = vec![(&root, 0usize)];
    let mut first = true;
    while let Some((e, mut scope)) = stack.pop() {
        for (key, value) in &e.attrs {
            let prefix = match key.as_str() {
                "xmlns" => "",
                k => match k.strip_prefix("xmlns:") {
                    Some(p) => p,
                    None => continue,
                },
            };
            if scopes.len() > MAX_SVG_NAMESPACES {
                return Err(format!(
                    "the SVG declares more than {MAX_SVG_NAMESPACES} namespaces"
                ));
            }
            scopes.push((scope, prefix, value.as_str()));
            scope = scopes.len() - 1;
        }
        let (prefix, name) = split(&e.name);
        let namespace = resolve(&scopes, scope, &prefix).unwrap_or_default();
        if first {
            first = false;
            if name != "svg" {
                return Err("the picture is not PNG, JPEG, GIF, BMP or SVG".into());
            }
            if namespace != SVG_NS {
                return Err(format!(
                    "the SVG does not say that it is one; its first element needs xmlns=\"{SVG_NS}\""
                ));
            }
        }
        let shown: String = e.name.chars().take(40).collect();
        let drawing = namespace == SVG_NS;
        if drawing && !SVG_ELEMENTS.contains(&name.as_str()) {
            return Err(format!(
                "the SVG has a <{shown}> element; only elements that draw are accepted, nothing that runs, moves, links or loads"
            ));
        }
        if !drawing && !is_note_namespace(&namespace) {
            return Err(format!(
                "the SVG has a <{shown}> element that is not SVG; such content is refused"
            ));
        }
        for (key, value) in &e.attrs {
            if key == "xmlns" || key.starts_with("xmlns:") {
                continue;
            }
            let (prefix, local) = split(key);
            let shown: String = key.chars().take(40).collect();
            let of = if prefix.is_empty() {
                String::new()
            } else {
                match resolve(&scopes, scope, &prefix) {
                    Some(uri) => uri,
                    None => {
                        return Err(format!(
                            "the SVG cannot be read: the attribute \"{shown}\" has an unknown prefix"
                        ));
                    }
                }
            };
            let note = is_note_namespace(&of);
            if prefix == "xml" {
                if !matches!(local.as_str(), "space" | "lang" | "id") {
                    return Err(format!(
                        "the SVG has the attribute \"{shown}\", which can turn its addresses outward; such pictures are refused"
                    ));
                }
            } else if !(of.is_empty() || of == XLINK_NS || of == SVG_NS || note) {
                return Err(format!(
                    "the SVG has the attribute \"{shown}\" that is not SVG; such content is refused"
                ));
            }
            let lower = local.to_ascii_lowercase();
            if drawing && !note && lower.starts_with("on") && lower.len() > 2 {
                return Err(format!(
                    "the SVG has the event handler \"{shown}\"; pictures that can run something are refused"
                ));
            }
            if matches!(lower.as_str(), "href" | "src") && !value.trim_start().starts_with('#') {
                let carries = drawing && matches!(name.as_str(), "image" | "feImage");
                if !(carries && svg_bitmap_address(value)) {
                    return Err(
                        "the SVG points at an address outside itself; only \"#…\" is allowed, and in <image> a PNG, JPEG or GIF as a \"data:\" address"
                            .into(),
                    );
                }
                continue;
            }
            svg_value(value, false, note)?;
        }
        if drawing && name == "style" {
            svg_value(&e.text(), true, false)?;
        }
        stack.extend(e.elements().map(|child| (child, scope)));
    }
    let view = root.attr("viewBox").and_then(|v| {
        let n: Vec<Option<f64>> = v
            .split([' ', ',', '\t', '\n', '\r'])
            .filter(|s| !s.is_empty())
            .map(|s| s.parse().ok())
            .collect();
        match n[..] {
            [Some(_), Some(_), Some(w), Some(h)]
                if w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite() =>
            {
                Some((w, h))
            }
            _ => None,
        }
    });
    let width = root.attr("width").and_then(svg_length);
    let height = root.attr("height").and_then(svg_length);
    let (w, h) = match (width, height, view) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some((vw, vh))) => (w, w * vh / vw),
        (None, Some(h), Some((vw, vh))) => (h * vw / vh, h),
        (None, None, Some(v)) => v,
        _ => {
            return Err(
                "the SVG states no size; give its root a \"viewBox\", or \"width\" and \"height\""
                    .into(),
            );
        }
    };
    if w > 1_000_000.0 || h > 1_000_000.0 {
        return Err("the SVG states a size of more than a million units".into());
    }
    let px = |v: f64| v.round().clamp(1.0, 1_000_000.0) as u32;
    Ok(Info {
        format: Format::Svg,
        width: px(w),
        height: px(h),
        // SVG lengths are 96 to the inch.
        dpi: Some((96.0, 96.0)),
    })
}

/// Recognises a picture by its content, never by a name, and reads its
/// size. Nothing is decoded.
///
/// Fails if the bytes are none of the formats Word shows, if the header
/// is damaged, or if a side is zero or longer than `max_side` pixels.
pub fn probe(data: &[u8], max_side: u32) -> Result<Info, String> {
    let damaged = || "the picture is damaged: its size cannot be read".to_owned();
    let cut_off = || "the picture is cut off: its end is missing".to_owned();
    // Some programs fill a file up with zeros.
    let filled = data.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
    let end = &data[..filled];
    let info = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let info = png(data).ok_or_else(damaged)?;
        if !data.ends_with(b"\0\0\0\0IEND\xAE\x42\x60\x82") {
            return Err(cut_off());
        }
        info
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let info = jpeg(data).ok_or_else(damaged)?;
        if !end.ends_with(&[0xFF, 0xD9]) {
            return Err(cut_off());
        }
        info
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        if !end.ends_with(b";") || data.len() < 14 {
            return Err(cut_off());
        }
        Info {
            format: Format::Gif,
            width: le16(data, 6).ok_or_else(damaged)?,
            height: le16(data, 8).ok_or_else(damaged)?,
            dpi: None,
        }
    } else if data.starts_with(b"BM") && le32(data, 14).is_some_and(|n| n >= 40) {
        // The header says where the picture data starts and how long the
        // file is.
        let starts = le32(data, 10).ok_or_else(damaged)? as usize;
        let stated = le32(data, 2).ok_or_else(damaged)? as usize;
        if starts < 54 || starts >= data.len() || stated > data.len() {
            return Err(cut_off());
        }
        // A negative height means that the rows run from top to bottom.
        Info {
            format: Format::Bmp,
            width: (le32(data, 18).ok_or_else(damaged)? as i32).unsigned_abs(),
            height: (le32(data, 22).ok_or_else(damaged)? as i32).unsigned_abs(),
            dpi: None,
        }
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return Err(
            "the picture is WebP, which Word cannot show; convert it to PNG or JPEG".into(),
        );
    } else {
        let start = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
        let utf16 = data.starts_with(&[0xFF, 0xFE])
            || data.starts_with(&[0xFE, 0xFF])
            || data.starts_with(b"<\0")
            || data.starts_with(b"\0<");
        if utf16 || start.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'<') {
            svg(data)?
        } else {
            return Err("the picture is not PNG, JPEG, GIF, BMP or SVG".into());
        }
    };
    if info.width == 0 || info.height == 0 {
        return Err("the picture has no size".into());
    }
    if info.width > max_side || info.height > max_side {
        return Err(format!(
            "the picture is {} by {} pixels; a side may have at most {max_side}",
            info.width, info.height
        ));
    }
    Ok(info)
}

/// Decodes base64 in the usual alphabet. White space is skipped; padding
/// may be left out.
pub fn base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut buffer, mut bits, mut padding) = (0u32, 0u32, 0usize);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                padding += 1;
                continue;
            }
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => {
                return Err(
                    "the base64 content holds a character that does not belong there".into(),
                );
            }
        };
        if padding > 0 {
            return Err("the base64 content goes on after its end".into());
        }
        buffer = (buffer << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    if padding > 2 || bits >= 6 {
        return Err("the base64 content is cut off".into());
    }
    Ok(out)
}

/// The bytes of a `data:` address with base64 content.
pub fn data_address(src: &str) -> Result<Vec<u8>, String> {
    let rest = src
        .get(..5)
        .filter(|p| p.eq_ignore_ascii_case("data:"))
        .map(|_| &src[5..])
        .ok_or("not a \"data:\" address")?;
    let (head, body) = rest
        .split_once(',')
        .ok_or("the \"data:\" address has no comma before its content")?;
    if !head.to_ascii_lowercase().ends_with(";base64") {
        return Err("the \"data:\" address must hold base64: \"data:image/png;base64,…\"".into());
    }
    base64(body)
}

/// Writes a PNG of one colour: a stand-in where a bitmap is needed, and
/// a picture for tests.
pub fn solid_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    use crate::zip::crc32;
    let (width, height) = (width.clamp(1, 4096), height.clamp(1, 4096));
    let mut row = vec![0u8];
    row.extend(std::iter::repeat_n(rgba, width as usize).flatten());
    let raw = row.repeat(height as usize);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], body: &[u8]| {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        let mut tagged = kind.to_vec();
        tagged.extend_from_slice(body);
        out.extend_from_slice(&tagged);
        out.extend_from_slice(&crc32(&tagged).to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend_from_slice(&width.to_be_bytes());
    head.extend_from_slice(&height.to_be_bytes());
    // 8 bits a channel, red green blue alpha, no interlacing.
    head.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6),
    );
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_size_and_resolution() {
        let png = solid_png(30, 20, [1, 2, 3, 255]);
        let info = probe(&png, 1000).unwrap();
        assert_eq!(
            (info.format, info.width, info.height),
            (Format::Png, 30, 20)
        );
        // No resolution stated: 72 to the inch, a pixel is a point.
        assert_eq!(info.size_pt(), (30.0, 20.0));
        assert!(probe(&png, 25).unwrap_err().contains("at most 25"));
        assert!(probe(&png[..20], 1000).is_err());
    }

    #[test]
    fn jpeg_gif_and_bmp_headers() {
        // SOI, JFIF at 300 dpi, a comment, then a baseline frame 640 by 480.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16];
        jpeg.extend_from_slice(b"JFIF\0\x01\x02\x01\x01\x2C\x01\x2C\0\0");
        jpeg.extend_from_slice(&[0xFF, 0xFE, 0, 4, b'h', b'i']);
        jpeg.extend_from_slice(&[0xFF, 0xC0, 0, 11, 8, 0x01, 0xE0, 0x02, 0x80, 1, 1, 0x11, 0]);
        // Without its end the picture is cut off.
        assert!(probe(&jpeg, 10_000).unwrap_err().contains("cut off"));
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        let info = probe(&jpeg, 10_000).unwrap();
        assert_eq!(
            (info.format, info.width, info.height),
            (Format::Jpeg, 640, 480)
        );
        assert_eq!(info.dpi, Some((300.0, 300.0)));
        // Cut off anywhere, it is an error and never a panic.
        for end in 0..jpeg.len() {
            let _ = probe(&jpeg[..end], 10_000);
        }
        assert!(probe(b"GIF89a\x10\x00\x08\x00rest", 100).is_err());
        let gif = b"GIF89a\x10\x00\x08\x00\x00\x00\x00rest;";
        let info = probe(gif, 100).unwrap();
        assert_eq!((info.format, info.width, info.height), (Format::Gif, 16, 8));
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[0; 12]);
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&7u32.to_le_bytes());
        bmp.extend_from_slice(&(-5i32).to_le_bytes());
        // Only a header: the picture data is missing.
        assert!(probe(&bmp, 100).unwrap_err().contains("cut off"));
        bmp.resize(54 + 4, 0);
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        let size = bmp.len() as u32;
        bmp[2..6].copy_from_slice(&size.to_le_bytes());
        let info = probe(&bmp, 100).unwrap();
        assert_eq!((info.format, info.width, info.height), (Format::Bmp, 7, 5));
        assert!(
            probe(b"RIFF\0\0\0\0WEBPVP8 ", 100)
                .unwrap_err()
                .contains("WebP")
        );
        assert!(probe(b"hello", 100).is_err());
        assert!(probe(b"", 100).is_err());
    }

    #[test]
    fn svg_size_and_what_is_refused() {
        let ok = br##"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100"><use href="#a"/><rect id="a" fill="url(#g)"/></svg>"##;
        let info = probe(ok, 10_000).unwrap();
        assert_eq!(
            (info.format, info.width, info.height),
            (Format::Svg, 200, 100)
        );
        assert_eq!(info.size_pt(), (150.0, 75.0));
        let sized = br#"<svg xmlns="http://www.w3.org/2000/svg" width="2in" height="10mm"/>"#;
        let info = probe(sized, 10_000).unwrap();
        assert_eq!((info.width, info.height), (192, 38));
        const NS: &str = r#"xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1""#;
        for bad in [
            format!("<svg {NS}><script>alert(1)</script></svg>"),
            format!(r#"<svg {NS} onload="x()"/>"#),
            format!(r#"<svg {NS}><image href="https://example.org/a.png"/></svg>"#),
            format!(
                r#"<svg {NS}><image xlink:href="file:///etc/passwd" xmlns:xlink="http://www.w3.org/1999/xlink"/></svg>"#
            ),
            format!(r#"<svg {NS}><rect fill="url(https://example.org/x)"/></svg>"#),
            format!("<svg {NS}><style>@import url(x.css);</style></svg>"),
            format!("<svg {NS}><foreignObject/></svg>"),
            format!(r#"<svg {NS}><a href="javascript:x()"/></svg>"#),
            format!(r#"<!DOCTYPE svg [<!ENTITY a "b">]><svg {NS}/>"#),
            r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#.to_owned(),
            // It has to say that it is SVG.
            r#"<svg viewBox="0 0 1 1"/>"#.to_owned(),
            "<html/>".to_owned(),
        ] {
            assert!(probe(bad.as_bytes(), 10_000).is_err(), "{bad}");
        }
    }

    /// What the review of the picture stage got through the first check.
    #[test]
    fn svg_lets_only_drawing_through() {
        const HEAD: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:h="http://www.w3.org/1999/xhtml" xmlns:xi="http://www.w3.org/2001/XInclude" viewBox="0 0 9 9">"#;
        let refused = [
            // Addresses turned outward, or set by an animation.
            r##"<g xml:base="http://evil.example/"><image href="#x.png"/></g>"##,
            r##"<a><set attributeName="href" to="http://evil.example/"/></a>"##,
            r##"<image><animate attributeName="href" values="http://evil.example/a;b"/></image>"##,
            r##"<set attributeName="href" to="java&#9;script:alert(1)"/>"##,
            r##"<rect fill="java&#9;script:alert(1)"/>"##,
            // A second address behind an allowed one.
            r##"<rect style="fill:url(#g); background:url(http://evil.example/)"/>"##,
            r##"<rect fill="url(#g) url(http://evil.example/)"/>"##,
            r##"<rect style="fill:url(#g)/**/;x:url(http://evil.example/)"/>"##,
            // Escapes of style sheets.
            r##"<style>@\69mport "http://evil.example/";</style>"##,
            r##"<style>a{fill:u\72l(http://evil.example/)}</style>"##,
            r##"<rect style="fill:u\72l(http://evil.example/)"/>"##,
            // Addresses without url(.
            r##"<style>a{background:image-set("http://evil.example/" 1x)}</style>"##,
            r##"<rect style="background:image-set('http://evil.example/' 1x)"/>"##,
            r##"<style>@font-face{font-family:x;src:src("http://evil.example/")}</style>"##,
            r##"<style>@media print{a{fill:red}}</style>"##,
            // Content that is not SVG.
            r##"<h:img srcset="http://evil.example/ 1x"/>"##,
            r##"<h:video poster="http://evil.example/"/>"##,
            r##"<h:meta http-equiv="refresh" content="0;url=http://evil.example/"/>"##,
            r##"<h:iframe srcdoc="x"/>"##,
            r##"<xi:include xpointer="x"/>"##,
            r##"<x xmlns="urn:unknown"/>"##,
            r##"<rect h:onclick="x()"/>"##,
            // Links, and pictures inside pictures.
            r##"<a href="data:image/svg+xml;base64,PHN2Zy8+"><rect/></a>"##,
            r##"<image href="data:image/svg+xml,%3Csvg%3E%3Cscript/%3E%3C/svg%3E"/>"##,
            r##"<use href="other.svg#a"/>"##,
            r##"<feImage href="//evil.example/a.png"/>"##,
            r##"<SCRIPT/>"##,
        ];
        for body in refused {
            let svg = format!("{HEAD}{body}</svg>");
            assert!(probe(svg.as_bytes(), 10_000).is_err(), "{body}");
        }
        const PLAIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#;
        for whole in [
            format!(
                r#"<?xml version="1.0"?><?xml-stylesheet href="http://evil.example/x.css"?>{PLAIN}"#
            ),
            format!(r#"<?xml version="1.0" encoding="UTF-7"?>{PLAIN}"#),
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><?x y?></svg>"#.to_owned(),
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 abc 10 20"/>"#.to_owned(),
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="1e9" height="1"/>"#.to_owned(),
        ] {
            assert!(probe(whole.as_bytes(), 10_000).is_err(), "{whole}");
        }
        let doctype = probe(
            format!(r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "x.dtd">{PLAIN}"#).as_bytes(),
            10_000,
        )
        .unwrap_err();
        assert!(doctype.contains("remove the \"<!DOCTYPE"), "{doctype}");
        let utf16 = probe(b"\xFF\xFE<\0s\0v\0g\0/\0>\0", 10_000).unwrap_err();
        assert!(utf16.contains("UTF-8"), "{utf16}");
        // What drawing programs write stays welcome.
        let accepted = [
            r##"<defs><linearGradient id="g"><stop offset="0"/></linearGradient></defs><style>.a{fill:url(#g)} /* note */</style><rect class="a"/>"##,
            r##"<rect fill="url('#g')" style="stroke:url( #g )"/>"##,
            r##"<image href="data:image/png;base64,iVBORw0KGgo="/>"##,
            r##"<text font-family="online, Arial">only one</text><title>on the web</title>"##,
            r##"<metadata><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"/></metadata>"##,
            r##"<sodipodi:namedview xmlns:sodipodi="http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd" onlyinkscape="1"/>"##,
            r##"<g xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" inkscape:export-filename="C:\Users\me\x.png" xml:space="preserve"/>"##,
            r##"<use xlink:href="#a"/><filter><feGaussianBlur stdDeviation="2"/></filter>"##,
        ];
        for body in accepted {
            let svg = format!("{HEAD}{body}</svg>");
            let found = probe(svg.as_bytes(), 10_000);
            assert!(found.is_ok(), "{body}: {found:?}");
        }
        // White space before the picture, however much.
        let mut spaced = vec![b' '; 5000];
        spaced.extend_from_slice(PLAIN.replace("0 0 1 1", "0 0 3 2").as_bytes());
        assert_eq!(probe(&spaced, 100).unwrap().width, 3);
    }

    #[test]
    fn bitmaps_need_their_end() {
        let png = solid_png(2, 2, [0, 0, 0, 255]);
        assert!(probe(&png, 100).is_ok());
        let cut = probe(&png[..png.len() - 12], 100).unwrap_err();
        assert!(cut.contains("cut off"), "{cut}");
        // A header with any bytes behind it is no picture.
        let mut carrier = png[..33].to_vec();
        carrier.extend_from_slice(&[7u8; 4096]);
        assert!(probe(&carrier, 100).is_err());
    }

    #[test]
    fn base64_and_data_addresses() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVs\nbG8").unwrap(), b"hello");
        assert_eq!(base64("").unwrap(), b"");
        assert!(base64("a").is_err());
        assert!(base64("aGVsbG8=x").is_err());
        assert!(base64("aGV$").is_err());
        assert_eq!(data_address("data:image/png;base64,aGk=").unwrap(), b"hi");
        assert!(data_address("data:text/plain,hi").is_err());
        assert!(data_address("http://example.org").is_err());
    }

    #[test]
    fn files_are_bounded() {
        let mut files = Files::new();
        assert!(files.insert("a.png", vec![1u8]));
        assert!(!files.insert("", vec![1u8]));
        assert!(!files.insert("x".repeat(300), vec![1u8]));
        for i in 0..MAX_FILES {
            files.insert(format!("f{i}"), vec![0u8]);
        }
        assert_eq!(files.len(), MAX_FILES);
        assert!(files.insert("a.png", vec![2u8]));
        assert_eq!(&**files.get("a.png").unwrap(), &[2u8]);
    }
}
