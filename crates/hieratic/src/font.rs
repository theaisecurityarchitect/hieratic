//! Fonts that travel inside the document.
//!
//! A font that is not installed where a document is opened is replaced by
//! another one, and the lines break elsewhere. Word can carry fonts along: as
//! parts of the file, each scrambled with a key that stands beside it. Here
//! a font is read as far as it has to be for that: its names, its looks and
//! what its maker allows.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::decode::{Cx, Decode, Defs, shorten};
use crate::xml::{Element, Node};

/// The most fonts a document may bring along.
pub const MAX_FONTS: usize = 32;
/// The most tables of one font.
const MAX_TABLES: usize = 64;
/// The most names in the table of names that are looked at.
const MAX_NAMES: usize = 4096;
/// The places of the four faces in the table of fonts, with whether each is
/// bold and italic, in the order the format wants.
pub(crate) const SLOTS: [(&str, bool, bool); 4] = [
    ("w:embedRegular", false, false),
    ("w:embedBold", true, false),
    ("w:embedItalic", false, true),
    ("w:embedBoldItalic", true, true),
];
/// The longest name of a family that Word finds again.
const MAX_NAME: usize = 31;

/// A font that goes into the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Font {
    /// The name of the family, as Word shows it.
    pub family: String,
    /// Whether it is the bold face of the family.
    pub bold: bool,
    /// Whether it is the italic face of the family.
    pub italic: bool,
    /// Ten numbers that describe the look.
    panose: [u8; 10],
    /// The ranges of characters and the code pages it covers.
    covers: [u32; 6],
    /// Whether all signs are equally wide.
    fixed: bool,
    /// The name the maker gave the family, if it was too long for Word.
    pub long: Option<String>,
    data: Arc<[u8]>,
}

/// What is wrong with a font, and what to do about it.
pub type Fault = (String, &'static str);

/// Big-endian numbers, with every access checked.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn part(&self, at: usize, len: usize) -> Option<&'a [u8]> {
        self.0.get(at..at.checked_add(len)?)
    }

    fn u16(&self, at: usize) -> Option<u16> {
        Some(u16::from_be_bytes(self.part(at, 2)?.try_into().ok()?))
    }

    fn u32(&self, at: usize) -> Option<u32> {
        Some(u32::from_be_bytes(self.part(at, 4)?.try_into().ok()?))
    }
}

const DAMAGED: &str = "hand over a whole font file (TrueType, .ttf)";

impl Font {
    /// Reads all fonts of a file, whatever its kind: those of a collection,
    /// the plain and the bold weight of a variable font, and fonts for web
    /// pages or with PostScript outlines in the form Word takes.
    pub fn read_all(data: &[u8]) -> Result<Vec<Self>, Fault> {
        let names = |table: &[u8]| family(&Bytes(table));
        let mut out: Vec<Self> = Vec::new();
        for face in crate::reshape::faces(data, names)? {
            let mut font = Self::read(&face)?;
            if font.family.encode_utf16().count() > MAX_NAME {
                // Word does not find such a name again, so the font goes by
                // a shorter one in the document.
                let short = short_name(&font.family);
                let word = match (font.bold, font.italic) {
                    (false, false) => "Regular",
                    (true, false) => "Bold",
                    (false, true) => "Italic",
                    (true, true) => "Bold Italic",
                };
                let data = crate::reshape::renamed(&font.data, &short, word).ok_or_else(|| {
                    (
                        "the font is damaged: its names cannot be read".into(),
                        DAMAGED,
                    )
                })?;
                font.long = Some(std::mem::replace(&mut font.family, short));
                font.data = data.into();
            }
            let twin = |f: &Self| {
                same(&f.family, &font.family) && (f.bold, f.italic) == (font.bold, font.italic)
            };
            // Of several weights of one family in a collection, such as
            // light and regular, the first one counts that Word would show.
            if !out.iter().any(twin) {
                out.push(font);
            }
        }
        Ok(out)
    }

    /// Reads a plain font and checks that it can and may be put into a
    /// document.
    pub fn read(data: &[u8]) -> Result<Self, Fault> {
        let fault = |message: &str, hint| Err((message.to_owned(), hint));
        let broken = |what: &str| (format!("the font is damaged: {what}"), DAMAGED);
        match data.get(..4) {
            Some([0, 1, 0, 0] | b"true") => {}
            Some(b"OTTO") => {
                return fault("the font is damaged: its tables cannot be read", DAMAGED);
            }
            Some(b"ttcf") => {
                return fault(
                    "this is a collection of several fonts",
                    "hand over the fonts one by one, as .ttf",
                );
            }
            Some(b"wOFF" | b"wOF2") => {
                return fault(
                    "this is a font for web pages",
                    "take the version for computers (.ttf)",
                );
            }
            _ => return fault("this is not a font", DAMAGED),
        }
        let all = Bytes(data);
        let count = usize::from(all.u16(4).ok_or_else(|| broken("it ends too soon"))?);
        if count == 0 || count > MAX_TABLES {
            return Err(broken("it has no sensible number of tables"));
        }
        let mut tables: Vec<([u8; 4], &[u8])> = Vec::with_capacity(count);
        let mut end = 12 + count * 16;
        for i in 0..count {
            let at = 12 + i * 16;
            let entry = all.part(at, 16).ok_or_else(|| broken("it ends too soon"))?;
            let tag = [entry[0], entry[1], entry[2], entry[3]];
            if tables.iter().any(|(t, _)| *t == tag) {
                return Err(broken("it has a table twice"));
            }
            let place = all
                .u32(at + 8)
                .zip(all.u32(at + 12))
                .and_then(|(o, l)| Some((usize::try_from(o).ok()?, usize::try_from(l).ok()?)));
            let table = place.and_then(|(offset, len)| {
                end = end.max(offset.checked_add(len)?);
                all.part(offset, len)
            });
            tables.push((tag, table.ok_or_else(|| broken("a table is cut off"))?));
        }
        let table = |tag: &[u8; 4]| {
            let found = tables.iter().find(|(t, _)| t == tag);
            found.map(|(_, data)| Bytes(data)).ok_or_else(|| {
                let tag = String::from_utf8_lossy(tag).into_owned();
                broken(&format!("the table \"{}\" is missing", tag.trim()))
            })
        };
        if tables.iter().any(|(t, _)| t == b"fvar") {
            return fault(
                "this is a variable font, of which Word shows only one weight",
                "take the files for single weights (often in a folder \"static\")",
            );
        }
        for needed in [
            b"cmap", b"glyf", b"loca", b"hhea", b"hmtx", b"maxp", b"post",
        ] {
            table(needed)?;
        }
        let head = table(b"head")?;
        if head.u32(12) != Some(0x5F0F_3CF5) {
            return Err(broken("its head is not one"));
        }
        let mac = head.u16(44).ok_or_else(|| broken("its head is cut off"))?;

        let os2 = table(b"OS/2")?;
        let short = || broken("the table \"OS/2\" is cut off");
        allowed(os2.u16(8).ok_or_else(short)?)?;
        let look = os2.u16(62).ok_or_else(short)?;
        let mut panose = [0; 10];
        panose.copy_from_slice(os2.part(32, 10).ok_or_else(short)?);
        let mut covers = [0; 6];
        for (i, at) in [42, 46, 50, 54].into_iter().enumerate() {
            covers[i] = os2.u32(at).ok_or_else(short)?;
        }
        // The code pages came with version 1 of the table.
        if os2.u16(0) >= Some(1) {
            covers[4] = os2.u32(78).ok_or_else(short)?;
            covers[5] = os2.u32(82).ok_or_else(short)?;
        }

        let family = family(&table(b"name")?)
            .ok_or_else(|| broken("it does not say the name of its family"))?;
        Ok(Self {
            family,
            bold: look & 0x20 != 0 || mac & 1 != 0,
            italic: look & 1 != 0 || mac & 2 != 0,
            panose,
            covers,
            fixed: table(b"post")?.u32(12).is_some_and(|f| f != 0),
            long: None,
            // What stands behind the last table is no part of the font.
            data: data[..end.min(data.len())].into(),
        })
    }

    /// The same font under the name and in the place a file gives it.
    pub(crate) fn placed(&self, family: &str, bold: bool, italic: bool) -> Self {
        Self {
            family: family.to_owned(),
            bold,
            italic,
            ..self.clone()
        }
    }

    /// The word for the face within its family.
    pub fn face(&self) -> &'static str {
        match (self.bold, self.italic) {
            (false, false) => "regular",
            (true, false) => "bold",
            (false, true) => "italic",
            (true, true) => "bold italic",
        }
    }

    /// The key the font is scrambled with. The same font has the same key,
    /// so that the same document gives the same file.
    fn key(&self) -> [u8; 16] {
        crate::lock::salt(&self.data)
    }

    /// The key as it is written beside the font.
    fn guid(&self) -> String {
        let hex: String = self.key().iter().map(|b| format!("{b:02X}")).collect();
        format!(
            "{{{}-{}-{}-{}-{}}}",
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..]
        )
    }

    /// The font as it stands in the file.
    pub(crate) fn scrambled(&self) -> Vec<u8> {
        let mut data = self.data.to_vec();
        scramble(&mut data, self.key());
        data
    }

    /// Reads a font that stands in a file beside this key.
    pub(crate) fn unscramble(data: &[u8], guid: &str) -> Option<Self> {
        let hex: String = guid
            .chars()
            .filter(|c| !matches!(c, '{' | '}' | '-'))
            .collect();
        if hex.len() != 32 || !hex.is_ascii() {
            return None;
        }
        let mut key = [0; 16];
        for (i, byte) in key.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
        }
        let mut data = data.to_vec();
        scramble(&mut data, key);
        Self::read(&data).ok()
    }
}

/// A name Word finds again for one that is too long: as many of its words as
/// fit, with a number made from all of it so that two stay apart.
fn short_name(name: &str) -> String {
    let sum = name
        .encode_utf16()
        .fold(0u32, |n, c| n.wrapping_mul(31).wrapping_add(c.into()));
    let tail = format!(" {:04X}", sum & 0xFFFF);
    let mut out = String::new();
    for c in name.chars() {
        if out.encode_utf16().count() + c.len_utf16() + tail.len() > MAX_NAME {
            break;
        }
        out.push(c);
    }
    if let Some(at) = out.rfind(' ').filter(|at| *at > 12) {
        out.truncate(at);
    }
    out.trim_end().to_owned() + &tail
}

/// The first 32 bytes are mixed with the key, read from its end. Twice gives
/// the font back.
fn scramble(data: &mut [u8], key: [u8; 16]) {
    for (byte, key) in data.iter_mut().take(32).zip(key.iter().rev().cycle()) {
        *byte ^= key;
    }
}

/// Whether the maker of a font lets it stand in documents that are worked on.
fn allowed(rights: u16) -> Result<(), Fault> {
    // With several of these the freest one counts.
    if rights & 0x000F != 0 && rights & 0x0008 == 0 {
        let message = if rights & 0x0004 != 0 {
            "the maker of this font allows it only in documents that are not changed any more"
        } else {
            "the maker of this font does not allow it in documents"
        };
        return Err((
            message.to_owned(),
            "take a font whose licence allows embedding, or name the font only and leave it to the reader to have it",
        ));
    }
    if rights & 0x0200 != 0 {
        return Err((
            "the maker of this font allows only pictures of its letters in documents".to_owned(),
            "take a font whose licence allows embedding",
        ));
    }
    Ok(())
}

/// The name of the family: the one that programs like Word go by, which tells
/// four faces apart.
fn family(names: &Bytes) -> Option<String> {
    let count = usize::from(names.u16(2)?);
    let store = usize::from(names.u16(4)?);
    let mut best: Option<(u8, String)> = None;
    for i in 0..count.min(MAX_NAMES) {
        let at = 6 + i * 12;
        let (Some(platform), Some(encoding), Some(language), Some(kind)) = (
            names.u16(at),
            names.u16(at + 2),
            names.u16(at + 4),
            names.u16(at + 6),
        ) else {
            break;
        };
        if kind != 1 {
            continue;
        }
        let rank = match (platform, encoding, language) {
            // Fonts of signs name themselves with encoding 0.
            (3, 0 | 1 | 10, 0x0409) => 4,
            (3, 0 | 1 | 10, _) => 3,
            (0, _, _) => 2,
            (1, 0, 0) => 1,
            _ => continue,
        };
        if best.as_ref().is_some_and(|(r, _)| *r >= rank) {
            continue;
        }
        let place = names.u16(at + 8).zip(names.u16(at + 10));
        let Some(raw) = place.and_then(|(len, offset)| {
            // A name this long is none, and many entries can point at it.
            let len = usize::from(len).min(512);
            names.part(store.checked_add(usize::from(offset))?, len)
        }) else {
            continue;
        };
        let text = if platform != 1 {
            let units = raw.as_chunks().0.iter().map(|b| u16::from_be_bytes(*b));
            char::decode_utf16(units)
                .collect::<Result<String, _>>()
                .ok()
        } else {
            let plain = raw.is_ascii().then(|| raw.to_vec());
            plain.and_then(|raw| String::from_utf8(raw).ok())
        };
        let Some(text) = text.map(|t| t.trim().to_owned()) else {
            continue;
        };
        let clean = text
            .chars()
            .all(|c| !c.is_control() && crate::xml::is_xml_char(c) && !crate::decode::steers(c));
        if !text.is_empty() && clean {
            best = Some((rank, text));
        }
    }
    best.map(|(_, name)| name)
}

/// The fonts a document brings along, by the names of their files.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fonts(pub Vec<Arc<Font>>);

impl Decode for Fonts {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Array(files) = v else {
            cx.expected("a list of font files that were handed over", v);
            return None;
        };
        if files.len() > MAX_FONTS {
            cx.error(
                format!("a document brings along at most {MAX_FONTS} fonts"),
                Some("leave out the faces the text does not use".into()),
            );
            return None;
        }
        let mut fonts: Vec<Arc<Font>> = Vec::new();
        for (i, file) in files.iter().enumerate() {
            cx.index(i, |cx| {
                let Value::String(name) = file else {
                    cx.expected("the name of a font file that was handed over", file);
                    return;
                };
                let Some(data) = cx.pictures.files.get(name).cloned() else {
                    cx.error(
                        format!("no file named \"{}\" was handed over", shorten(name)),
                        Some("hand the font over under this name: --file on the command line, Files in the library; to use a font that is installed write its name as \"font\"".into()),
                    );
                    return;
                };
                let found = match Font::read_all(&data) {
                    Ok(found) => found,
                    Err((message, hint)) => {
                        cx.error(message, Some(hint.into()));
                        return;
                    }
                };
                let mut families: Vec<String> = Vec::new();
                for font in found {
                    let twin = |f: &Arc<Font>| {
                        same(&f.family, &font.family)
                            && (f.bold, f.italic) == (font.bold, font.italic)
                    };
                    if fonts.iter().any(twin) {
                        cx.error(
                            format!("\"{}\" {} is there already", font.family, font.face()),
                            Some("a family has one font for each of regular, bold, italic and bold italic".into()),
                        );
                        return;
                    }
                    let name = font.long.as_ref().unwrap_or(&font.family);
                    if !families.iter().any(|f| same(f, name)) {
                        families.push(name.clone());
                    }
                    fonts.push(Arc::new(font));
                }
                cx.brought_fonts.push((cx.pointer(), families));
            });
        }
        Some(Self(fonts))
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "type": "array",
            "maxItems": MAX_FONTS,
            "items": { "type": "string", "minLength": 1 }
        })
    }
}

/// Word does not tell the names of fonts apart by the case of their letters.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Puts the fonts into the table of fonts. Gives back the parts with the
/// relationships that lead to them.
pub(crate) fn embed<'a>(table: &mut Element, fonts: &[&'a Font]) -> Vec<(String, &'a Font)> {
    if fonts.is_empty() {
        return Vec::new();
    }
    table.attrs.push((
        "xmlns:r".to_owned(),
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships".to_owned(),
    ));
    let mut parts = Vec::new();
    // The order of the faces within an entry is fixed.
    for (tag, bold, italic) in SLOTS {
        for font in fonts
            .iter()
            .filter(|f| (f.bold, f.italic) == (bold, italic))
        {
            let id = format!("rId{}", parts.len() + 1);
            let entry = entry(table, font);
            entry.children.push(Node::Element(element(
                tag,
                &[("r:id", &id), ("w:fontKey", &font.guid())],
            )));
            parts.push((format!("fonts/font{}.odttf", parts.len() + 1), *font));
        }
    }
    parts
}

fn element(name: &str, attrs: &[(&str, &str)]) -> Element {
    Element {
        name: name.to_owned(),
        attrs: attrs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        children: Vec::new(),
    }
}

/// The entry of a family in the table of fonts, with what is known of it.
fn entry<'a>(table: &'a mut Element, font: &Font) -> &'a mut Element {
    let is = |n: &Node| {
        matches!(n, Node::Element(e) if e.name == "w:font"
            && e.attr("w:name").is_some_and(|name| same(name, &font.family)))
    };
    let place = match table.children.iter().position(is) {
        Some(place) => place,
        None => {
            let new = element("w:font", &[("w:name", &font.family)]);
            table.children.push(Node::Element(new));
            table.children.len() - 1
        }
    };
    let Some(Node::Element(entry)) = table.children.get_mut(place) else {
        unreachable!("the entry was found or added above");
    };
    if entry.children.is_empty() {
        let panose: String = font.panose.iter().map(|b| format!("{b:02X}")).collect();
        let covers = font.covers.map(|c| format!("{c:08X}"));
        let names = ["w:usb0", "w:usb1", "w:usb2", "w:usb3", "w:csb0", "w:csb1"];
        let sig: Vec<(&str, &str)> = names
            .into_iter()
            .zip(covers.iter().map(String::as_str))
            .collect();
        let val = |name, v: &str| element(name, &[("w:val", v)]);
        let pitch = if font.fixed { "fixed" } else { "variable" };
        entry.children = [
            val("w:panose1", &panose),
            // A font of signs only, such as Wingdings. One that covers
            // letters as well would lose them in Word as a font of signs.
            val(
                "w:charset",
                if font.covers[4] >> 31 == 1 && font.covers[4] & 1 == 0 {
                    "02"
                } else {
                    "00"
                },
            ),
            val("w:family", "auto"),
            val("w:pitch", pitch),
            element("w:sig", &sig),
        ]
        .map(Node::Element)
        .into();
    }
    entry
}
