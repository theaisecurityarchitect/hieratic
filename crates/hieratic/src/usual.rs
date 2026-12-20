//! Brings the parts of a Word file into the one form that is read here.
//!
//! The same document can be written in many ways: in the strict form of the
//! format, with other short names for its languages, or in two bytes for
//! each letter. Everything else in this crate tells elements apart by the
//! names Word usually gives them. So a part that is written in another way
//! is written anew first, and only then looked at. What is checked is then
//! also what is passed on, and nothing can hide behind an unusual name.

use std::collections::BTreeMap;

use crate::template::PREFIXES;
use crate::xml::{self, Element, Node, XmlLimits};

/// Where the names of the strict form begin.
const STRICT: &str = "http://purl.oclc.org/ooxml/";
/// Where those of the usual form begin.
const USUAL: &str = "http://schemas.openxmlformats.org/";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// Languages with a usual short name that the checks do not go by.
const MORE: &[(&str, &str)] = &[
    (
        "c",
        "http://schemas.openxmlformats.org/drawingml/2006/chart",
    ),
    (
        "cdr",
        "http://schemas.openxmlformats.org/drawingml/2006/chartDrawing",
    ),
    (
        "dgm",
        "http://schemas.openxmlformats.org/drawingml/2006/diagram",
    ),
    (
        "dsp",
        "http://schemas.microsoft.com/office/drawing/2008/diagram",
    ),
    (
        "b",
        "http://schemas.openxmlformats.org/officeDocument/2006/bibliography",
    ),
];

/// The usual name of a language for one of the strict form.
fn usual_uri(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix(STRICT)?;
    let (family, name) = rest.split_once('/')?;
    let name = match name {
        "extendedProperties" => "extended-properties",
        "customProperties" => "custom-properties",
        other => other,
    };
    Some(format!("{USUAL}{family}/2006/{name}"))
}

/// The short name Word gives a language.
fn prefix_of(uri: &str) -> Option<&'static str> {
    PREFIXES
        .iter()
        .chain(MORE)
        .find(|(_, u)| *u == uri)
        .map(|(p, _)| *p)
}

/// The language a short name usually stands for.
fn owner_of(prefix: &str) -> Option<&'static str> {
    PREFIXES
        .iter()
        .chain(MORE)
        .find(|(p, _)| *p == prefix)
        .map(|(_, u)| *u)
}

/// Text that is stored in two bytes for each letter, as UTF-8.
fn from_utf16(data: &[u8]) -> Option<Vec<u8>> {
    let (big, rest) = match data {
        [0xFF, 0xFE, rest @ ..] => (false, rest),
        [0xFE, 0xFF, rest @ ..] => (true, rest),
        _ => return None,
    };
    if !rest.len().is_multiple_of(2) {
        return None;
    }
    let units = rest.chunks_exact(2).map(|b| {
        if big {
            u16::from_be_bytes([b[0], b[1]])
        } else {
            u16::from_le_bytes([b[0], b[1]])
        }
    });
    let text: String = char::decode_utf16(units).collect::<Result<_, _>>().ok()?;
    // The first line names the old way of storing.
    let text = match text.trim_start().strip_prefix("<?xml") {
        Some(after) => after.split_once("?>")?.1,
        None => &text,
    };
    Some(format!("{}{}", xml::DECLARATION, text.trim_start()).into_bytes())
}

/// Whether a part may have to be written anew, told from its bytes alone.
/// A part that hides this here is refused later, where it is read.
fn may_be_unusual(data: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(data) else {
        return false;
    };
    if text.contains(STRICT) {
        return true;
    }
    let of_word = text.contains("wordprocessingml/2006/main");
    for (at, _) in text.match_indices("xmlns") {
        let rest = &text[at + 5..];
        let Some((name, rest)) = rest.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            continue;
        };
        let Some(uri) = rest[1..].split(quote).next() else {
            continue;
        };
        let odd = match name.strip_prefix(':') {
            None => of_word || prefix_of(uri).is_some(),
            Some("ve") => false,
            Some(prefix) => {
                prefix_of(uri).is_some_and(|p| p != prefix)
                    || owner_of(prefix).is_some_and(|u| u != uri)
            }
        };
        if odd {
            return true;
        }
    }
    false
}

/// The languages that are in force at a place: short name and language.
type Scope = Vec<(String, String)>;

/// The language a short name stands for at a place.
fn look_up<'s>(scope: &'s Scope, prefix: &str) -> Option<&'s str> {
    if prefix == "xml" {
        return Some(XML);
    }
    scope
        .iter()
        .rev()
        .find(|(p, _)| p == prefix)
        .map(|(_, u)| u.as_str())
        .filter(|u| !u.is_empty())
}

struct Writer {
    /// What was read: the languages as the part names them.
    given: Scope,
    /// What is written.
    out: Scope,
    /// Whether the part is in the strict form.
    strict: bool,
    /// Whether nothing may stand without a short name.
    named: bool,
    /// How many short names were made up.
    made: usize,
}

impl Writer {
    /// The short name a language is written with here; declares it at
    /// `attrs` if nothing above did. Short names are kept apart: one that
    /// belongs to another language is replaced.
    fn name(&mut self, uri: &str, wish: &str, attrs: &mut Vec<(String, String)>) -> String {
        let usual = prefix_of(uri);
        let mut prefix = match usual {
            Some(p) => p.to_owned(),
            None if wish.is_empty() && self.named || owner_of(wish).is_some() => String::from("ns"),
            None => wish.to_owned(),
        };
        if uri == XML {
            return "xml".into();
        }
        if usual.is_none() && prefix == "ns" {
            if let Some((p, _)) = self
                .out
                .iter()
                .rev()
                .find(|(p, u)| u == uri && p.starts_with("ns"))
                && look_up(&self.out, p) == Some(uri)
            {
                return p.clone();
            }
            self.made += 1;
            prefix = format!("ns{}", self.made);
            while self.given.iter().any(|(p, _)| *p == prefix) {
                self.made += 1;
                prefix = format!("ns{}", self.made);
            }
        }
        if look_up(&self.out, &prefix) != Some(uri) {
            let key = if prefix.is_empty() {
                "xmlns".to_owned()
            } else {
                format!("xmlns:{prefix}")
            };
            attrs.retain(|(k, _)| *k != key);
            attrs.push((key, uri.to_owned()));
            self.out.push((prefix.clone(), uri.to_owned()));
        }
        prefix
    }

    /// Writes one element and what stands in it anew.
    fn element(&mut self, e: &Element, parent: &str) -> Result<Element, String> {
        let (given, out) = (self.given.len(), self.out.len());
        let mut attrs: Vec<(String, String)> = Vec::new();
        for (key, value) in &e.attrs {
            let prefix = match key.strip_prefix("xmlns:") {
                Some(p) => p,
                None if key == "xmlns" => "",
                None => continue,
            };
            let uri = usual_uri(value).unwrap_or_else(|| value.clone());
            // Nobody gives the name of one language to another by chance.
            if owner_of(prefix).is_some_and(|u| u != uri) && prefix_of(&uri).is_none() {
                return Err(format!("\"{prefix}\" is the name of another language"));
            }
            // Declared where it was declared before: declared at every use,
            // a long name would be written over and over.
            if !uri.is_empty() {
                self.name(&uri, prefix, &mut attrs);
            }
            self.given.push((prefix.to_owned(), uri));
        }
        let unknown = |p: &str| format!("the short name \"{p}\" stands for nothing");
        let (prefix, local) = e.name.split_once(':').unwrap_or(("", &e.name));
        let uri = match look_up(&self.given, prefix) {
            Some(uri) => uri.to_owned(),
            None if prefix.is_empty() => String::new(),
            None => return Err(unknown(prefix)),
        };
        let mut name = if uri.is_empty() {
            if look_up(&self.out, "").is_some() {
                attrs.push(("xmlns".into(), String::new()));
                self.out.push((String::new(), String::new()));
            }
            local.to_owned()
        } else {
            match self.name(&uri, prefix, &mut attrs) {
                p if p.is_empty() => local.to_owned(),
                p => format!("{p}:{local}"),
            }
        };
        // The short names that are spoken of in values have to stay known.
        for (key, value) in &e.attrs {
            if key == "xmlns" || key.starts_with("xmlns:") {
                continue;
            }
            let (prefix, local) = key.split_once(':').unwrap_or(("", key));
            let mut key = key.clone();
            let mut of = String::new();
            if !prefix.is_empty() {
                let uri = look_up(&self.given, prefix)
                    .ok_or_else(|| unknown(prefix))?
                    .to_owned();
                // An attribute without a short name is of no language, so
                // it needs one.
                let wish = if owner_of(prefix).is_some() {
                    "ns"
                } else {
                    prefix
                };
                key = format!("{}:{local}", self.name(&uri, wish, &mut attrs));
                of = uri;
            }
            let mc = of.ends_with("markup-compatibility/2006");
            let list = mc && matches!(local, "Ignorable" | "MustUnderstand" | "ProcessContent")
                || name == "mc:Choice" && key == "Requires";
            let mut value = value.clone();
            if list {
                let mut words = Vec::new();
                for word in value.split_ascii_whitespace() {
                    let (p, rest) = word.split_once(':').unwrap_or((word, ""));
                    // What was never named says nothing.
                    let Some(uri) = look_up(&self.given, p).map(str::to_owned) else {
                        continue;
                    };
                    let p = self.name(&uri, p, &mut attrs);
                    words.push(if rest.is_empty() {
                        p
                    } else {
                        format!("{p}:{rest}")
                    });
                }
                value = words.join(" ");
            } else if value.contains(STRICT) {
                value = match usual_uri(&value) {
                    Some(usual) if !value.contains(char::is_whitespace) => usual,
                    _ => spoken(&value),
                };
            }
            attrs.push((key, value));
        }
        if self.strict {
            usual_words(&mut name, &mut attrs, parent);
        }
        let mut children = Vec::with_capacity(e.children.len());
        for node in &e.children {
            children.push(match node {
                Node::Element(child) => Node::Element(self.element(child, &name)?),
                Node::Text(text) => Node::Text(text.clone()),
            });
        }
        self.given.truncate(given);
        self.out.truncate(out);
        // First what is declared, as it is usual.
        attrs.sort_by_key(|(k, _)| !(k == "xmlns" || k.starts_with("xmlns:")));
        Ok(Element {
            name,
            attrs,
            children,
        })
    }
}

/// Names of the strict form inside a longer text, such as the one that says
/// what a control is bound to.
fn spoken(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find(STRICT) {
        out.push_str(&rest[..at]);
        let end = rest[at..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || ":/.-_".contains(c)))
            .map_or(rest.len(), |n| at + n);
        let word = &rest[at..end];
        out.push_str(&usual_uri(word).unwrap_or_else(|| word.to_owned()));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// A measure with its unit, in points.
fn points(value: &str) -> Option<f64> {
    if !value.is_ascii() || value.len() < 3 {
        return None;
    }
    let (number, unit) = value.split_at(value.len() - 2);
    let each = match unit {
        "pt" => 1.0,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "pc" | "pi" => 12.0,
        _ => return None,
    };
    let number: f64 = number.parse().ok()?;
    let points = number * each;
    (points.is_finite() && points.abs() < 1e6).then_some(points)
}

/// The number in front of a percent sign.
fn percent(value: &str) -> Option<f64> {
    let n: f64 = value.strip_suffix('%')?.parse().ok()?;
    (n.is_finite() && n.abs() < 1e6).then_some(n)
}

/// Says in the words of the usual form what the strict one says otherwise.
fn usual_words(name: &mut String, attrs: &mut [(String, String)], parent: &str) {
    let side = |word: &str| match word {
        "start" => Some("left"),
        "end" => Some("right"),
        _ => None,
    };
    if let Some(local) = name.strip_prefix("w:") {
        let sides = matches!(
            parent,
            "w:tblBorders" | "w:tcBorders" | "w:tblCellMar" | "w:tcMar" | "w:tblCellMargins"
        );
        if sides && let Some(word) = side(local) {
            *name = format!("w:{word}");
        }
        let local = name[2..].to_owned();
        for (key, value) in attrs {
            let Some(attr) = key.strip_prefix("w:") else {
                continue;
            };
            if local == "charset" && attr == "characterSet" {
                let number = match value.to_ascii_lowercase().as_str() {
                    "iso-8859-1" | "windows-1252" => "00",
                    "macintosh" => "4D",
                    "shift_jis" => "80",
                    "ks_c-5601-1987" => "81",
                    "ks_c-5601-1992" | "johab" => "82",
                    "gb2312" | "gbk" => "86",
                    "big5" => "88",
                    "windows-1253" => "A1",
                    "iso-8859-9" | "windows-1254" => "A2",
                    "windows-1258" => "A3",
                    "windows-1255" => "B1",
                    "windows-1256" => "B2",
                    "windows-1257" => "BA",
                    "windows-1251" => "CC",
                    "windows-874" => "DE",
                    "windows-1250" => "EE",
                    // Whatever the font says itself.
                    _ => "01",
                };
                "w:val".clone_into(key);
                number.clone_into(value);
                continue;
            }
            if local == "ind" {
                let renamed = match attr {
                    "start" => Some("w:left"),
                    "end" => Some("w:right"),
                    "startChars" => Some("w:leftChars"),
                    "endChars" => Some("w:rightChars"),
                    _ => None,
                };
                if let Some(renamed) = renamed {
                    renamed.clone_into(key);
                }
            } else if matches!(local.as_str(), "jc" | "tab" | "lvlJc" | "ptab") {
                if let Some(word) = side(value) {
                    word.clone_into(value);
                }
            } else if local == "textDirection" {
                let usual = match value.as_str() {
                    "tb" => "lrTb",
                    "rl" => "tbRl",
                    "lr" => "btLr",
                    "tbV" => "lrTbV",
                    "rlV" => "tbRlV",
                    "lrV" => "tbLrV",
                    _ => continue,
                };
                usual.clone_into(value);
            }
            let attr = key.strip_prefix("w:").unwrap_or_default();
            if let Some(pt) = points(value) {
                // Letters are measured in halves of a point, all else in
                // twentieths.
                let halves = attr == "val"
                    && matches!(
                        local.as_str(),
                        "sz" | "szCs" | "kern" | "position" | "hps" | "hpsRaise" | "hpsBaseText"
                    );
                *value = format!("{}", (pt * if halves { 2.0 } else { 20.0 }).round());
            } else if let Some(n) = percent(value) {
                // A width of a table counts in fiftieths of a percent.
                let fiftieths = attr == "w" && !matches!(local.as_str(), "w");
                *value = format!("{}", (n * if fiftieths { 50.0 } else { 1.0 }).round());
            }
        }
    } else if ["a:", "wp:", "pic:", "wps:", "wpg:", "dgm:", "c:", "cdr:"]
        .iter()
        .any(|p| name.starts_with(p))
    {
        // Shares in drawings count in thousandths of a percent, those of
        // charts in whole ones.
        let each = if name.starts_with("c:") { 1.0 } else { 1000.0 };
        for (key, value) in attrs {
            if key.contains(':') {
                continue;
            }
            if let Some(n) = percent(value) {
                *value = format!("{}", (n * each).round());
            } else if matches!(
                key.as_str(),
                "cx" | "cy"
                    | "x"
                    | "y"
                    | "w"
                    | "h"
                    | "l"
                    | "t"
                    | "r"
                    | "b"
                    | "distT"
                    | "distB"
                    | "distL"
                    | "distR"
                    | "lIns"
                    | "tIns"
                    | "rIns"
                    | "bIns"
            ) && let Some(pt) = points(value)
            {
                *value = format!("{}", (pt * 12_700.0).round());
            }
        }
    }
}

/// Writes a part anew, if it is not written the usual way. `None` if it is,
/// or if it cannot be read.
fn rewritten(data: &[u8], limits: XmlLimits) -> Option<Vec<u8>> {
    let turned = from_utf16(data);
    let data = turned.as_deref().unwrap_or(data);
    if !may_be_unusual(data) {
        return turned;
    }
    let text = std::str::from_utf8(data).ok()?;
    let root = xml::parse_bytes(data, limits).ok()?;
    let mut writer = Writer {
        given: Vec::new(),
        out: Vec::new(),
        strict: text.contains(STRICT),
        named: text.contains("wordprocessingml"),
        made: 0,
    };
    let mut root = writer.element(&root, "").ok()?;
    // Word's own language stands at the top of its parts, where it is
    // looked for.
    root.attrs
        .retain(|(k, _)| k != "w:conformance" && k != "conformance");
    if writer.named && root.attr("xmlns:w").is_none() {
        root.attrs.insert(0, ("xmlns:w".into(), W.into()));
    }
    let mut out = String::from(xml::DECLARATION);
    root.write(&mut out);
    Some(out.into_bytes())
}

/// Brings all parts of a package into the usual form. Parts that cannot be
/// read stay as they are: whoever reads them says what is wrong.
pub(crate) fn settle(files: &mut BTreeMap<String, Vec<u8>>, limits: XmlLimits) {
    for (name, data) in files.iter_mut() {
        let lower = name.to_ascii_lowercase();
        let marked = data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF]);
        if !(lower.ends_with(".xml") || lower.ends_with(".rels")) && !marked {
            // Names say nothing: a part is XML if it begins like one.
            let start = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
            if start.trim_ascii_start().first() != Some(&b'<') {
                continue;
            }
        }
        if let Some(new) = rewritten(data, limits) {
            *data = new;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned(text: &str) -> Option<String> {
        rewritten(text.as_bytes(), XmlLimits::default())
            .map(|b| String::from_utf8(b).unwrap().replace(xml::DECLARATION, ""))
    }

    #[test]
    fn the_usual_way_stays_as_it_is() {
        for text in [
            format!("<w:document xmlns:w=\"{W}\"><w:p/></w:document>"),
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>"
                .into(),
        ] {
            assert_eq!(turned(&text), None, "{text}");
        }
    }

    #[test]
    fn other_short_names_are_replaced() {
        let text = format!(
            "<document xmlns=\"{W}\" xmlns:q=\"urn:other\"><x:p xmlns:x=\"{W}\" x:rsid=\"1\" q:k=\"v\"><z xmlns=\"urn:more\"/></x:p></document>"
        );
        let out = turned(&text).unwrap();
        assert!(
            out.starts_with(&format!("<w:document xmlns:w=\"{W}\"")),
            "{out}"
        );
        assert!(out.contains("w:rsid=\"1\""), "{out}");
        let root = xml::parse(&out, XmlLimits::default()).unwrap();
        assert!(crate::template::usual_prefixes(&root), "{out}");
        assert!(out.contains("q:k=\"v\""), "{out}");
        assert!(out.contains("<ns1:z xmlns:ns1=\"urn:more\"/>"), "{out}");
        // One name for two languages is no way of writing but a trap.
        assert_eq!(turned("<w:p xmlns:w=\"urn:other\"/>"), None);
    }

    #[test]
    fn the_strict_form_is_put_into_the_usual_words() {
        let text = "<w:document xmlns:w=\"http://purl.oclc.org/ooxml/wordprocessingml/main\" xmlns:m=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" xmlns:n=\"http://schemas.microsoft.com/office/word/2010/wordml\" m:Ignorable=\"n\" w:conformance=\"strict\">\
            <w:ind w:start=\"36pt\" w:end=\"1in\"/><w:jc w:val=\"end\"/><w:sz w:val=\"11pt\"/><w:start w:val=\"3\"/>\
            <w:tblW w:w=\"50%\" w:type=\"pct\"/><w:tcBorders><w:start w:val=\"single\"/></w:tcBorders><w:w w:val=\"90%\"/></w:document>";
        let out = turned(text).unwrap();
        for part in [
            r#"<w:ind w:left="720" w:right="1440"/>"#,
            r#"<w:jc w:val="right"/>"#,
            r#"<w:sz w:val="22"/>"#,
            r#"<w:start w:val="3"/>"#,
            r#"w:w="2500""#,
            r#"<w:tcBorders><w:left w:val="single"/></w:tcBorders>"#,
            r#"<w:w w:val="90"/>"#,
            r#"mc:Ignorable="w14""#,
        ] {
            assert!(out.contains(part), "{part}\n{out}");
        }
        assert!(
            !out.contains("purl") && !out.contains("conformance"),
            "{out}"
        );
    }

    #[test]
    fn two_bytes_for_each_letter_are_read() {
        let text = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><a>\u{e4}\u{1f600}</a>";
        for big in [false, true] {
            let mut data = if big {
                vec![0xFE, 0xFF]
            } else {
                vec![0xFF, 0xFE]
            };
            for unit in text.encode_utf16() {
                data.extend(if big {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                });
            }
            let out = rewritten(&data, XmlLimits::default()).unwrap();
            let root = xml::parse_bytes(&out, XmlLimits::default()).unwrap();
            assert_eq!(root.text(), "\u{e4}\u{1f600}");
        }
    }
}
