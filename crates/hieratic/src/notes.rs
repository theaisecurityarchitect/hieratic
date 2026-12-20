//! What a picture says about the one who took it: the place, the camera,
//! the time, the program, words and small copies of the picture. None of it
//! is shown, and none of it should go into a document unasked.
//!
//! Only what surrounds the picture is taken out; its data stays as it is. An
//! SVG is XML, so there the same is a matter of elements and attributes.

use std::fmt::Write as _;

use crate::picture::{SVG_NS, is_note_namespace, svg_bitmap};
use crate::xml::{self, Element, Node, XmlLimits};

/// The picture without such notes, or `None` if it has none.
pub fn without_notes(data: &[u8]) -> Option<Vec<u8>> {
    let out = match plain(data) {
        Some(out) => out,
        None if data.starts_with(b"BM") => return None,
        None => svg(data)?,
    };
    (out.len() != data.len() || out != data).then_some(out)
}

/// A PNG, JPEG or GIF without its notes, or `None` if it is something else
/// or cannot be walked through. `probe` refuses those, so that no notes stay
/// without a word.
pub(crate) fn plain(data: &[u8]) -> Option<Vec<u8>> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(data)
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        jpeg(data)
    } else if data.starts_with(b"GIF8") {
        gif(data)
    } else {
        None
    }
}

/// The SVG without its notes: what stands in `metadata`, `title` and `desc`,
/// what drawing programs add for themselves, comments, and the notes in the
/// bitmaps it carries. Names of its parts and its style sheets stay, since
/// what is drawn can hang on them.
///
/// The picture must have been looked at by `probe`, which bounds its depth
/// and its namespaces.
fn svg(data: &[u8]) -> Option<Vec<u8>> {
    let limits = XmlLimits {
        max_depth: 128,
        max_nodes: 500_000,
        max_attrs: 256,
    };
    let root = xml::parse_bytes(data, limits).ok()?;
    if root.name.rsplit(':').next() != Some("svg") {
        return None;
    }
    let mut sheets = String::new();
    let mut stack = vec![&root];
    while let Some(e) = stack.pop() {
        if e.name.rsplit(':').next() == Some("style") {
            sheets.push_str(&e.text());
        }
        stack.extend(e.elements());
    }
    let remark = |mark: &[u8]| data.windows(mark.len()).any(|w| w == mark);
    let mut clean = CleanSvg {
        out: String::with_capacity(data.len()),
        styled: !sheets.trim().is_empty(),
        by_attribute: sheets.contains('['),
        in_switch: false,
        changed: remark(b"<!--") || remark(b"<?xpacket"),
    };
    clean.element(&root, &mut Vec::new());
    clean.changed.then(|| clean.out.into_bytes())
}

/// An SVG that is written again without its notes.
struct CleanSvg {
    out: String,
    /// It has a style sheet, which may count the elements.
    styled: bool,
    /// Its style sheet may ask for any attribute.
    by_attribute: bool,
    /// The element stands in a `switch`, of which one child is drawn.
    in_switch: bool,
    changed: bool,
}

/// What a prefix stands for, among the namespaces in force.
fn namespace<'a>(scopes: &[(&str, &'a str)], prefix: &str) -> &'a str {
    scopes
        .iter()
        .rfind(|(p, _)| *p == prefix)
        .map_or("", |(_, uri)| uri)
}

/// The prefix an attribute declares, if it declares one.
fn declared(key: &str) -> Option<&str> {
    match key {
        "xmlns" => Some(""),
        _ => key.strip_prefix("xmlns:"),
    }
}

/// Adds the namespaces an element declares. What holds already is passed
/// over, so that the list stays as short as `probe` allows.
fn declare<'a>(e: &'a Element, scopes: &mut Vec<(&'a str, &'a str)>) {
    for (key, value) in &e.attrs {
        if let Some(prefix) = declared(key)
            && namespace(scopes, prefix) != value
        {
            scopes.push((prefix, value));
        }
    }
}

/// Whether an element is a note, by its namespace and name.
fn is_note(e: &Element, scopes: &[(&str, &str)]) -> bool {
    let (prefix, name) = e.name.split_once(':').unwrap_or(("", &e.name));
    let uri = namespace(scopes, prefix);
    is_note_namespace(uri) || (uri == SVG_NS && matches!(name, "metadata" | "title" | "desc"))
}

/// Whether a note holds what counts outside it: a part with a name, which
/// can be drawn elsewhere, or a style sheet.
fn holds_parts<'a>(e: &'a Element, scopes: &mut Vec<(&'a str, &'a str)>) -> bool {
    let before = scopes.len();
    declare(e, scopes);
    let found = (!is_note(e, scopes) && (e.attr("id").is_some() || e.name.ends_with("style")))
        || e.elements().any(|child| holds_parts(child, scopes));
    scopes.truncate(before);
    found
}

// The depth is bounded by `svg`, so these may call themselves.
impl CleanSvg {
    fn element<'a>(&mut self, e: &'a Element, scopes: &mut Vec<(&'a str, &'a str)>) {
        let before = scopes.len();
        declare(e, scopes);
        if is_note(e, scopes) {
            if holds_parts(e, scopes) {
                self.emptied(e, scopes);
                scopes.truncate(before);
                return;
            }
            // Programs pass over what is not SVG when they choose.
            let prefix = e.name.split_once(':').map_or("", |(p, _)| p);
            let passed_over = self.in_switch && namespace(scopes, prefix) != SVG_NS;
            scopes.truncate(before);
            if !self.styled || passed_over {
                self.changed = true;
                return;
            }
            // An empty one in its place: a style sheet may count, or go by
            // its name, its class or its number.
            let own = e.name.rsplit(':').next().unwrap_or_default();
            let name = match own {
                "title" | "desc" => own,
                _ => "metadata",
            };
            let start = self.out.len();
            let _ = write!(self.out, "<{name}");
            if namespace(scopes, "") != SVG_NS {
                let _ = write!(self.out, " xmlns=\"{SVG_NS}\"");
            }
            for key in ["class", "id"] {
                if let Some(value) = e.attr(key) {
                    let _ = write!(self.out, " {key}=\"{}\"", xml::escape(value));
                }
            }
            self.out.push_str("/>");
            let mut before = String::new();
            e.write(&mut before);
            self.changed |= before != self.out[start..];
            return;
        }
        self.out.push('<');
        self.out.push_str(&e.name);
        for (key, value) in &e.attrs {
            let note = match declared(key) {
                Some(_) => is_note_namespace(value),
                None => {
                    let of = key
                        .split_once(':')
                        .map_or("", |(p, _)| namespace(scopes, p));
                    let words = key.starts_with("data-") || key.starts_with("aria-");
                    // What a drawing program wrote goes even if a style
                    // sheet asks for it: it can be the path of a file.
                    is_note_namespace(of) || (words && !self.by_attribute)
                }
            };
            if note {
                self.changed = true;
                continue;
            }
            let other = match key.rsplit(':').next() {
                Some("href" | "src") => self.bitmap(value),
                Some("id" | "class") => None,
                // These are addresses and names, and not how it looks.
                Some("requiredExtensions" | "requiredFeatures" | "systemLanguage") => None,
                _ if declared(key).is_some() => None,
                // A selector can ask for the value as it is written.
                _ if self.by_attribute => None,
                // Most say how it looks, in the words of style sheets.
                _ => self.remarks(value),
            };
            let value = xml::escape(other.as_deref().unwrap_or(value));
            let _ = write!(self.out, " {key}=\"{value}\"");
        }
        if e.children.is_empty() {
            self.out.push_str("/>");
        } else {
            self.out.push('>');
            let chooses = e.name.rsplit(':').next() == Some("switch");
            // A remark can lie in several pieces of text. Elements in a
            // style sheet are no part of it: they go, or stand behind it if
            // something may point at them.
            if e.name.rsplit(':').next() == Some("style") {
                let (mut sheet, mut kept) = (String::new(), Vec::new());
                for child in &e.children {
                    match child {
                        Node::Text(text) => {
                            self.changed |= !kept.is_empty();
                            sheet.push_str(text);
                        }
                        Node::Element(child) if holds_parts(child, scopes) => kept.push(child),
                        Node::Element(_) => self.changed = true,
                    }
                }
                let sheet = self.remarks(&sheet).unwrap_or(sheet);
                self.out.push_str(&escape_text(&sheet));
                for child in kept {
                    self.in_switch = false;
                    self.element(child, scopes);
                }
                let _ = write!(self.out, "</{}>", e.name);
                scopes.truncate(before);
                return;
            }
            for child in &e.children {
                self.in_switch = chooses;
                match child {
                    Node::Element(child) => self.element(child, scopes),
                    Node::Text(text) => self.out.push_str(&escape_text(text)),
                }
            }
            let _ = write!(self.out, "</{}>", e.name);
        }
        scopes.truncate(before);
    }

    /// A note that has to stay for the parts in it: a `metadata` without
    /// words of its own, which is never drawn either.
    fn emptied<'a>(&mut self, e: &'a Element, scopes: &mut Vec<(&'a str, &'a str)>) {
        let start = self.out.len();
        let _ = write!(self.out, "<metadata xmlns=\"{SVG_NS}\"");
        for (key, value) in &e.attrs {
            if key.starts_with("xmlns:") && !is_note_namespace(value) {
                let _ = write!(self.out, " {key}=\"{}\"", xml::escape(value));
            }
        }
        self.out.push('>');
        let mut own = String::new();
        own.push('<');
        own.push_str(&e.name);
        for (key, value) in &e.attrs {
            let _ = write!(own, " {key}=\"{}\"", xml::escape(value));
        }
        own.push('>');
        self.changed |= own != self.out[start..];
        for child in &e.children {
            match child {
                Node::Element(child) => self.element(child, scopes),
                Node::Text(text) => self.changed |= !text.is_empty(),
            }
        }
        self.out.push_str("</metadata>");
    }

    /// The style sheet or the style without the remarks in it, if it has
    /// any.
    fn remarks(&mut self, sheet: &str) -> Option<String> {
        let plain = without_remarks(sheet)?;
        self.changed = true;
        Some(plain)
    }

    /// The address of a bitmap carried along, without the notes in it.
    fn bitmap(&mut self, address: &str) -> Option<String> {
        // Only bitmaps, so this goes one step down.
        let data = svg_bitmap(address)?;
        let clean = plain(&data).filter(|clean| *clean != data)?;
        self.changed = true;
        let (head, _) = address.split_once(',')?;
        Some(format!("{head},{}", crate::lock::base64(&clean)))
    }
}

pub(crate) fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // It was written out, and stays so.
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
    out
}

/// CSS without its remarks, or `None` if it has none. In a text between
/// quotes, and in an address without them, the same signs are no remark.
fn without_remarks(sheet: &str) -> Option<String> {
    if !sheet.contains("/*") {
        return None;
    }
    let mut out = String::with_capacity(sheet.len());
    let mut quote = None;
    let mut found = false;
    let mut rest = sheet;
    while let Some(c) = rest.chars().next() {
        let mut len = c.len_utf8();
        match quote {
            _ if c == '\\' => len += rest[1..].chars().next().map_or(0, char::len_utf8),
            Some(q) => {
                if c == q || matches!(c, '\n' | '\r' | '\x0C') {
                    quote = None;
                }
            }
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if rest.starts_with("/*") => {
                // An empty one stays: it parts two words, and a space would
                // mean something.
                out.push_str("/**/");
                let end = rest[2..].find("*/");
                found |= end != Some(0);
                rest = end.map_or("", |end| &rest[end + 4..]);
                continue;
            }
            None => {
                let head = rest.get(..4).filter(|h| h.eq_ignore_ascii_case("url("));
                let inner = head.map(|_| rest[4..].trim_start());
                if inner.is_some_and(|i| !i.starts_with(['"', '\''])) {
                    len = rest.find(')').map_or(rest.len(), |end| end + 1);
                }
            }
        }
        out.push_str(&rest[..len]);
        rest = &rest[len..];
    }
    found.then_some(out)
}

/// Which way up the picture is to be shown, from the notes of a camera: a
/// number from 2 to 8 if it is turned.
fn turned(tiff: &[u8]) -> Option<u16> {
    let big = match tiff.get(..4)? {
        b"MM\0*" => true,
        b"II*\0" => false,
        _ => return None,
    };
    let two = |at: usize| -> Option<u16> {
        let b: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let b: [u8; 4] = tiff.get(4..8)?.try_into().ok()?;
    let start = if big {
        u32::from_be_bytes(b)
    } else {
        u32::from_le_bytes(b)
    } as usize;
    (0..usize::from(two(start)?))
        .map_while(|i| start.checked_add(2 + i * 12))
        .find(|at| two(*at) == Some(0x0112))
        .and_then(|at| two(at.checked_add(8)?))
        .filter(|n| (2..=8).contains(n))
}

/// Notes that say nothing but which way up the picture is.
fn only_turned(way: u16) -> Vec<u8> {
    let mut out = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
    out.extend_from_slice(&way.to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    out
}

fn jpeg(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(data.get(..2)?);
    let mut at = 2usize;
    let mut way = None;
    // Every step moves on by at least two bytes, so the loop ends.
    loop {
        // Between two pieces nothing stands; readers pass over what does.
        while *data.get(at)? != 0xFF {
            at += 1;
        }
        while *data.get(at + 1)? == 0xFF {
            at += 1;
        }
        let marker = data[at + 1];
        if marker == 0 {
            at += 2;
            continue;
        }
        if marker == 0xD9 {
            // What stands behind the end is no part of the picture.
            out.extend_from_slice(&[0xFF, 0xD9]);
            return Some(out);
        }
        if matches!(marker, 0x01 | 0xD0..=0xD8) {
            out.extend_from_slice(&data[at..at + 2]);
            at += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([*data.get(at + 2)?, *data.get(at + 3)?]));
        if len < 2 {
            return None;
        }
        let next = at + 2 + len;
        let body = data.get(at + 4..next)?;
        let keep = match marker {
            // The resolution; the colours; how the colours are stored.
            0xE0 => body.starts_with(b"JFIF\0"),
            0xE2 => body.starts_with(b"ICC_PROFILE\0"),
            0xEE => body.starts_with(b"Adobe"),
            // Tables, sizes and pixels. Nobody reads the rest.
            0xC0..=0xC7 | 0xC9..=0xCF | 0xDA..=0xDF => true,
            _ => false,
        };
        // Behind what these say of the look there can be a small copy of the
        // picture, or anything.
        let told = match marker {
            0xE0 => 12,
            0xEE => 12,
            _ => body.len(),
        };
        if keep && body.len() > told {
            out.extend_from_slice(&[0xFF, marker]);
            let room = if marker == 0xE0 { 14 } else { told };
            out.extend_from_slice(&(room as u16 + 2).to_be_bytes());
            out.extend_from_slice(&body[..told]);
            // A copy of no size.
            out.extend_from_slice(&[0; 2][..room - told]);
        } else if keep {
            out.extend_from_slice(&data[at..next]);
        } else if marker == 0xE1
            && way.is_none()
            && let Some(tiff) = body.strip_prefix(b"Exif\0\0")
        {
            way = turned(tiff);
            if let Some(way) = way {
                let tiff = only_turned(way);
                out.extend_from_slice(&[0xFF, 0xE1]);
                out.extend_from_slice(&(tiff.len() as u16 + 8).to_be_bytes());
                out.extend_from_slice(b"Exif\0\0");
                out.extend_from_slice(&tiff);
            }
        }
        at = next;
        if marker == 0xDA {
            // The picture itself, up to the next marker.
            let rest = &data[at..];
            let end = rest
                .windows(2)
                .position(|w| w[0] == 0xFF && !matches!(w[1], 0 | 0xFF | 0xD0..=0xD7));
            let Some(end) = end else {
                // The end is missing; readers show what is there.
                out.extend_from_slice(rest);
                out.extend_from_slice(&[0xFF, 0xD9]);
                return Some(out);
            };
            out.extend_from_slice(&rest[..end]);
            at += end;
        }
    }
}

/// The parts of a PNG that have to do with how it looks.
const PNG_LOOK: &[&[u8; 4]] = &[
    b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"cICP",
    b"mDCV", b"cLLI", b"sBIT", b"bKGD", b"pHYs", b"sPLT", b"hIST", b"acTL", b"fcTL", b"fdAT",
];

fn png(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(data.get(..8)?);
    let mut at = 8usize;
    // Every step moves on by at least twelve bytes, so the loop ends.
    loop {
        let len: [u8; 4] = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        let len = u32::from_be_bytes(len) as usize;
        let next = at.checked_add(12)?.checked_add(len)?;
        let chunk = data.get(at..next)?;
        let kind: &[u8; 4] = chunk[4..8].try_into().ok()?;
        if PNG_LOOK.contains(&kind) {
            out.extend_from_slice(chunk);
        } else if kind == b"eXIf"
            && let Some(way) = turned(&chunk[8..8 + len])
        {
            let mut tagged = b"eXIf".to_vec();
            tagged.extend_from_slice(&only_turned(way));
            out.extend_from_slice(&(tagged.len() as u32 - 4).to_be_bytes());
            out.extend_from_slice(&tagged);
            out.extend_from_slice(&crate::zip::crc32(&tagged).to_be_bytes());
        }
        if kind == b"IEND" {
            return Some(out);
        }
        at = next;
    }
}

fn gif(data: &[u8]) -> Option<Vec<u8>> {
    let table = |flags: u8| {
        if flags & 0x80 == 0 {
            0
        } else {
            3usize << ((flags & 7) + 1)
        }
    };
    // Where a row of blocks ends that each say how long they are.
    let blocks = |mut at: usize| -> Option<usize> {
        loop {
            let len = usize::from(*data.get(at)?);
            at += 1 + len;
            if len == 0 {
                return Some(at);
            }
        }
    };
    let mut at = 13 + table(*data.get(10)?);
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(data.get(..at)?);
    // Every step moves on, so the loop ends.
    loop {
        let (next, keep) = match *data.get(at)? {
            0x3B => {
                out.push(0x3B);
                return Some(out);
            }
            0x2C => (blocks(at + 11 + table(*data.get(at + 9)?))?, true),
            0x21 => {
                let label = *data.get(at + 1)?;
                let name = data.get(at + 3..at + 14);
                let repeats = matches!(name, Some(b"NETSCAPE2.0" | b"ANIMEXTS1.0"));
                let next = blocks(at + 2)?;
                // How long it is shown; how often it is played, and what
                // was said of the memory for it. Other blocks are notes.
                let mut part = data.get(at..at + 2)?.to_vec();
                let mut block = at + 2;
                while block + 1 < next {
                    let one = data.get(block..block + 1 + usize::from(data[block]))?;
                    let first = block == at + 2;
                    let known = match (label, one) {
                        (0xF9, [4, ..]) => first,
                        (0xFF, [11, ..]) => first && repeats,
                        (0xFF, [3, 1, ..] | [5, 2, ..]) => !first && repeats,
                        _ => false,
                    };
                    if known {
                        part.extend_from_slice(one);
                    }
                    block += one.len();
                }
                if part.len() > 2 {
                    out.extend_from_slice(&part);
                    out.push(0);
                }
                at = next;
                continue;
            }
            // Some programs fill up with zeros.
            0 => {
                at += 1;
                continue;
            }
            // Readers take anything else for the end.
            _ => {
                out.push(0x3B);
                return Some(out);
            }
        };
        if keep {
            out.extend_from_slice(data.get(at..next)?);
        }
        at = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture::{Format, probe, solid_png};

    fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![0xFF, marker];
        out.extend_from_slice(&(body.len() as u16 + 2).to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    /// Notes as a camera writes them, with the low byte first.
    fn camera(way: u8) -> Vec<u8> {
        let mut out = b"Exif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
        out.extend_from_slice(b"\x0F\x01\x02\0\x04\0\0\0CAM\0");
        out.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0, way, 0, 0, 0]);
        out.extend_from_slice(b"GPS 52.5200 N");
        out
    }

    fn photo(way: u8) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8];
        out.extend(segment(0xE0, b"JFIF\0\x01\x02\x01\x01\x2C\x01\x2C\0\0"));
        out.extend(segment(0xE1, &camera(way)));
        out.extend(segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0GPS again"));
        out.extend(segment(0xE2, b"ICC_PROFILE\0\x01\x01colours"));
        out.extend(segment(0xED, b"Photoshop 3.0\0GPS town"));
        out.extend(segment(0xFE, b"GPS in words"));
        out.extend(segment(0xC0, &[8, 0, 4, 0, 4, 1, 1, 0x11, 0]));
        out.extend(segment(0xDA, &[1, 1, 0, 0, 63, 0]));
        out.extend_from_slice(&[1, 0xFF, 0, 2, 0xFF, 0xD0, 3, 0xFF, 0xD9]);
        out.extend_from_slice(b"GPS behind the end");
        out
    }

    fn has(data: &[u8], what: &[u8]) -> bool {
        data.windows(what.len()).any(|w| w == what)
    }

    #[test]
    fn a_photo_loses_its_place_and_keeps_its_look() {
        for way in [1, 6] {
            let clean = without_notes(&photo(way)).unwrap();
            assert!(!has(&clean, b"GPS") && !has(&clean, b"CAM"));
            assert!(has(&clean, b"ICC_PROFILE\0\x01\x01colours"));
            assert!(clean.ends_with(&[1, 0xFF, 0, 2, 0xFF, 0xD0, 3, 0xFF, 0xD9]));
            let info = probe(&clean, 100).unwrap();
            assert_eq!(
                (info.format, info.dpi),
                (Format::Jpeg, Some((300.0, 300.0)))
            );
            // Which way up it is stays, and that is all that stays.
            let at = clean.windows(6).position(|w| w == b"Exif\0\0");
            let kept = at.and_then(|at| turned(&clean[at + 6..]));
            assert_eq!(kept, (way == 6).then_some(6));
            assert!(without_notes(&clean).is_none());
        }
    }

    #[test]
    fn a_png_and_a_gif_lose_their_words() {
        let plain = solid_png(2, 2, [1, 2, 3, 255]);
        assert!(without_notes(&plain).is_none());
        let mut noted = plain[..33].to_vec();
        for (kind, body) in [(b"tEXt", &b"Author\0GPS"[..]), (b"eXIf", &camera(3)[6..])] {
            noted.extend_from_slice(&(body.len() as u32).to_be_bytes());
            noted.extend_from_slice(kind);
            noted.extend_from_slice(body);
            noted.extend_from_slice(&[0; 4]);
        }
        noted.extend_from_slice(&plain[33..]);
        noted.extend_from_slice(b"GPS");
        let clean = without_notes(&noted).unwrap();
        assert!(!has(&clean, b"GPS") && has(&clean, b"eXIf"));
        assert!(probe(&clean, 100).is_ok());

        let mut gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xFF\xFF\xFF".to_vec();
        let start = gif.len();
        gif.extend_from_slice(b"\x21\xFE\x03GPS\0\x21\xFF\x0BXMP DataXMP\x03GPS\0");
        let image = b"\x21\xF9\x04\0\0\0\0\0\x2C\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
        gif.extend_from_slice(image);
        let clean = without_notes(&gif).unwrap();
        assert_eq!(&clean[start..], image);
    }

    #[test]
    fn an_svg_loses_its_words_and_keeps_its_look() {
        let mut photo = String::from("data:image/jpeg;base64,");
        photo.push_str(&crate::lock::base64(&self::photo(6)));
        let sheet = "<style>.a:nth-child(2){fill:red}</style>";
        for style in ["", sheet] {
            let noted = format!(
                r##"<?xml version="1.0"?><!-- GPS --><svg xmlns="http://www.w3.org/2000/svg"
 xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape"
 xmlns:sodipodi="http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd"
 xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" sodipodi:docname="GPS" viewBox="0 0 4 4"
 aria-label="GPS" data-name="GPS"><title>GPS</title><desc>GPS</desc>{style}<sodipodi:namedview inkscape:x="GPS"/>
<metadata>GPS<rdf:RDF><rdf:li>GPS</rdf:li></rdf:RDF><g id="q"><title>GPS</title></g></metadata>
<rect class="a" width="2" height="2" inkscape:label="GPS"/><!-- GPS --><text x="1">a &amp; &lt;b&gt; "c"</text>
<image width="1" height="1" xlink:href="{photo}"/><use href="#q"/></svg>"##
            );
            assert!(probe(noted.as_bytes(), 100).is_ok());
            let clean = without_notes(noted.as_bytes()).unwrap();
            let text = String::from_utf8(clean.clone()).unwrap();
            for gone in ["GPS", "inkscape", "sodipodi", "rdf"] {
                assert!(!text.contains(gone), "{gone}: {text}");
            }
            for kept in [
                r#"<rect class="a" width="2" height="2"/>"#,
                r#"a &amp; &lt;b&gt; "c"</text>"#,
                r#"<g id="q">"#,
                r##"<use href="#q"/>"##,
                style,
            ] {
                assert!(text.contains(kept), "{kept}: {text}");
            }
            // With a style sheet every element keeps its number.
            let count = |t: &str| {
                xml::parse(t, XmlLimits::default())
                    .unwrap()
                    .elements()
                    .count()
            };
            assert_eq!(count(&text) == count(&noted), !style.is_empty());
            let at = text.find("base64,").unwrap() + 7;
            let end = at + text[at..].find('"').unwrap();
            let inner = crate::picture::base64(&text[at..end]).unwrap();
            assert_eq!(Some(inner), without_notes(&self::photo(6)));
            assert!(probe(&clean, 100).is_ok());
            assert!(without_notes(&clean).is_none(), "{text}");
        }
        // Nothing to take out: not a byte is another.
        let plain = b"<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'><g></g></svg>";
        assert!(without_notes(plain).is_none());
        // With prefixes, and a sheet that asks for attributes.
        let odd = br#"<s:svg xmlns:s="http://www.w3.org/2000/svg" width="4" height="4"><s:style>[data-a]{fill:red}</s:style><s:title>GPS</s:title><s:g data-a="1"/></s:svg>"#;
        let clean = without_notes(odd).unwrap();
        assert!(!has(&clean, b"GPS") && has(&clean, b"data-a=\"1\""));
        assert!(probe(&clean, 100).is_ok() && without_notes(&clean).is_none());
    }

    #[test]
    fn notes_do_not_hide_behind_small_faults() {
        let whole = photo(1);
        // The end is missing, but a small copy in the notes has one.
        let end = whole.windows(2).rposition(|w| w == [0xFF, 0xD9]).unwrap();
        let mut cut = vec![0xFF, 0xD8];
        cut.extend(segment(0xE1, b"Exif\0\0GPS\xFF\xD9"));
        cut.extend_from_slice(&whole[2..end]);
        // A stray byte between two pieces.
        let mut stray = whole.clone();
        let scan = stray.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
        stray.insert(scan, 0);
        // A small copy and words behind what is kept.
        let mut more = vec![0xFF, 0xD8];
        more.extend(segment(0xE0, b"JFIF\0\x01\x02\x01\0\x48\0\x48\x01\x01GPS"));
        more.extend(segment(0xEE, b"Adobe\0\x64\0\0\0\0\x01GPS"));
        more.extend_from_slice(&whole[2..]);
        for (name, data) in [("cut", cut), ("stray", stray), ("more", more)] {
            assert!(probe(&data, 100).is_ok(), "{name}");
            let clean = without_notes(&data).unwrap();
            assert!(!has(&clean, b"GPS"), "{name}");
            assert!(clean.ends_with(&[0xFF, 0xD9]), "{name}");
            assert!(
                probe(&clean, 100).is_ok() && without_notes(&clean).is_none(),
                "{name}"
            );
        }
        let gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xFF\xFF\xFF\x21\xFE\x03GPS\0\x2C\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0\0\0;";
        assert!(probe(gif, 100).is_ok());
        assert!(!has(&without_notes(gif).unwrap(), b"GPS"));
        // What cannot be walked through at all is refused.
        let mut torn = photo(1);
        torn[4..6].copy_from_slice(&[0xFF, 0xFF]);
        assert!(probe(&torn, 100).is_err());
    }

    #[test]
    fn remarks_in_style_sheets_go() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><style><![CDATA[/* GPS */ .a{fill:red}/*GPS]]>GPS*/.b::after{content:"/*kept*/"} .c{fill:url(#a/*kept)} </style><rect style="/*GPS*/fill:blue" stroke="/*GPS*/red" class="a"/><style>/*GPS<title>x</title>GPS*/.a/*GPS*/.c{x:y}</style></svg>"##;
        let clean = String::from_utf8(without_notes(svg.as_bytes()).unwrap()).unwrap();
        assert!(!clean.contains("GPS"), "{clean}");
        for kept in [
            ".a{fill:red}",
            "\"/*kept*/\"",
            "url(#a/*kept)",
            "style=\"/**/fill:blue\"",
        ] {
            assert!(clean.contains(kept), "{kept}: {clean}");
        }
        assert!(without_notes(clean.as_bytes()).is_none());
    }

    #[test]
    fn what_is_no_style_stays_as_written() {
        let svg = |sheet: &str, rest: &str| {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="4"><desc>GPS</desc><style>{sheet}</style>{rest}</svg>"##
            );
            let clean = String::from_utf8(without_notes(svg.as_bytes()).unwrap()).unwrap();
            assert!(!clean.contains("GPS"), "{clean}");
            assert!(without_notes(clean.as_bytes()).is_none(), "{clean}");
            clean
        };
        let names =
            r##"<g requiredExtensions="http://w/*a http://z/*b" xmlns:q="http://x/*c*/y"/>"##;
        let clean = svg("", names);
        assert!(clean.contains("http://w/*a http://z/*b"), "{clean}");
        assert!(clean.contains("http://x/*c*/y"), "{clean}");
        // A selector asks for the value.
        let clean = svg(
            r#"[stroke="/*k*/red"]{x:y}"#,
            r#"<rect stroke="/*k*/red" width="1" height="1"/>"#,
        );
        assert_eq!(clean.matches("/*k*/red").count(), 2, "{clean}");
        // Something is drawn that stands in a style sheet.
        let clean = svg(
            r#".a{x:y}/*GPS<g id="g"><rect width="1" height="1"/></g>GPS*/.b{x:y}"#,
            r##"<use xlink:href="#g"/>"##,
        );
        assert!(clean.contains(r#".b{x:y}<g id="g">"#), "{clean}");
    }

    #[test]
    fn parts_nobody_knows_go() {
        let mut odd = vec![0xFF, 0xD8];
        for marker in [0x02, 0xC8, 0xF0] {
            odd.extend(segment(marker, b"GPS"));
        }
        odd.extend_from_slice(b"\xFF\0GPS");
        odd.extend_from_slice(&photo(1)[2..]);
        assert!(!has(&without_notes(&odd).unwrap(), b"GPS"));
        let whole = solid_png(2, 2, [1, 2, 3, 255]);
        let mut png = whole[..33].to_vec();
        png.extend_from_slice(b"\0\0\0\x03QqQqGPS\0\0\0\0");
        png.extend_from_slice(&whole[33..]);
        assert_eq!(without_notes(&png).unwrap(), whole);
        let gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xFF\xFF\xFF\x21\xFF\x0BNETSCAPE2.0\x03\x01\0\0\x03GPS\0\x21\xF9\x04\0\0\0\0\x03GPS\0\x2C\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
        let clean = without_notes(gif).unwrap();
        assert!(
            !has(&clean, b"GPS") && has(&clean, b"NETSCAPE2.0\x03\x01\0\0\0\x21\xF9\x04\0\0\0\0\0")
        );
        assert!(without_notes(&clean).is_none());
    }

    #[test]
    fn lines_that_end_as_on_windows_stay_lines() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\"\r\nheight=\"4\"><title>x</title><text style=\"a\r\nb\">c\r\nd</text></svg>";
        let clean = String::from_utf8(without_notes(svg.as_bytes()).unwrap()).unwrap();
        assert!(clean.contains("style=\"a b\">c\nd</text>"), "{clean}");
    }

    #[test]
    fn a_style_sheet_still_finds_what_it_names() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:b="https://boxy-svg.com" width="4" height="4"><style>.n + rect{fill:red}</style><title class="n" id="t">GPS</title><rect/><switch><b:a>GPS</b:a><g/></switch></svg>"#;
        let clean = String::from_utf8(without_notes(svg).unwrap()).unwrap();
        assert!(
            clean.contains(r#"<title class="n" id="t"/><rect/><switch><g/></switch>"#),
            "{clean}"
        );
        assert!(without_notes(clean.as_bytes()).is_none());
    }

    #[test]
    fn damaged_pictures_stay_as_they_are() {
        for whole in [
            photo(6),
            solid_png(3, 3, [0; 4]),
            b"GIF89a\x01\0\x01\0\x80\0\0".to_vec(),
            b"<svg xmlns='http://www.w3.org/2000/svg'><title>a</title></svg>".to_vec(),
        ] {
            for end in 0..whole.len() {
                // None of these may stop the program.
                let _ = without_notes(&whole[..end]);
                let mut bent = whole.clone();
                bent[end] ^= 0xFF;
                let _ = without_notes(&bent);
            }
        }
        assert!(turned(b"MM\0*\xFF\xFF\xFF\xFF").is_none());
    }
}
