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

/// Reads the size of an SVG and refuses what could reach outside the
/// file or run: scripts, foreign content, and addresses that are not
/// inside the picture itself.
fn svg(data: &[u8]) -> Result<Info, String> {
    let limits = XmlLimits {
        max_depth: 128,
        max_nodes: 500_000,
        max_attrs: 256,
    };
    let root =
        xml::parse_bytes(data, limits).map_err(|e| format!("the SVG cannot be read: {e}"))?;
    let local = |name: &str| name.rsplit(':').next().unwrap_or(name).to_owned();
    if local(&root.name) != "svg" {
        return Err("the picture is not PNG, JPEG, GIF, BMP or SVG".into());
    }
    // Walk every element without recursion.
    let mut stack = vec![&root];
    while let Some(e) = stack.pop() {
        let name = local(&e.name).to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "script" | "foreignobject" | "iframe" | "object" | "embed" | "handler" | "listener"
        ) {
            return Err(format!(
                "the SVG has a <{name}> element; pictures that can run or load something are refused"
            ));
        }
        for (key, value) in &e.attrs {
            let key = local(key).to_ascii_lowercase();
            let value = value.trim();
            if key.starts_with("on") && key.len() > 2 {
                return Err(format!(
                    "the SVG has the event handler \"{key}\"; pictures that can run something are refused"
                ));
            }
            let inside =
                value.starts_with('#') || value.to_ascii_lowercase().starts_with("data:image/");
            if (key == "href" || key == "src") && !inside {
                return Err(
                    "the SVG points at an address outside itself; only \"#…\" and \"data:image/…\" are allowed"
                        .into(),
                );
            }
            let lower = value.to_ascii_lowercase();
            if let Some(at) = lower.find("url(") {
                let target = lower[at + 4..].trim_start_matches([' ', '\'', '"']);
                if !target.starts_with('#') && !target.starts_with("data:image/") {
                    return Err(
                        "the SVG loads something from outside with url(…); only \"#…\" is allowed"
                            .into(),
                    );
                }
            }
            if lower.contains("javascript:") || lower.contains("@import") {
                return Err(
                    "the SVG holds a script or an import; such pictures are refused".into(),
                );
            }
        }
        if name == "style" && {
            let text = e.text().to_ascii_lowercase();
            text.contains("@import") || text.contains("url(") || text.contains("javascript:")
        } {
            return Err(
                "the SVG has a style sheet that loads something; such pictures are refused".into(),
            );
        }
        stack.extend(e.elements());
    }
    let view = root.attr("viewBox").and_then(|v| {
        let n: Vec<f64> = v
            .split([' ', ',', '\t', '\n', '\r'])
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse().ok())
            .collect();
        (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0 && n[2].is_finite() && n[3].is_finite())
            .then(|| (n[2], n[3]))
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
    let px = |v: f64| v.round().clamp(1.0, f64::from(u32::MAX)) as u32;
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
    let info = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(data).ok_or_else(damaged)?
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        jpeg(data).ok_or_else(damaged)?
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Info {
            format: Format::Gif,
            width: le16(data, 6).ok_or_else(damaged)?,
            height: le16(data, 8).ok_or_else(damaged)?,
            dpi: None,
        }
    } else if data.starts_with(b"BM") && le32(data, 14).is_some_and(|n| n >= 40) {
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
        let head = &data[..data.len().min(1024)];
        let start = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
        if start.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'<') {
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
        let gif = b"GIF89a\x10\x00\x08\x00rest";
        let info = probe(gif, 100).unwrap();
        assert_eq!((info.format, info.width, info.height), (Format::Gif, 16, 8));
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[0; 12]);
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&7u32.to_le_bytes());
        bmp.extend_from_slice(&(-5i32).to_le_bytes());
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
        for bad in [
            &br#"<svg viewBox="0 0 1 1"><script>alert(1)</script></svg>"#[..],
            br#"<svg viewBox="0 0 1 1" onload="x()"/>"#,
            br#"<svg viewBox="0 0 1 1"><image href="https://example.org/a.png"/></svg>"#,
            br#"<svg viewBox="0 0 1 1"><image xlink:href="file:///etc/passwd" xmlns:xlink="x"/></svg>"#,
            br#"<svg viewBox="0 0 1 1"><rect fill="url(https://example.org/x)"/></svg>"#,
            br#"<svg viewBox="0 0 1 1"><style>@import url(x.css);</style></svg>"#,
            br#"<svg viewBox="0 0 1 1"><foreignObject/></svg>"#,
            br#"<svg viewBox="0 0 1 1"><a href="javascript:x()"/></svg>"#,
            br#"<!DOCTYPE svg [<!ENTITY a "b">]><svg viewBox="0 0 1 1"/>"#,
            br#"<svg/>"#,
            br#"<html/>"#,
        ] {
            assert!(probe(bad, 10_000).is_err(), "{}", String::from_utf8_lossy(bad));
        }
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
