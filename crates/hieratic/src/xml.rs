//! Writing and reading XML, as much of it as Office files need.
//!
//! The writer escapes everything it is given and drops characters XML does
//! not allow. The reader is for files that may be hostile: it knows no
//! document type definitions and no entities beyond the five built-in ones,
//! and it stops at fixed limits.

use std::fmt::Write as _;

/// Whether XML 1.0 allows the character.
pub fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// Appends `s` to `out`, escaped for use as text or as an attribute value.
/// Characters XML does not allow are left out.
pub fn escape_into(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c if is_xml_char(c) => out.push(c),
            _ => {}
        }
    }
}

/// `s` escaped for use as text or as an attribute value.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    escape_into(&mut out, s);
    out
}

/// The line every XML part starts with.
pub const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// Builds an XML document as a string.
#[derive(Debug, Default)]
pub struct Xml {
    buf: String,
}

impl Xml {
    /// An empty document with the XML declaration.
    pub fn new() -> Self {
        Self {
            buf: String::from(DECLARATION),
        }
    }

    /// A fragment without the XML declaration.
    pub fn fragment() -> Self {
        Self { buf: String::new() }
    }

    fn tag(&mut self, name: &str, attrs: &[(&str, &str)], close: &str) {
        self.buf.push('<');
        self.buf.push_str(name);
        for (k, v) in attrs {
            self.buf.push(' ');
            self.buf.push_str(k);
            self.buf.push_str("=\"");
            escape_into(&mut self.buf, v);
            self.buf.push('"');
        }
        self.buf.push_str(close);
    }

    /// Opens an element.
    pub fn open(&mut self, name: &str, attrs: &[(&str, &str)]) -> &mut Self {
        self.tag(name, attrs, ">");
        self
    }

    /// Closes an element.
    pub fn close(&mut self, name: &str) -> &mut Self {
        self.buf.push_str("</");
        self.buf.push_str(name);
        self.buf.push('>');
        self
    }

    /// Writes an element without content.
    pub fn empty(&mut self, name: &str, attrs: &[(&str, &str)]) -> &mut Self {
        self.tag(name, attrs, "/>");
        self
    }

    /// Writes `<name w:val="value"/>`, the commonest shape in Word files.
    pub fn val(&mut self, name: &str, value: impl std::fmt::Display) -> &mut Self {
        let mut v = String::new();
        let _ = write!(v, "{value}");
        self.tag(name, &[("w:val", &v)], "/>");
        self
    }

    /// Writes an on/off property: `<name/>` for on, `<name w:val="0"/>` for off.
    pub fn flag(&mut self, name: &str, on: bool) -> &mut Self {
        if on {
            self.tag(name, &[], "/>");
        } else {
            self.tag(name, &[("w:val", "0")], "/>");
        }
        self
    }

    /// Writes escaped text.
    pub fn text(&mut self, s: &str) -> &mut Self {
        escape_into(&mut self.buf, s);
        self
    }

    /// Writes an element that holds only text.
    pub fn leaf(&mut self, name: &str, attrs: &[(&str, &str)], text: &str) -> &mut Self {
        self.open(name, attrs);
        self.text(text);
        self.close(name)
    }

    /// Appends XML that is already well-formed.
    pub fn raw(&mut self, xml: &str) -> &mut Self {
        self.buf.push_str(xml);
        self
    }

    /// Whether what was written last is this.
    pub fn ends_with(&self, tail: &str) -> bool {
        self.buf.ends_with(tail)
    }

    /// Whether nothing was written.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Takes back what was written from a place on.
    pub fn take_from(&mut self, start: usize) -> String {
        self.buf.split_off(start.min(self.buf.len()))
    }

    /// What was written from a place on.
    pub fn since(&self, start: usize) -> &str {
        self.buf.get(start..).unwrap_or_default()
    }

    /// How many bytes were written.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// The document.
    pub fn finish(self) -> String {
        self.buf
    }
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// Limits for reading XML that may be hostile.
#[derive(Debug, Clone, Copy)]
pub struct XmlLimits {
    /// The deepest nesting of elements.
    pub max_depth: usize,
    /// The most elements and pieces of text.
    pub max_nodes: usize,
    /// The most attributes on one element.
    pub max_attrs: usize,
}

impl Default for XmlLimits {
    fn default() -> Self {
        Self {
            max_depth: 256,
            max_nodes: 2_000_000,
            max_attrs: 256,
        }
    }
}

/// A piece of an XML document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// An element.
    Element(Element),
    /// Text, with entities resolved.
    Text(String),
}

/// An element with its attributes and children. Names keep their prefix as
/// written, for example `w:p`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Element {
    /// The name as written.
    pub name: String,
    /// The attributes in the order written.
    pub attrs: Vec<(String, String)>,
    /// The children.
    pub children: Vec<Node>,
}

impl Element {
    /// The value of an attribute.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The child elements.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    /// The first child element with this name.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }

    /// All elements below this one with this name, in document order.
    pub fn descendants<'a>(&'a self, name: &str) -> Vec<&'a Element> {
        let mut out = Vec::new();
        let mut stack: Vec<&Element> = vec![self];
        let mut order: Vec<&Element> = Vec::new();
        while let Some(e) = stack.pop() {
            order.push(e);
            let kids: Vec<&Element> = e.elements().collect();
            stack.extend(kids.into_iter().rev());
        }
        for e in order.into_iter().skip(1) {
            if e.name == name {
                out.push(e);
            }
        }
        out
    }

    /// All text below this element, joined.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut stack: Vec<&Node> = self.children.iter().rev().collect();
        while let Some(n) = stack.pop() {
            match n {
                Node::Text(t) => out.push_str(t),
                Node::Element(e) => stack.extend(e.children.iter().rev()),
            }
        }
        out
    }

    /// Writes the element back as XML.
    pub fn write(&self, out: &mut String) {
        // Iterative, so that deep documents cannot exhaust the stack.
        enum Step<'a> {
            Open(&'a Element),
            Close(&'a str),
            Text(&'a str),
        }
        let mut stack = vec![Step::Open(self)];
        while let Some(step) = stack.pop() {
            match step {
                Step::Text(t) => escape_into(out, t),
                Step::Close(name) => {
                    out.push_str("</");
                    out.push_str(name);
                    out.push('>');
                }
                Step::Open(e) => {
                    out.push('<');
                    out.push_str(&e.name);
                    for (k, v) in &e.attrs {
                        out.push(' ');
                        out.push_str(k);
                        out.push_str("=\"");
                        escape_into(out, v);
                        out.push('"');
                    }
                    if e.children.is_empty() {
                        out.push_str("/>");
                    } else {
                        out.push('>');
                        stack.push(Step::Close(&e.name));
                        for child in e.children.iter().rev() {
                            stack.push(match child {
                                Node::Element(c) => Step::Open(c),
                                Node::Text(t) => Step::Text(t),
                            });
                        }
                    }
                }
            }
        }
    }
}

struct Reader<'a> {
    src: &'a str,
    pos: usize,
    limits: XmlLimits,
    nodes: usize,
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, ':' | '_' | '-' | '.')
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} at byte {}", self.pos))
    }

    fn skip_ws(&mut self) {
        let rest = self.rest();
        self.pos += rest.len() - rest.trim_start_matches([' ', '\t', '\n', '\r']).len();
    }

    fn skip_until(&mut self, end: &str, what: &str) -> Result<(), String> {
        match self.rest().find(end) {
            Some(i) => {
                self.pos += i + end.len();
                Ok(())
            }
            None => self.err(&format!("{what} does not end")),
        }
    }

    fn name(&mut self) -> Result<&'a str, String> {
        let rest = self.rest();
        let len = rest
            .char_indices()
            .find(|(_, c)| !is_name_char(*c))
            .map_or(rest.len(), |(i, _)| i);
        if len == 0 || len > 256 {
            return self.err("expected a name");
        }
        self.pos += len;
        Ok(&rest[..len])
    }

    fn unescape(&self, raw: &str) -> Result<String, String> {
        if !raw.contains('&') {
            return Ok(raw.to_owned());
        }
        let mut out = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(i) = rest.find('&') {
            out.push_str(&rest[..i]);
            rest = &rest[i + 1..];
            let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
                return self.err("an entity does not end");
            };
            let name = &rest[..end];
            rest = &rest[end + 1..];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let code = if let Some(hex) = name.strip_prefix("#x") {
                        u32::from_str_radix(hex, 16).ok()
                    } else if let Some(dec) = name.strip_prefix('#') {
                        dec.parse().ok()
                    } else {
                        // Entities need a document type definition, and
                        // those are refused.
                        return self.err("an unknown entity");
                    };
                    match code.and_then(char::from_u32).filter(|c| is_xml_char(*c)) {
                        Some(c) => c,
                        None => return self.err("a character reference is not a character"),
                    }
                }
            };
            out.push(c);
        }
        out.push_str(rest);
        Ok(out)
    }

    fn count(&mut self) -> Result<(), String> {
        self.nodes += 1;
        if self.nodes > self.limits.max_nodes {
            return self.err("the XML has too many elements");
        }
        Ok(())
    }

    /// Skips comments, processing instructions and white space between
    /// elements at the top level.
    fn skip_misc(&mut self) -> Result<(), String> {
        loop {
            self.skip_ws();
            let rest = self.rest();
            if rest.starts_with("<?") {
                self.skip_until("?>", "a processing instruction")?;
            } else if rest.starts_with("<!--") {
                self.skip_until("-->", "a comment")?;
            } else if rest.starts_with("<!") {
                return self.err("document type definitions are not accepted");
            } else {
                return Ok(());
            }
        }
    }

    /// Reads the start tag at the current position. Gives the element and
    /// whether it is already closed.
    fn start_tag(&mut self) -> Result<(Element, bool), String> {
        self.pos += 1;
        let name = self.name()?.to_owned();
        let mut attrs: Vec<(String, String)> = Vec::new();
        loop {
            let before = self.pos;
            self.skip_ws();
            let rest = self.rest();
            if rest.starts_with("/>") {
                self.pos += 2;
                return Ok((
                    Element {
                        name,
                        attrs,
                        children: Vec::new(),
                    },
                    true,
                ));
            }
            if rest.starts_with('>') {
                self.pos += 1;
                return Ok((
                    Element {
                        name,
                        attrs,
                        children: Vec::new(),
                    },
                    false,
                ));
            }
            if before == self.pos {
                return self.err("expected white space before an attribute");
            }
            let key = self.name()?.to_owned();
            self.skip_ws();
            if !self.rest().starts_with('=') {
                return self.err("expected \"=\" after the name of an attribute");
            }
            self.pos += 1;
            self.skip_ws();
            let rest = self.rest();
            let quote = match rest.chars().next() {
                Some(q @ ('"' | '\'')) => q,
                _ => return self.err("expected a quoted value"),
            };
            let Some(end) = rest[1..].find(quote) else {
                return self.err("the value of an attribute does not end");
            };
            let raw = &rest[1..1 + end];
            if raw.contains('<') {
                return self.err("\"<\" in the value of an attribute");
            }
            // White space that is not written out counts as a blank.
            let value = if raw.contains(['\n', '\t']) {
                self.unescape(&raw.replace(['\n', '\t'], " "))?
            } else {
                self.unescape(raw)?
            };
            self.pos += end + 2;
            if attrs.iter().any(|(k, _)| *k == key) {
                return self.err("an attribute is given twice");
            }
            if attrs.len() >= self.limits.max_attrs {
                return self.err("an element has too many attributes");
            }
            attrs.push((key, value));
        }
    }

    fn document(&mut self) -> Result<Element, String> {
        if self.src.starts_with('\u{FEFF}') {
            self.pos = 3;
        }
        self.skip_misc()?;
        if !self.rest().starts_with('<') {
            return self.err("expected an element");
        }
        // Open elements, innermost last. No recursion, so that nesting
        // costs heap and not stack.
        let mut open: Vec<Element> = Vec::new();
        let root;
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return self.err("the document ends inside an element");
            }
            if let Some(after) = rest.strip_prefix("</") {
                let Some(end) = after.find('>') else {
                    return self.err("an end tag does not end");
                };
                let name = after[..end].trim_end();
                let Some(done) = open.pop() else {
                    return self.err("an end tag without a start tag");
                };
                if done.name != name {
                    return self.err(&format!(
                        "expected the end of <{}>",
                        done.name.chars().take(40).collect::<String>()
                    ));
                }
                self.pos += end + 3;
                match open.last_mut() {
                    Some(parent) => parent.children.push(Node::Element(done)),
                    None => {
                        root = done;
                        break;
                    }
                }
            } else if rest.starts_with("<!--") {
                self.skip_until("-->", "a comment")?;
            } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
                let Some(end) = after.find("]]>") else {
                    return self.err("a CDATA section does not end");
                };
                self.count()?;
                let text = after[..end].to_owned();
                self.pos += 9 + end + 3;
                match open.last_mut() {
                    Some(parent) => parent.children.push(Node::Text(text)),
                    None => return self.err("text outside the root element"),
                }
            } else if rest.starts_with("<?") {
                self.skip_until("?>", "a processing instruction")?;
            } else if rest.starts_with("<!") {
                return self.err("document type definitions are not accepted");
            } else if rest.starts_with('<') {
                self.count()?;
                if open.len() >= self.limits.max_depth {
                    return self.err("the XML is nested too deeply");
                }
                let (element, closed) = self.start_tag()?;
                if closed {
                    match open.last_mut() {
                        Some(parent) => parent.children.push(Node::Element(element)),
                        None => {
                            root = element;
                            break;
                        }
                    }
                } else {
                    open.push(element);
                }
            } else {
                let end = rest.find('<').unwrap_or(rest.len());
                let text = self.unescape(&rest[..end])?;
                self.pos += end;
                match open.last_mut() {
                    Some(parent) => {
                        self.nodes += 1;
                        if self.nodes > self.limits.max_nodes {
                            return self.err("the XML has too many elements");
                        }
                        parent.children.push(Node::Text(text));
                    }
                    None => return self.err("text outside the root element"),
                }
            }
        }
        self.skip_misc()?;
        if !self.rest().is_empty() {
            return self.err("content after the root element");
        }
        Ok(root)
    }
}

/// Reads an XML document into a tree.
pub fn parse(src: &str, limits: XmlLimits) -> Result<Element, String> {
    // Control characters have no place in XML, and what is read here may
    // be shown in a message.
    if let Some(at) = src.find(|c| !is_xml_char(c)) {
        return Err(format!("a character that XML does not allow at byte {at}"));
    }
    // However lines end in the file, for XML they end with one sign.
    let unified;
    let src = if src.contains('\r') {
        unified = src.replace("\r\n", "\n").replace('\r', "\n");
        unified.as_str()
    } else {
        src
    };
    Reader {
        src,
        pos: 0,
        limits,
        nodes: 0,
    }
    .document()
}

/// Reads an XML document from bytes, which must be UTF-8.
pub fn parse_bytes(src: &[u8], limits: XmlLimits) -> Result<Element, String> {
    if src.starts_with(&[0xFF, 0xFE]) || src.starts_with(&[0xFE, 0xFF]) {
        return Err("the XML is stored as UTF-16; only UTF-8 is read".to_owned());
    }
    let s = std::str::from_utf8(src).map_err(|_| "the XML is not UTF-8".to_owned())?;
    // Read by another table of letters, the same bytes say something else.
    if let Some(head) = s
        .trim_start_matches('\u{feff}')
        .strip_prefix("<?xml")
        .and_then(|rest| rest.split_once("?>"))
        .map(|(head, _)| head)
        && let Some((_, value)) = head.split_once("encoding")
    {
        let value = value.trim_start().trim_start_matches('=').trim();
        let name = value
            .strip_prefix(['"', '\''])
            .and_then(|v| v.split(['"', '\'']).next())
            .unwrap_or_default();
        if !name.eq_ignore_ascii_case("utf-8") && !name.eq_ignore_ascii_case("us-ascii") {
            return Err("the XML says it is stored in another way than UTF-8".to_owned());
        }
    }
    parse(s, limits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_drops_forbidden_characters() {
        assert_eq!(
            escape("a<b>&\"c\u{1}\u{FFFF}\n"),
            "a&lt;b&gt;&amp;&quot;c&#10;"
        );
    }

    #[test]
    fn writes_and_reads_back() {
        let mut x = Xml::new();
        x.open("a:root", &[("k", "v\"<")]);
        x.val("w:sz", 24).flag("w:b", false).leaf("t", &[], "x & y");
        x.close("a:root");
        let s = x.finish();
        let root = parse(&s, XmlLimits::default()).unwrap();
        assert_eq!(root.name, "a:root");
        assert_eq!(root.attr("k"), Some("v\"<"));
        assert_eq!(root.child("w:sz").unwrap().attr("w:val"), Some("24"));
        assert_eq!(root.child("t").unwrap().text(), "x & y");
        let mut again = String::new();
        root.write(&mut again);
        assert_eq!(parse(&again, XmlLimits::default()).unwrap(), root);
    }

    #[test]
    fn refuses_hostile_xml() {
        let l = XmlLimits::default();
        assert!(parse("<!DOCTYPE a [<!ENTITY x \"y\">]><a>&x;</a>", l).is_err());
        assert!(parse("<a>&x;</a>", l).is_err());
        assert!(parse("<a><b></a></b>", l).is_err());
        assert!(parse("<a k='1' k='2'/>", l).is_err());
        assert!(parse("<a/><b/>", l).is_err());
        assert!(parse("<a>", l).is_err());
        assert!(parse("<a>&#0;</a>", l).is_err());
        let deep = "<a>".repeat(300) + &"</a>".repeat(300);
        assert!(parse(&deep, l).is_err());
        let small = XmlLimits { max_nodes: 10, ..l };
        assert!(parse(&format!("<a>{}</a>", "<b/>".repeat(20)), small).is_err());
    }

    #[test]
    fn reads_the_usual_things() {
        let root = parse(
            "\u{FEFF}<?xml version='1.0'?><!-- c --><a x = \"1\"><![CDATA[<raw>]]>&#x41;&amp;<b/></a>\n",
            XmlLimits::default(),
        )
        .unwrap();
        assert_eq!(root.text(), "<raw>A&");
        assert_eq!(root.descendants("b").len(), 1);
    }
}
