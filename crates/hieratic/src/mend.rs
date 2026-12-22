//! SVG pictures with things in them that do not draw: links, scripts,
//! movements, style sheets from elsewhere, a document type. What draws is
//! kept, the rest is taken out and told.
//!
//! Nothing here decides what is safe: the outcome is looked at by
//! [`crate::picture::probe`] like any other picture.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::picture::{SVG_ELEMENTS, SVG_NS, XLINK_NS, data_address, is_note_namespace};
use crate::xml::{self, Element, Node, XmlLimits};

/// The longest SVG with its entities written out.
const MAX_LENGTH: usize = 64 << 20;
/// How deep entities stand in each other.
const MAX_ENTITY_DEPTH: usize = 8;
/// How often entities are written out in one SVG. Those that stand for
/// nothing add no text, so the length alone does not bound the work.
const MAX_ENTITY_USES: usize = 100_000;
/// The longest name of an entity. Behind every `&` only so much is looked at.
const MAX_ENTITY_NAME: usize = 256;
/// How many letters are looked at behind all `&` together to find the names.
const MAX_ENTITY_LOOKS: usize = 4 * MAX_LENGTH;

/// The work of writing entities out: how many were, and how many letters
/// were looked at for their names.
#[derive(Default)]
struct Spent {
    uses: usize,
    looks: usize,
}

/// A mended picture and the kinds of things that were taken out.
pub(crate) type Mended = (Vec<u8>, BTreeSet<&'static str>);

/// Writes an SVG anew without what Word may not be given.
pub(crate) fn mended(data: &[u8], max_side: u32, left: &mut u64) -> Result<Mended, String> {
    let unreadable = |why: String| format!("the SVG cannot be read: {why}");
    let text = decoded(data)?;
    let mut lost = BTreeSet::new();
    let text = plain_start(&text, &mut lost).map_err(unreadable)?;
    let limits = XmlLimits {
        max_depth: 128,
        max_nodes: 500_000,
        max_attrs: 256,
    };
    let root = xml::parse(&text, limits).map_err(unreadable)?;
    let mut mend = Mend {
        out: String::with_capacity(text.len()),
        lost,
        max_side,
        left,
        wrong: None,
    };
    let mut scopes = Vec::new();
    if namespace_of(&root, "").is_empty() && root.name == "svg" {
        // Some programs leave out what every reader takes for granted.
        scopes.push((String::new(), SVG_NS.to_owned()));
        mend.element(&root, &mut scopes, false, true);
    } else {
        mend.element(&root, &mut scopes, false, false);
    }
    match mend.wrong {
        Some(why) => Err(why),
        None => Ok((mend.out.into_bytes(), mend.lost)),
    }
}

/// The text of the file, from the ways such files are stored.
fn decoded(data: &[u8]) -> Result<String, String> {
    let wide = |little: bool, data: &[u8]| {
        let units = data.as_chunks::<2>().0.iter().map(|b| {
            if little {
                u16::from_le_bytes(*b)
            } else {
                u16::from_be_bytes(*b)
            }
        });
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| "the SVG is damaged: its letters cannot be read".to_owned())
    };
    if let Some(rest) = data.strip_prefix(&[0xFF, 0xFE]) {
        return wide(true, rest);
    }
    if let Some(rest) = data.strip_prefix(&[0xFE, 0xFF]) {
        return wide(false, rest);
    }
    if data.starts_with(b"<\0") {
        return wide(true, data);
    }
    if data.starts_with(b"\0<") {
        return wide(false, data);
    }
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    let head = String::from_utf8_lossy(&data[..data.len().min(200)]).to_ascii_lowercase();
    let head = head.split("?>").next().unwrap_or_default();
    let western = head.starts_with("<?xml")
        && ["iso-8859-1", "latin1", "windows-1252", "iso-8859-15"]
            .iter()
            .any(|n| head.contains(n));
    match std::str::from_utf8(data) {
        Ok(text) if !western || data.is_ascii() => Ok(text.to_owned()),
        _ if western => Ok(data.iter().map(|b| western_letter(*b)).collect()),
        _ => Err("the SVG must be stored as UTF-8".into()),
    }
}

/// A letter of Windows' table for western Europe, of which the table of ISO
/// is a part as far as files use it.
fn western_letter(b: u8) -> char {
    const ABOVE: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => ABOVE[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// The text from its first element on, with the entities of its document
/// type written out.
fn plain_start(text: &str, lost: &mut BTreeSet<&'static str>) -> Result<String, String> {
    let mut rest = text.trim_start_matches('\u{FEFF}');
    let mut entities = BTreeMap::new();
    loop {
        rest = rest.trim_start();
        let after = |mark: &str, what: &str| {
            let at = rest.find(mark).ok_or(format!("{what} does not end"))?;
            Ok::<_, String>(&rest[at + mark.len()..])
        };
        if rest.starts_with("<!--") {
            rest = after("-->", "a remark")?;
        } else if rest.starts_with("<?") {
            if rest.starts_with("<?xml-stylesheet") {
                lost.insert("style sheets from elsewhere");
            }
            rest = after("?>", "an instruction")?;
        } else if rest.len() >= 9
            && rest.is_char_boundary(9)
            && rest[..9].eq_ignore_ascii_case("<!DOCTYPE")
        {
            rest = document_type(&rest[9..], &mut entities)?;
        } else {
            break;
        }
    }
    if entities.is_empty() || !rest.contains('&') {
        return Ok(rest.to_owned());
    }
    let mut out = String::with_capacity(rest.len());
    expand(rest, &entities, 0, &mut Spent::default(), &mut out)?;
    Ok(out)
}

/// Passes over a document type and keeps the entities it declares.
fn document_type<'a>(
    text: &'a str,
    entities: &mut BTreeMap<&'a str, String>,
) -> Result<&'a str, String> {
    let open = || "its document type does not end".to_owned();
    let mut rest = text;
    let mut inside = false;
    loop {
        let at = rest
            .find(['"', '\'', '[', ']', '>', '<'])
            .ok_or_else(open)?;
        let c = rest.as_bytes()[at];
        let here = &rest[at..];
        if here.starts_with("<!--") {
            rest = &here[here.find("-->").ok_or_else(open)? + 3..];
        } else if inside && here.starts_with("<!ENTITY") {
            rest = entity(&here[8..], entities).ok_or_else(open)?;
        } else if matches!(c, b'"' | b'\'') {
            let end = here[1..].find(char::from(c)).ok_or_else(open)?;
            rest = &here[end + 2..];
        } else {
            match c {
                b'[' => inside = true,
                b']' => inside = false,
                b'>' if !inside => return Ok(&here[1..]),
                _ => {}
            }
            rest = &here[1..];
        }
    }
}

/// Reads what stands behind `<!ENTITY`. One that lies elsewhere is not
/// kept, and whatever names it cannot be read.
fn entity<'a>(text: &'a str, entities: &mut BTreeMap<&'a str, String>) -> Option<&'a str> {
    let start = text.trim_start();
    let name = &start[..start.find(|c: char| c.is_whitespace())?];
    let rest = start[name.len()..].trim_start();
    if let Some(quote @ ('"' | '\'')) = rest.chars().next() {
        let end = rest[1..].find(quote)?;
        let value = rest[1..=end].replace('"', "&#34;").replace('\'', "&#39;");
        if entities.len() < 1000 && name.len() <= MAX_ENTITY_NAME {
            entities.entry(name).or_insert(value);
        }
        let rest = &rest[end + 2..];
        return Some(&rest[rest.find('>')? + 1..]);
    }
    let mut quote = None;
    for (at, c) in rest.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if c == '>' => return Some(&rest[at + 1..]),
            None => {}
        }
    }
    None
}

fn expand(
    text: &str,
    entities: &BTreeMap<&str, String>,
    depth: usize,
    spent: &mut Spent,
    out: &mut String,
) -> Result<(), String> {
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        // No name that is kept is longer, so the end of one is near or it
        // is none: a `&` that stands alone does not read on to the end.
        let near = &rest.as_bytes()[..rest.len().min(MAX_ENTITY_NAME + 1)];
        let end = near.iter().position(|b| *b == b';');
        spent.looks += end.map_or(near.len(), |end| end + 1);
        if spent.looks > MAX_ENTITY_LOOKS {
            return Err("its entities take too long to write out".into());
        }
        let end = end.unwrap_or(0);
        match entities.get(&rest[..end]) {
            Some(value) => {
                if depth == MAX_ENTITY_DEPTH {
                    return Err("its entities stand in each other too deeply".into());
                }
                spent.uses += 1;
                if spent.uses > MAX_ENTITY_USES {
                    return Err("its entities are used too often".into());
                }
                expand(value, entities, depth + 1, spent, out)?;
                rest = &rest[end + 1..];
            }
            None => out.push('&'),
        }
        // Entities made of entities can stand for more than fits anywhere.
        if out.len() > MAX_LENGTH {
            return Err("its entities stand for too much text".into());
        }
    }
    out.push_str(rest);
    if out.len() > MAX_LENGTH {
        return Err("its entities stand for too much text".into());
    }
    Ok(())
}

/// What an element itself says a prefix stands for.
fn namespace_of<'a>(e: &'a Element, prefix: &str) -> &'a str {
    e.attrs
        .iter()
        .find(|(k, _)| match k.strip_prefix("xmlns") {
            Some("") => prefix.is_empty(),
            Some(rest) => rest.strip_prefix(':') == Some(prefix),
            None => false,
        })
        .map_or("", |(_, v)| v)
}

/// What a prefix stands for where namespaces are in force. It is the
/// address itself and no copy: an address is as long as its file likes, and
/// it is asked for at every element and attribute.
fn resolve<'s>(scopes: &'s [(String, String)], prefix: &str) -> &'s str {
    let found = scopes.iter().rfind(|(p, _)| p == prefix);
    found.map_or("", |(_, v)| v)
}

struct Mend<'a> {
    out: String,
    lost: BTreeSet<&'static str>,
    max_side: u32,
    left: &'a mut u64,
    /// Why the picture cannot be used.
    wrong: Option<String>,
}

// The depth is bounded where the picture is read, so these may call
// themselves.
impl Mend<'_> {
    fn element(
        &mut self,
        e: &Element,
        scopes: &mut Vec<(String, String)>,
        in_text: bool,
        add_namespace: bool,
    ) {
        if self.wrong.is_some() {
            return;
        }
        let before = scopes.len();
        for (key, value) in &e.attrs {
            let prefix = match key.strip_prefix("xmlns") {
                Some("") => "",
                Some(rest) if rest.starts_with(':') => &rest[1..],
                _ => continue,
            };
            let known = scopes.iter().rfind(|(p, _)| p == prefix);
            if known.is_none_or(|(_, v)| v != value) {
                scopes.push((prefix.to_owned(), value.clone()));
            }
        }
        // What is checked later bounds the number of namespaces as well.
        if scopes.len() > 200 {
            self.wrong = Some("the SVG declares too many namespaces".into());
            return;
        }
        self.element_in(e, scopes, in_text, add_namespace);
        scopes.truncate(before);
    }

    fn element_in(
        &mut self,
        e: &Element,
        scopes: &mut Vec<(String, String)>,
        in_text: bool,
        add_namespace: bool,
    ) {
        let (prefix, name) = e.name.split_once(':').unwrap_or(("", &e.name));
        let uri = resolve(scopes, prefix);
        let note = is_note_namespace(uri);
        if uri != SVG_NS && !note {
            self.lost.insert("content that is not SVG");
            return;
        }
        let mut new_name = name;
        if !note && !SVG_ELEMENTS.contains(&name) {
            match name {
                "a" => {
                    self.lost.insert("links");
                    new_name = if in_text { "tspan" } else { "g" };
                }
                "script" | "handler" | "listener" => {
                    self.lost.insert("scripts");
                    return;
                }
                "set" | "animate" | "animateMotion" | "animateTransform" | "animateColor"
                | "mpath" | "discard" => {
                    self.lost.insert("movements");
                    return;
                }
                "font" | "font-face" | "glyph" | "missing-glyph" | "hkern" | "vkern" | "cursor"
                | "color-profile" | "solidColor" | "hatch" | "hatchpath" => {
                    self.lost
                        .insert("fonts, pointers and colour profiles of its own");
                    return;
                }
                "foreignObject" => {
                    self.lost
                        .insert("web content (foreignObject), which Word does not show");
                    return;
                }
                "flowRoot" | "flowPara" | "flowSpan" | "flowRegion" => {
                    self.lost.insert(
                        "text that flows into a shape (flowRoot), which Word does not show",
                    );
                    return;
                }
                _ => {
                    self.lost.insert("elements Word does not draw");
                    return;
                }
            }
        }
        let written = match prefix {
            "" => new_name.to_owned(),
            _ => format!("{prefix}:{new_name}"),
        };
        let _ = write!(self.out, "<{written}");
        if add_namespace {
            let _ = write!(self.out, " xmlns=\"{SVG_NS}\"");
        }
        for (key, value) in &e.attrs {
            if key == "xmlns" || key.starts_with("xmlns:") {
                // It would say that the picture is none after all.
                if !(add_namespace && key == "xmlns") {
                    let _ = write!(self.out, " {key}=\"{}\"", xml::escape(value));
                }
                continue;
            }
            let (of, local) = key.split_once(':').unwrap_or(("", key));
            let lower = local.to_ascii_lowercase();
            if of == "xml" {
                if matches!(local, "space" | "lang" | "id") {
                    let _ = write!(self.out, " {key}=\"{}\"", xml::escape(value));
                }
                continue;
            }
            let space = if of.is_empty() {
                ""
            } else {
                resolve(scopes, of)
            };
            let noted = is_note_namespace(space);
            if !(of.is_empty() || space == XLINK_NS || space == SVG_NS || noted) {
                continue;
            }
            if !note && !noted {
                if lower.starts_with("on") && lower.len() > 2 {
                    self.lost.insert("scripts");
                    continue;
                }
                let link = matches!(lower.as_str(), "href" | "src");
                if name == "a" && (link || matches!(lower.as_str(), "target" | "download" | "rel"))
                {
                    continue;
                }
                if link && matches!(name, "image" | "feImage") {
                    match self.bitmap(value) {
                        Ok(address) => {
                            let _ = write!(self.out, " {key}=\"{}\"", xml::escape(&address));
                        }
                        Err(why) => self.wrong = Some(why),
                    }
                    continue;
                }
            }
            let value = match value.contains('\\') && !note && !noted {
                true => bare(value).unwrap_or_else(|| value.clone()),
                false => value.clone(),
            };
            let _ = write!(self.out, " {key}=\"{}\"", xml::escape(&value));
        }
        self.out.push('>');
        if name == "style" && !note {
            let sheet = self.sheet(&e.text(), 0);
            self.text(&sheet);
        } else {
            let in_text = matches!(name, "text" | "tspan" | "textPath") || (in_text && name == "a");
            for child in &e.children {
                match child {
                    Node::Element(child) => self.element(child, scopes, in_text, false),
                    Node::Text(text) => self.text(text),
                }
            }
        }
        let _ = write!(self.out, "</{written}>");
    }

    fn text(&mut self, text: &str) {
        self.out.push_str(&crate::notes::escape_text(text));
    }

    /// The address of a bitmap inside the picture, in a form that is let
    /// through.
    fn bitmap(&mut self, address: &str) -> Result<String, String> {
        let trimmed = address.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return Ok(trimmed.to_owned());
        }
        let elsewhere = || {
            "the SVG shows a picture that lies elsewhere; save it with its pictures embedded"
                .to_owned()
        };
        let data = data_address(trimmed).map_err(|_| elsewhere())?;
        let data = crate::convert::shown(&data, self.max_side, self.left)
            .map_err(|e| format!("a bitmap in the SVG: {e}"))?;
        let kind = if data.starts_with(b"\x89PNG") {
            "png"
        } else if data.starts_with(&[0xFF, 0xD8]) {
            "jpeg"
        } else if data.starts_with(b"GIF8") {
            "gif"
        } else {
            return Err("a bitmap in the SVG is not PNG, JPEG, GIF, WebP or TIFF".into());
        };
        Ok(format!(
            "data:image/{kind};base64,{}",
            crate::lock::base64(&data)
        ))
    }

    /// A style sheet without rules that load something or hold only
    /// sometimes.
    fn sheet(&mut self, text: &str, depth: usize) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix("<!--").or(rest.strip_prefix("-->")) {
                rest = after;
                continue;
            }
            if rest.starts_with("/*") {
                rest = rest.find("*/").map_or("", |at| &rest[at + 2..]);
                continue;
            }
            if rest.is_empty() {
                return out;
            }
            let (head, block, after) = rule(rest);
            rest = after;
            if let Some(at_rule) = head.strip_prefix('@') {
                let name: String = at_rule
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect::<String>()
                    .to_ascii_lowercase();
                let asked = at_rule[name.len()..].trim().to_ascii_lowercase();
                match name.as_str() {
                    "media" | "layer" if depth < 8 => {
                        let holds = name == "layer"
                            || asked.split(',').any(|q| {
                                let q = q.trim();
                                let q = q.strip_prefix("only ").unwrap_or(q).trim();
                                matches!(q, "" | "all" | "screen" | "print")
                            });
                        if let (true, Some(block)) = (holds, block) {
                            let inner = self.sheet(block, depth + 1);
                            out.push_str(&inner);
                        } else if name == "media" {
                            self.lost.insert("styles for certain screens (@media)");
                        }
                    }
                    "charset" | "namespace" => {}
                    "import" => {
                        self.lost.insert("style sheets from elsewhere");
                    }
                    "font-face" => {
                        self.lost.insert(
                            "fonts of its style sheet (@font-face), which Word does not load",
                        );
                    }
                    "keyframes" | "-webkit-keyframes" | "-moz-keyframes" => {
                        self.lost.insert("movements");
                    }
                    _ => {
                        self.lost
                            .insert("rules of its style sheet that begin with \"@\"");
                    }
                }
                continue;
            }
            let Some(block) = block else {
                continue;
            };
            let whole = format!("{head}{{{block}}}");
            match bare(&whole) {
                Some(whole) if !whole.contains('@') => {
                    out.push_str(&whole);
                    out.push('\n');
                }
                _ => {
                    self.lost
                        .insert("rules of its style sheet with signs that are written out");
                }
            }
        }
    }
}

/// The first rule of a style sheet: what stands before its block, the block
/// and what follows. A rule without a block ends at a semicolon.
fn rule(text: &str) -> (&str, Option<&str>, &str) {
    let bytes = text.as_bytes();
    let (mut quote, mut depth, mut open) = (None, 0usize, None);
    let mut at = 0;
    while let Some(b) = bytes.get(at) {
        match (quote, b) {
            (_, b'\\') => at += 1,
            (Some(q), b) if q == *b || *b == b'\n' => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(*b),
            (None, b'/') if bytes.get(at + 1) == Some(&b'*') => match text[at + 2..].find("*/") {
                Some(end) => at += end + 3,
                None => return (text, None, ""),
            },
            (None, b';') if open.is_none() => return (&text[..at], None, &text[at + 1..]),
            (None, b'{') => {
                depth += 1;
                open = open.or(Some(at));
            }
            (None, b'}') => {
                depth = depth.saturating_sub(1);
                match open {
                    Some(start) if depth == 0 => {
                        return (
                            text[..start].trim_end(),
                            Some(&text[start + 1..at]),
                            &text[at + 1..],
                        );
                    }
                    // One that closes nothing.
                    None => return ("", None, &text[at + 1..]),
                    _ => {}
                }
            }
            _ => {}
        }
        at += 1;
    }
    match open {
        // What does not end holds to the end of the sheet.
        Some(start) if depth == 1 => (&text[..start], Some(&text[start + 1..]), ""),
        _ => (text, None, ""),
    }
}

/// Style text whose signs written with a backslash stand for themselves, or
/// `None` if one of them would mean something else then.
fn bare(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let digits = rest
            .bytes()
            .take(6)
            .take_while(u8::is_ascii_hexdigit)
            .count();
        let c = if digits > 0 {
            let c = char::from_u32(u32::from_str_radix(&rest[..digits], 16).ok()?)?;
            rest = &rest[digits..];
            rest = rest
                .strip_prefix([' ', '\n', '\t', '\r', '\x0C'])
                .unwrap_or(rest);
            c
        } else {
            let c = rest.chars().next()?;
            rest = &rest[c.len_utf8()..];
            c
        };
        let letter = c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
        if !(letter || (!c.is_ascii() && !c.is_whitespace() && xml::is_xml_char(c))) {
            return None;
        }
        out.push(c);
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mend(text: &str) -> (String, Vec<&'static str>) {
        let mut left = crate::convert::ALL_DOTS;
        let (data, lost) = mended(text.as_bytes(), 10_000, &mut left).unwrap();
        crate::picture::probe(&data, 10_000).unwrap();
        (String::from_utf8(data).unwrap(), lost.into_iter().collect())
    }

    const HEAD: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" viewBox=\"0 0 9 9\">";

    #[test]
    fn a_document_type_goes_and_its_entities_are_written_out() {
        let text = "<?xml version=\"1.0\" encoding=\"iso-8859-1\"?><!-- a > b --><!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\" [\n<!ENTITY ns \"http://www.w3.org/2000/svg\">\n<!ENTITY st0 \"fill:red;\">\n<!ENTITY both '&st0;stroke:blue'>\n<!ENTITY % far SYSTEM \"http://x/y>\"> ]>\n<svg xmlns=\"&ns;\" viewBox=\"0 0 9 9\"><path style=\"&both;\" d=\"M0 0\"/></svg>";
        let (out, lost) = mend(text);
        assert!(out.contains("fill:red;stroke:blue"), "{out}");
        assert!(lost.is_empty(), "{lost:?}");
        // Entities that grow without end, go round or lie elsewhere.
        let grow = format!(
            "<!DOCTYPE svg [<!ENTITY a0 \"{}\">{}]>{HEAD}<desc>&a7;</desc></svg>",
            "x".repeat(1000),
            (1..8)
                .map(|i| format!("<!ENTITY a{i} \"{}\">", format!("&a{};", i - 1).repeat(40)))
                .collect::<String>()
        );
        let around =
            format!("<!DOCTYPE svg [<!ENTITY a \"&b;\"><!ENTITY b \"&a;\">]>{HEAD}&a;</svg>");
        let far =
            format!("<!DOCTYPE svg [<!ENTITY a SYSTEM \"file:///etc/passwd\">]>{HEAD}&a;</svg>");
        for bad in [grow, around, far] {
            let mut left = 0;
            assert!(mended(bad.as_bytes(), 100, &mut left).is_err());
        }
    }

    #[test]
    fn links_become_groups_and_what_runs_goes() {
        let text = format!(
            "{HEAD}<a xlink:href=\"http://x/\" target=\"_top\"><rect onclick=\"f()\" width=\"9\" height=\"9\"><animate attributeName=\"x\"/></rect></a><text>a <a href=\"#b\"><tspan>b</tspan></a></text><script>alert(1)</script><foreignObject><p xmlns=\"http://www.w3.org/1999/xhtml\">w</p></foreignObject></svg>"
        );
        let (out, lost) = mend(&text);
        assert!(
            out.contains("<g><rect width=\"9\" height=\"9\"></rect></g>"),
            "{out}"
        );
        assert!(out.contains("<text>a <tspan><tspan>b</tspan></tspan></text>"));
        assert!(!out.contains("alert") && !out.contains("http://x/"));
        assert_eq!(lost.len(), 4, "{lost:?}");
    }

    #[test]
    fn style_sheets_keep_what_holds() {
        let text = format!(
            "{HEAD}<style>@import url(http://x/y.css); @charset \"utf-8\";\n/* }} */ .a{{fill:red}} @font-face{{font-family:x;src:url(http://x)}} @media screen{{.b{{fill:blue}}}} @media (prefers-color-scheme:dark){{.b{{fill:white}}}} .c\\6c s{{fill:url(#g)}} .d\\:e{{fill:green}} @keyframes k{{from{{x:1}}to{{x:2}}}} .z{{fill:gold}}</style><rect class=\"a\"/></svg>"
        );
        let (out, lost) = mend(&text);
        for kept in [
            ".a{fill:red}",
            ".b{fill:blue}",
            ".cls{fill:url(#g)}",
            ".z{fill:gold}",
        ] {
            assert!(out.contains(kept), "{kept} in {out}");
        }
        assert!(!out.contains('@') && !out.contains("white") && !out.contains("green"));
        assert_eq!(lost.len(), 5, "{lost:?}");
    }

    #[test]
    fn other_ways_to_store_an_svg_are_read() {
        let text = format!("{HEAD}<text>Größe</text></svg>");
        let mut wide = vec![0xFF, 0xFE];
        wide.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        let mut western = b"<?xml version='1.0' encoding='ISO-8859-1'?>".to_vec();
        western.extend(text.chars().map(|c| c as u8));
        for data in [wide, western] {
            let (out, _) = mended(&data, 100, &mut 0).unwrap();
            assert!(String::from_utf8(out).unwrap().contains("Größe"));
        }
        let (out, _) = mend("<svg viewBox=\"0 0 9 9\"><path d=\"M0 0h9\"/></svg>");
        assert!(out.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    }

    #[test]
    fn pictures_inside_have_to_be_there() {
        let png = crate::lock::base64(&crate::picture::solid_png(2, 2, [1, 2, 3, 255]));
        let (out, _) = mend(&format!(
            "{HEAD}<a/><image xlink:href=\"data:image/jpg;charset=utf-8;base64,{png}\"/></svg>"
        ));
        assert!(out.contains("data:image/png;base64,"));
        let far = format!("{HEAD}<image href=\"http://x/y.png\"/></svg>");
        let why = mended(far.as_bytes(), 100, &mut 0).unwrap_err();
        assert!(why.contains("elsewhere"), "{why}");
    }

    /// Whatever is cut off or bent, nothing fails but the picture.
    #[test]
    fn torn_pictures_do_no_harm() {
        let whole = format!(
            "<!DOCTYPE svg [<!ENTITY a \"b\">]>{HEAD}<style>@media print{{.ü{{x:'\\22 '}}}} .b{{</style><a>&a;</a></svg>"
        );
        for (end, _) in whole.char_indices() {
            let _ = mended(&whole.as_bytes()[..end], 100, &mut 0);
            let bent = format!("{}\\{{\"{}", &whole[..end], &whole[end..]);
            let _ = mended(bent.as_bytes(), 100, &mut 0);
        }
        for sheet in ["\\", "a{\\", "@", "@media{", "'", "/*", "}}", "a{b:'\\"] {
            let mut left = 0;
            let mut mend = Mend {
                out: String::new(),
                lost: BTreeSet::new(),
                max_side: 1,
                left: &mut left,
                wrong: None,
            };
            mend.sheet(sheet, 0);
        }
    }

    #[test]
    fn the_address_of_a_namespace_is_not_copied() {
        let scopes = vec![
            ("n".to_owned(), "urn:first".to_owned()),
            (String::new(), SVG_NS.to_owned()),
            ("n".to_owned(), "urn:second".to_owned()),
        ];
        assert!(std::ptr::eq(resolve(&scopes, "n"), scopes[2].1.as_str()));
        assert!(std::ptr::eq(resolve(&scopes, ""), scopes[1].1.as_str()));
        assert_eq!(resolve(&scopes, "m"), "");
    }

    #[test]
    fn a_sign_without_an_end_is_not_read_to_the_end() {
        let entities = BTreeMap::from([("a", String::from("b"))]);
        let text = format!("{}{}", "&".repeat(100), "x".repeat(100_000));
        let (mut spent, mut out) = (Spent::default(), String::new());
        expand(&text, &entities, 0, &mut spent, &mut out).unwrap();
        assert_eq!(out, text);
        assert!(
            spent.looks <= 100 * (MAX_ENTITY_NAME + 1),
            "{}",
            spent.looks
        );
        // What is looked at is counted, and has an end.
        let mut spent = Spent {
            looks: MAX_ENTITY_LOOKS - 100,
            uses: 0,
        };
        let why = expand(&text, &entities, 0, &mut spent, &mut String::new()).unwrap_err();
        assert!(why.contains("too long"), "{why}");
        // A name that is longer than what is looked at is not kept, so
        // whatever names it cannot be read.
        for (length, known) in [(MAX_ENTITY_NAME, true), (MAX_ENTITY_NAME + 1, false)] {
            let name = "n".repeat(length);
            let text =
                format!("<!DOCTYPE svg [<!ENTITY {name} \"x\">]>{HEAD}<desc>&{name};</desc></svg>");
            let mut left = 0;
            let read = mended(text.as_bytes(), 100, &mut left);
            assert_eq!(read.is_ok(), known, "{length}");
        }
    }

    #[test]
    fn entities_that_stand_for_nothing_are_counted() {
        // Each of seven names the one before it eight times, and the first
        // one nothing: no text comes of it, only work.
        let chain = |each: usize| {
            let names: String = (1..8)
                .map(|i| {
                    format!(
                        "<!ENTITY a{i} \"{}\">",
                        format!("&a{};", i - 1).repeat(each)
                    )
                })
                .collect();
            format!("<!DOCTYPE svg [<!ENTITY a0 \"\">{names}]>{HEAD}<desc>&a7;</desc></svg>")
        };
        let mut left = 0;
        assert!(mended(chain(2).as_bytes(), 100, &mut left).is_ok());
        let why = mended(chain(8).as_bytes(), 100, &mut left).unwrap_err();
        assert!(why.contains("used too often"), "{why}");
    }
}
