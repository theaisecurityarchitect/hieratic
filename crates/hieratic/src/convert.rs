//! Pictures in formats Word does not show, written anew as PNG or JPEG.
//!
//! Reading the dots of a picture takes time and memory that its file does
//! not tell of, so both are limited before anything is read.

use std::borrow::Cow;
use std::io::Cursor;

use tiff::ColorType;
use tiff::decoder::DecodingResult;
use tiff::tags::Tag;

/// The most dots of one picture that is written anew.
const MAX_DOTS: u64 = 50_000_000;
/// The most dots of all of them in one document.
pub(crate) const ALL_DOTS: u64 = 200_000_000;

/// A picture as rows of dots.
pub(crate) struct Dots {
    pub width: usize,
    pub height: usize,
    /// How many bytes a dot has: 1 grey, 2 grey and cover, 3 red, green and
    /// blue, 4 those and cover.
    pub size: usize,
    pub data: Vec<u8>,
    /// What its colours mean.
    pub profile: Option<Vec<u8>>,
    /// Dots per inch.
    pub dpi: Option<(f64, f64)>,
}

fn is_webp(data: &[u8]) -> bool {
    data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP")
}

fn is_tiff(data: &[u8]) -> bool {
    data.starts_with(b"II*\0")
        || data.starts_with(b"MM\0*")
        || data.starts_with(b"II+\0")
        || data.starts_with(b"MM\0+")
}

/// The picture in a format Word shows; as it is, if it has one already.
/// `left` is how many dots may still be read.
pub(crate) fn shown<'a>(
    data: &'a [u8],
    max_side: u32,
    left: &mut u64,
) -> Result<Cow<'a, [u8]>, String> {
    let (dots, lossy) = if is_webp(data) {
        webp(data, max_side, left)?
    } else if is_tiff(data) {
        (tiff(data, max_side, left)?, false)
    } else {
        return Ok(Cow::Borrowed(data));
    };
    // What was stored with losses would become many times as large without.
    Ok(Cow::Owned(if lossy && dots.size == 3 {
        jpeg(&dots)
    } else {
        png(&dots)
    }))
}

/// Takes the dots of a picture from what may still be read.
pub(crate) fn spend(width: u32, height: u32, max_side: u32, left: &mut u64) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("the picture has no size".into());
    }
    if width > max_side || height > max_side {
        return Err(format!(
            "the picture is {width} by {height} pixels; a side may have at most {max_side}"
        ));
    }
    let dots = u64::from(width) * u64::from(height);
    if dots > MAX_DOTS {
        return Err(format!(
            "the picture has {} million pixels; a WebP or TIFF picture may have {}, a PNG or JPEG more",
            dots.div_ceil(1_000_000),
            MAX_DOTS / 1_000_000
        ));
    }
    *left = left.checked_sub(dots).ok_or_else(|| {
        format!(
            "the WebP and TIFF pictures of a document may have {} million pixels together; hand over PNG or JPEG",
            ALL_DOTS / 1_000_000
        )
    })?;
    Ok(())
}

/// A profile goes along if it has the form of one and is not too long.
pub(crate) fn profile(data: Option<Vec<u8>>, colours: &[u8; 4]) -> Option<Vec<u8>> {
    data.filter(|p| {
        (128..=4_000_000).contains(&p.len())
            && p.get(36..40) == Some(b"acsp")
            && p.get(16..20) == Some(colours)
    })
}

/// The first picture of a moving WebP as a still one of the whole size: the
/// picture, where it begins, and the size. `None` if nothing moves.
#[allow(clippy::type_complexity)]
fn first_still(data: &[u8]) -> Option<(Vec<u8>, (usize, usize), (u32, u32))> {
    let three = |at: usize| {
        let b = data.get(at..at.checked_add(3)?)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], 0]))
    };
    // The second bit of the header says that the picture moves.
    if data.get(12..16)? != b"VP8X" || data.get(20)? & 2 == 0 {
        return None;
    }
    let size = (three(24)? + 1, three(27)? + 1);
    let mut at = 12usize;
    loop {
        let kind = data.get(at..at.checked_add(4)?)?;
        let len = data.get(at + 4..at.checked_add(8)?)?;
        let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
        let body = at + 8;
        if kind == b"ANMF" {
            let inner = data.get(body.checked_add(16)?..body.checked_add(len)?)?;
            let place = (three(body)? as usize * 2, three(body + 3)? as usize * 2);
            let mut head = [0u8; 10];
            head[0] = if inner.starts_with(b"VP8 ") { 0 } else { 0x10 };
            head[4..10].copy_from_slice(data.get(body + 6..body + 12)?);
            let mut out = b"RIFF\0\0\0\0WEBPVP8X\x0A\0\0\0".to_vec();
            out.extend(head);
            out.extend(inner);
            let all = (out.len() as u32 - 8).to_le_bytes();
            out[4..8].copy_from_slice(&all);
            return Some((out, place, size));
        }
        at = body.checked_add(len)?.checked_add(len % 2)?;
    }
}

fn webp(data: &[u8], max_side: u32, left: &mut u64) -> Result<(Dots, bool), String> {
    if let Some((still, (x, y), (width, height))) = first_still(data) {
        spend(width, height, max_side, left)?;
        let (part, lossy) = webp(&still, max_side, left)?;
        let (w, h) = (width as usize, height as usize);
        if (x, y, part.width, part.height) == (0, 0, w, h) {
            return Ok((part, lossy));
        }
        // What the first picture leaves free is clear.
        let mut canvas = vec![0; w * h * 4];
        for (row, line) in part.data.chunks_exact(part.width * part.size).enumerate() {
            for (column, dot) in line.chunks_exact(part.size).enumerate() {
                if x + column < w && y + row < h {
                    let at = ((y + row) * w + x + column) * 4;
                    canvas[at + 3] = 255;
                    canvas[at..at + part.size].copy_from_slice(dot);
                }
            }
        }
        let dots = Dots {
            width: w,
            height: h,
            size: 4,
            data: canvas,
            ..part
        };
        return Ok((dots.without_cover(), lossy));
    }
    let damaged = |_| "the WebP picture is damaged or cut off".to_owned();
    let mut reader = image_webp::WebPDecoder::new(Cursor::new(data)).map_err(damaged)?;
    let (width, height) = reader.dimensions();
    spend(width, height, max_side, left)?;
    reader.set_memory_limit(400_000_000);
    let size = if reader.has_alpha() { 4 } else { 3 };
    let mut buffer = vec![0; width as usize * height as usize * size];
    reader.read_image(&mut buffer).map_err(damaged)?;
    let lossy = reader.is_lossy();
    let dots = Dots {
        width: width as usize,
        height: height as usize,
        size,
        data: buffer,
        profile: profile(reader.icc_profile().ok().flatten(), b"RGB "),
        dpi: None,
    };
    let way = reader.exif_metadata().ok().flatten();
    let way = way.and_then(|e| orientation(&e)).unwrap_or(1);
    Ok((dots.without_cover().upright(way), lossy))
}

/// Which way up a picture is, from 1 to 8, as its camera noted it.
fn orientation(exif: &[u8]) -> Option<u16> {
    let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let little = match exif.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let two = |at: usize| {
        let b: [u8; 2] = exif.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let four = |at: usize| {
        let b: [u8; 4] = exif.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let start = usize::try_from(four(4)?).ok()?;
    for i in 0..usize::from(two(start)?) {
        let at = start.checked_add(2 + i * 12)?;
        if two(at)? == 0x0112 {
            return two(at + 8).filter(|w| (1..=8).contains(w));
        }
    }
    None
}

/// Counts what the strips or tiles of a TIFF picture take to read, beyond
/// the dots of the picture itself.
///
/// Each of them names the bytes it is stored in. Several can name the same
/// bytes, which are then read once for each; so together they may not name
/// more bytes than the file has. One that is a JPEG has a size of its own,
/// and all of it is read whatever the strip needs of it; so these sizes are
/// what is counted.
fn parts_counted(
    reader: &mut tiff::decoder::Decoder<Cursor<&[u8]>>,
    data: &[u8],
    dots: u64,
    left: &mut u64,
) -> Result<(), String> {
    let damaged = || "the TIFF picture is damaged or cut off".to_owned();
    let (starts, lengths) = match reader.get_chunk_type() {
        tiff::decoder::ChunkType::Strip => (Tag::StripOffsets, Tag::StripByteCounts),
        tiff::decoder::ChunkType::Tile => (Tag::TileOffsets, Tag::TileByteCounts),
    };
    let mut list = |tag| {
        let found = reader.find_tag_unsigned_vec::<u64>(tag);
        found.ok().flatten().ok_or_else(damaged)
    };
    let (starts, lengths) = (list(starts)?, list(lengths)?);
    let named = lengths.iter().fold(0u64, |sum, n| sum.saturating_add(*n));
    if starts.len() != lengths.len() || named > data.len() as u64 {
        return Err(damaged());
    }
    let compression = reader.find_tag_unsigned::<u16>(Tag::Compression);
    if compression.ok().flatten() != Some(7) {
        return Ok(());
    }
    let tables = reader.get_tag_u8_vec(Tag::JPEGTables).ok();
    let mut inside = 0u64;
    for (start, length) in starts.iter().zip(&lengths) {
        let part = usize::try_from(*start)
            .ok()
            .zip(usize::try_from(*length).ok())
            .and_then(|(start, length)| data.get(start..start.checked_add(length)?))
            .ok_or_else(damaged)?;
        // The tables that all share stand in front, as where it is read.
        let whole = match &tables {
            Some(tables) if tables.len() >= 2 && part.len() >= 2 => {
                Cow::Owned([&tables[..tables.len() - 2], &part[2..]].concat())
            }
            Some(_) => return Err(damaged()),
            None => Cow::Borrowed(part),
        };
        let source = zune_jpeg::zune_core::bytestream::ZCursor::new(&*whole);
        let mut jpeg = zune_jpeg::JpegDecoder::new(source);
        jpeg.decode_headers().map_err(|_| damaged())?;
        let (width, height) = jpeg.dimensions().ok_or_else(damaged)?;
        inside = inside.saturating_add((width as u64).saturating_mul(height as u64));
        if inside > 2 * MAX_DOTS {
            return Err(
                "the strips or tiles of the TIFF picture hold far more than the picture shows; convert it to PNG or JPEG"
                    .into(),
            );
        }
    }
    *left = left.checked_sub(inside.saturating_sub(dots)).ok_or_else(|| {
        format!(
            "the WebP and TIFF pictures of a document may have {} million pixels together; hand over PNG or JPEG",
            ALL_DOTS / 1_000_000
        )
    })?;
    Ok(())
}

fn tiff(data: &[u8], max_side: u32, left: &mut u64) -> Result<Dots, String> {
    let damaged = |e: tiff::TiffError| match e {
        tiff::TiffError::UnsupportedError(_) => {
            "the TIFF picture is stored in a way Hieratic does not read; convert it to PNG or JPEG"
                .to_owned()
        }
        _ => "the TIFF picture is damaged or cut off".to_owned(),
    };
    let mut reader = tiff::decoder::Decoder::new(Cursor::new(data)).map_err(damaged)?;
    let (width, height) = reader.dimensions().map_err(damaged)?;
    spend(width, height, max_side, left)?;
    let mut limits = tiff::decoder::Limits::default();
    limits.decoding_buffer_size = 400_000_000;
    limits.intermediate_buffer_size = 400_000_000;
    limits.ifd_value_size = 8_000_000;
    reader = reader.with_limits(limits);
    parts_counted(
        &mut reader,
        data,
        u64::from(width) * u64::from(height),
        left,
    )?;
    let odd = || {
        "the TIFF picture has colours Hieratic does not read; convert it to PNG or JPEG".to_owned()
    };
    let kind = reader.colortype().map_err(damaged)?;
    // Grey and a second part is grey and its cover.
    let kind = match kind {
        ColorType::Multiband {
            bit_depth,
            num_samples: 2,
        } => ColorType::GrayA(bit_depth),
        kind => kind,
    };
    let depth = kind.bit_depth();
    let whole = matches!(depth, 8 | 16);
    let small = matches!(depth, 1 | 2 | 4);
    let parts = match kind {
        ColorType::Gray(_) | ColorType::Palette(_) if whole || small => 1,
        ColorType::GrayA(_) if whole || small => 2,
        ColorType::RGB(_) | ColorType::YCbCr(_) if whole || small => 3,
        ColorType::RGBA(_) | ColorType::CMYK(_) if whole || small => 4,
        ColorType::CMYKA(_) if whole || small => 5,
        _ => return Err(odd()),
    };
    let map = match kind {
        ColorType::Palette(_) => {
            let map = reader.get_tag_u16_vec(Tag::ColorMap).map_err(damaged)?;
            if map.len() != 3 << depth {
                return Err(odd());
            }
            Some(map)
        }
        _ => None,
    };
    let number = |reader: &mut tiff::decoder::Decoder<Cursor<&[u8]>>, tag| {
        reader.find_tag_unsigned::<u16>(tag).ok().flatten()
    };
    let way = number(&mut reader, Tag::Orientation).unwrap_or(1);
    let unit = match number(&mut reader, Tag::ResolutionUnit).unwrap_or(2) {
        2 => Some(1.0),
        3 => Some(2.54),
        _ => None,
    };
    let mut resolution = |tag| {
        let value = reader.find_tag(tag).ok().flatten()?;
        let n = match value {
            tiff::decoder::ifd::Value::Rational(a, b) if b > 0 => f64::from(a) / f64::from(b),
            other => f64::from(other.into_f32().ok()?),
        };
        Some(n * unit?)
    };
    let dpi = resolution(Tag::XResolution).zip(resolution(Tag::YResolution));
    let colours: &[u8; 4] = match kind {
        ColorType::Gray(_) | ColorType::GrayA(_) => b"GRAY",
        ColorType::CMYK(_) | ColorType::CMYKA(_) => b"CMYK",
        _ => b"RGB ",
    };
    // The colours of printing are turned into those of a screen below.
    let icc = profile(reader.get_tag_u8_vec(Tag::IccProfile).ok(), colours)
        .filter(|_| colours != b"CMYK");
    let (width, height) = (width as usize, height as usize);
    let samples = match reader.read_image().map_err(damaged)? {
        DecodingResult::U8(v) if small => {
            // Rows of bits, each filled up to a byte.
            let row = (width * parts * usize::from(depth)).div_ceil(8);
            if v.len() < row * height {
                return Err(odd());
            }
            let most = (1u16 << depth) - 1;
            let mut out = Vec::with_capacity(width * parts * height);
            for line in v.chunks_exact(row).take(height) {
                for x in 0..width * parts {
                    let at = x * usize::from(depth);
                    let shift = 8 - usize::from(depth) - at % 8;
                    let n = u16::from(line[at / 8] >> shift) & most;
                    let n = if map.is_some() { n } else { n * 255 / most };
                    out.push(n as u8);
                }
            }
            out
        }
        DecodingResult::U8(v) => v,
        DecodingResult::U16(v) if map.is_none() => v.into_iter().map(|n| (n >> 8) as u8).collect(),
        _ => return Err(odd()),
    };
    let wanted = width * height * parts;
    if samples.len() < wanted {
        return Err(odd());
    }
    let samples = &samples[..wanted];
    let (size, data) = match kind {
        ColorType::Palette(_) => {
            let map = map.unwrap_or_default();
            let third = map.len() / 3;
            let mut out = Vec::with_capacity(width * height * 3);
            for n in samples {
                for part in 0..3 {
                    let colour = map.get(part * third + usize::from(*n)).copied();
                    out.push((colour.unwrap_or(0) >> 8) as u8);
                }
            }
            (3, out)
        }
        ColorType::CMYK(_) | ColorType::CMYKA(_) => {
            let mut out = Vec::with_capacity(width * height * 3);
            for dot in samples.chunks_exact(parts) {
                let light = 255 - u32::from(dot[3]);
                out.extend(
                    dot[..3]
                        .iter()
                        .map(|c| ((255 - u32::from(*c)) * light / 255) as u8),
                );
            }
            (3, out)
        }
        ColorType::YCbCr(_) => {
            let mut out = Vec::with_capacity(wanted);
            for dot in samples.as_chunks::<3>().0 {
                let (y, b, r) = (
                    f32::from(dot[0]),
                    f32::from(dot[1]) - 128.0,
                    f32::from(dot[2]) - 128.0,
                );
                let colour = [
                    y + 1.402 * r,
                    y - 0.344_14 * b - 0.714_14 * r,
                    y + 1.772 * b,
                ];
                // Beyond the ends, such a number becomes the end.
                out.extend(colour.map(|c| c.round() as u8));
            }
            (3, out)
        }
        _ => (parts, samples.to_vec()),
    };
    let dots = Dots {
        width,
        height,
        size,
        data,
        profile: icc,
        dpi,
    };
    Ok(dots.without_cover().upright(way))
}

impl Dots {
    /// Leaves the cover out where every dot covers fully.
    fn without_cover(mut self) -> Self {
        if matches!(self.size, 2 | 4) {
            let size = self.size;
            if self.data.chunks_exact(size).all(|d| d[size - 1] == 255) {
                let bare = self.data.chunks_exact(size).flat_map(|d| &d[..size - 1]);
                self.data = bare.copied().collect();
                self.size -= 1;
            }
        }
        self
    }

    /// Turns the picture the way it is meant to be seen.
    fn upright(self, way: u16) -> Self {
        if !(2..=8).contains(&way) {
            return self;
        }
        let (w, h) = (self.width, self.height);
        let turned = way >= 5;
        let (width, height) = if turned { (h, w) } else { (w, h) };
        let mut data = Vec::with_capacity(self.data.len());
        for y in 0..height {
            for x in 0..width {
                let (from_x, from_y) = match way {
                    2 => (w - 1 - x, y),
                    3 => (w - 1 - x, h - 1 - y),
                    4 => (x, h - 1 - y),
                    5 => (y, x),
                    6 => (y, h - 1 - x),
                    7 => (w - 1 - y, h - 1 - x),
                    _ => (w - 1 - y, x),
                };
                let at = (from_y * w + from_x) * self.size;
                data.extend_from_slice(&self.data[at..at + self.size]);
            }
        }
        let dpi = self.dpi.map(|(x, y)| if turned { (y, x) } else { (x, y) });
        Self {
            width,
            height,
            data,
            dpi,
            ..self
        }
    }
}

pub(crate) fn png(dots: &Dots) -> Vec<u8> {
    let row = dots.width * dots.size;
    let mut raw = Vec::with_capacity((row + 1) * dots.height);
    let above_first = vec![0; row];
    let mut above = above_first.as_slice();
    let mut tries: [Vec<u8>; 5] = Default::default();
    for line in dots.data.chunks_exact(row) {
        // Of the five ways to write a row, the one with the smallest
        // numbers packs best.
        for (kind, out) in tries.iter_mut().enumerate() {
            out.clear();
            out.extend(line.iter().enumerate().map(|(i, v)| {
                let (a, c) = match i.checked_sub(dots.size) {
                    Some(before) => (line[before], above[before]),
                    None => (0, 0),
                };
                let b = above[i];
                let guess = match kind {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => a.midpoint(b),
                    _ => {
                        let p = i32::from(a) + i32::from(b) - i32::from(c);
                        let far = |n: u8| (p - i32::from(n)).abs();
                        if far(a) <= far(b) && far(a) <= far(c) {
                            a
                        } else if far(b) <= far(c) {
                            b
                        } else {
                            c
                        }
                    }
                };
                v.wrapping_sub(guess)
            }));
        }
        let weight = |out: &Vec<u8>| -> u64 {
            out.iter()
                .map(|v| u64::from(v.cast_signed().unsigned_abs()))
                .sum()
        };
        let best = (0..5).min_by_key(|k| weight(&tries[*k])).unwrap_or(0);
        raw.push(best as u8);
        raw.extend_from_slice(&tries[best]);
        above = line;
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], body: &[u8]| {
        out.extend((body.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(body);
        let sum = crate::zip::crc32(&out[start..]);
        out.extend(sum.to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend((dots.width as u32).to_be_bytes());
    head.extend((dots.height as u32).to_be_bytes());
    let kind = match dots.size {
        1 => 0,
        2 => 4,
        3 => 2,
        _ => 6,
    };
    head.extend([8, kind, 0, 0, 0]);
    chunk(b"IHDR", &head);
    if let Some(profile) = &dots.profile {
        let mut body = b"icc\0\0".to_vec();
        body.extend(miniz_oxide::deflate::compress_to_vec_zlib(profile, 6));
        chunk(b"iCCP", &body);
    }
    if let Some((x, y)) = dots.dpi {
        let metre = |v: f64| (v / 0.0254).round().clamp(1.0, 4e9) as u32;
        let mut body = metre(x).to_be_bytes().to_vec();
        body.extend(metre(y).to_be_bytes());
        body.push(1);
        chunk(b"pHYs", &body);
    }
    chunk(
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6),
    );
    chunk(b"IEND", &[]);
    out
}

/// The order in which the numbers of a block are written.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The steps the standard proposes for light and for colour.
const LIGHT: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const COLOUR: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// The finer steps of a picture that has been stored with losses before:
/// about the quality 92 of 100.
fn steps(of: &[u8; 64]) -> [u8; 64] {
    of.map(|s| ((u32::from(s) * 16 + 50) / 100).clamp(1, 255) as u8)
}

/// How many codes there are of each length, and what they stand for.
struct Codes {
    lengths: [u8; 16],
    values: Vec<u8>,
    /// The code of each value and its length.
    table: [(u16, u8); 256],
}

impl Codes {
    fn new(lengths: [u8; 16], values: Vec<u8>) -> Self {
        let mut table = [(0, 0); 256];
        let (mut code, mut at) = (0u32, 0);
        for (i, count) in lengths.iter().enumerate() {
            for _ in 0..*count {
                table[usize::from(values[at])] = (code as u16, i as u8 + 1);
                code += 1;
                at += 1;
            }
            code <<= 1;
        }
        Self {
            lengths,
            values,
            table,
        }
    }

    /// The best codes for what is written, by how often each value stands
    /// in it: after Huffman, with none longer than sixteen bits.
    fn best(often: &[u64; 256]) -> Self {
        // One more value that is never written keeps the code of nothing
        // but ones free, as the format wants it.
        let mut weights: Vec<(u64, Vec<usize>)> = (0..256)
            .filter(|v| often[*v] > 0)
            .map(|v| (often[v], vec![v]))
            .collect();
        weights.push((0, vec![256]));
        let mut bits = [0usize; 257];
        while weights.len() > 1 {
            weights.sort_by(|a, b| b.cmp(a));
            let (Some(a), Some(b)) = (weights.pop(), weights.pop()) else {
                break;
            };
            let mut both = a.1;
            both.extend(b.1);
            for v in &both {
                bits[*v] += 1;
            }
            weights.push((a.0 + b.0, both));
        }
        let mut lengths = [0u32; 258];
        for n in bits.iter().filter(|n| **n > 0) {
            lengths[*n] += 1;
        }
        // Codes that are too long take the place of shorter ones.
        for i in (17..lengths.len()).rev() {
            while lengths[i] > 0 {
                let mut j = i - 2;
                while lengths[j] == 0 {
                    j -= 1;
                }
                lengths[i] -= 2;
                lengths[i - 1] += 1;
                lengths[j + 1] += 2;
                lengths[j] -= 1;
            }
        }
        // The value that is never written has the longest code.
        if let Some(last) = lengths[..17].iter_mut().rfind(|n| **n > 0) {
            *last -= 1;
        }
        let mut values: Vec<usize> = (0..256).filter(|v| often[*v] > 0).collect();
        values.sort_by_key(|v| (bits[*v], *v));
        let mut out = [0u8; 16];
        for (to, from) in out.iter_mut().zip(&lengths[1..17]) {
            *to = *from as u8;
        }
        Self::new(out, values.into_iter().map(|v| v as u8).collect())
    }
}

/// How many bits a number has, and those bits.
fn bits_of(n: i32) -> (u8, u32) {
    let size = 32 - n.unsigned_abs().leading_zeros();
    let low = if n < 0 { n - 1 } else { n };
    (size as u8, low.cast_unsigned() & ((1 << size) - 1))
}

/// Goes through the values a block is written with: the value of the code,
/// whether it is the first of the block, and the bits behind it.
fn walk(block: &[i16; 64], before: i16, mut each: impl FnMut(u8, bool, u8, u32)) {
    let (size, bits) = bits_of(i32::from(block[0]) - i32::from(before));
    each(size, true, size, bits);
    let mut zeros = 0u8;
    for at in &ZIGZAG[1..] {
        let n = block[usize::from(*at)];
        if n == 0 {
            zeros += 1;
            continue;
        }
        while zeros > 15 {
            each(0xF0, false, 0, 0);
            zeros -= 16;
        }
        let (size, bits) = bits_of(i32::from(n));
        each(zeros << 4 | size, false, size, bits);
        zeros = 0;
    }
    if zeros > 0 {
        each(0, false, 0, 0);
    }
}

/// A JPEG of red, green and blue dots. Colour is stored at half the width
/// and height, as in the pictures this is for.
fn jpeg(dots: &Dots) -> Vec<u8> {
    let (w, h) = (dots.width, dots.height);
    // Waves of the cosine by place and number.
    let mut waves = [[0f32; 8]; 8];
    for (u, row) in waves.iter_mut().enumerate() {
        for (x, v) in row.iter_mut().enumerate() {
            let scale = if u == 0 { 0.125f32.sqrt() } else { 0.5 };
            let turn = (2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0;
            *v = scale * turn.cos();
        }
    }
    let quants = [steps(&LIGHT), steps(&COLOUR)];
    let change = |block: &[f32; 64], quant: &[u8; 64]| -> [i16; 64] {
        let mut half = [0f32; 64];
        for y in 0..8 {
            for u in 0..8 {
                half[y * 8 + u] = (0..8).map(|x| block[y * 8 + x] * waves[u][x]).sum();
            }
        }
        let mut out = [0i16; 64];
        for (v, wave) in waves.iter().enumerate() {
            for u in 0..8 {
                let sum: f32 = (0..8).map(|y| half[y * 8 + u] * wave[y]).sum();
                let at = v * 8 + u;
                let n = (sum / f32::from(quant[at])).round();
                out[at] = n.clamp(-1023.0, 1023.0) as i16;
            }
        }
        out
    };
    // The blocks: four of light, then one of each colour, for every square
    // of sixteen dots.
    let mut blocks: Vec<[i16; 64]> = Vec::new();
    for top in (0..h).step_by(16) {
        for side in (0..w).step_by(16) {
            let mut light = [[0f32; 64]; 4];
            let mut colour = [[0f32; 64]; 2];
            for y in 0..16 {
                for x in 0..16 {
                    let at = ((top + y).min(h - 1) * w + (side + x).min(w - 1)) * 3;
                    let [r, g, b] = [0, 1, 2].map(|i| f32::from(dots.data[at + i]));
                    light[y / 8 * 2 + x / 8][y % 8 * 8 + x % 8] =
                        0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                    let place = y / 2 * 8 + x / 2;
                    colour[0][place] += (-0.168_736 * r - 0.331_264 * g + 0.5 * b) / 4.0;
                    colour[1][place] += (0.5 * r - 0.418_688 * g - 0.081_312 * b) / 4.0;
                }
            }
            blocks.extend(light.iter().map(|b| change(b, &quants[0])));
            blocks.extend(colour.iter().map(|b| change(b, &quants[1])));
        }
    }
    // Which part of the picture a block belongs to, and its codes.
    let part = |i: usize| match i % 6 {
        0..4 => (0, 0),
        4 => (1, 1),
        _ => (2, 1),
    };
    let mut often = [[0u64; 256]; 4];
    let mut before = [0i16; 3];
    for (i, block) in blocks.iter().enumerate() {
        let (p, codes) = part(i);
        walk(block, before[p], |value, first, _, _| {
            often[codes * 2 + usize::from(!first)][usize::from(value)] += 1;
        });
        before[p] = block[0];
    }
    let codes = often.map(|o| Codes::best(&o));

    let mut out = vec![0xFF, 0xD8];
    let mut segment = |kind: u8, body: &[u8]| {
        out.extend([0xFF, kind]);
        out.extend((body.len() as u16 + 2).to_be_bytes());
        out.extend(body);
    };
    segment(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    if let Some(profile) = &dots.profile {
        let parts = profile.chunks(65_000);
        let count = parts.len();
        for (i, piece) in parts.enumerate() {
            let mut body = b"ICC_PROFILE\0".to_vec();
            body.extend([i as u8 + 1, count as u8]);
            body.extend(piece);
            segment(0xE2, &body);
        }
    }
    for (i, quant) in quants.iter().enumerate() {
        let mut body = vec![i as u8];
        body.extend(ZIGZAG.iter().map(|at| quant[usize::from(*at)]));
        segment(0xDB, &body);
    }
    let mut body = vec![8];
    body.extend((h as u16).to_be_bytes());
    body.extend((w as u16).to_be_bytes());
    body.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    segment(0xC0, &body);
    for (codes, name) in codes.iter().zip([0x00, 0x10, 0x01, 0x11]) {
        let mut body = vec![name];
        body.extend(codes.lengths);
        body.extend(&codes.values);
        segment(0xC4, &body);
    }
    segment(0xDA, &[3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);
    let (mut store, mut filled) = (0u64, 0u32);
    let mut put = |bits: u32, len: u8| {
        store = store << len | u64::from(bits);
        filled += u32::from(len);
        while filled >= 8 {
            filled -= 8;
            let byte = (store >> filled) as u8;
            out.push(byte);
            if byte == 0xFF {
                out.push(0);
            }
        }
        store &= (1 << filled) - 1;
    };
    let mut before = [0i16; 3];
    for (i, block) in blocks.iter().enumerate() {
        let (p, table) = part(i);
        walk(block, before[p], |value, first, len, bits| {
            let table = &codes[table * 2 + usize::from(!first)].table;
            let (code, size) = table[usize::from(value)];
            put(u32::from(code), size);
            put(bits, len);
        });
        before[p] = block[0];
    }
    put(0x7F, 7);
    out.extend([0xFF, 0xD9]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slope(width: usize, height: usize, size: usize) -> Dots {
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let dot = [(x * 3) as u8, (y * 5) as u8, 90, 200];
                data.extend(&dot[..size]);
            }
        }
        Dots {
            width,
            height,
            size,
            data,
            profile: None,
            dpi: Some((300.0, 300.0)),
        }
    }

    /// A picture written here is read back as it was.
    #[test]
    fn rows_of_a_png_come_back() {
        for size in 1..=4 {
            let dots = slope(37, 21, size);
            let png = png(&dots);
            let info = crate::picture::probe(&png, 100).unwrap();
            assert_eq!((info.width, info.height), (37, 21));
            assert!((info.dpi.unwrap().0 - 300.0).abs() < 0.1);
            let at = png.windows(4).position(|w| w == b"IDAT").unwrap();
            let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&png[at + 4..]).unwrap();
            assert_eq!(raw.len(), (37 * size + 1) * 21);
            let mut back: Vec<u8> = Vec::new();
            for line in raw.chunks(37 * size + 1) {
                let start = back.len();
                for (i, v) in line[1..].iter().enumerate() {
                    let left = if i >= size { back[start + i - size] } else { 0 };
                    let up = if start > 0 {
                        back[start + i - 37 * size]
                    } else {
                        0
                    };
                    let corner = if start > 0 && i >= size {
                        back[start + i - 37 * size - size]
                    } else {
                        0
                    };
                    let guess = match line[0] {
                        0 => 0,
                        1 => left,
                        2 => up,
                        3 => left.midpoint(up),
                        _ => {
                            let p = i32::from(left) + i32::from(up) - i32::from(corner);
                            *[left, up, corner]
                                .iter()
                                .min_by_key(|n| (p - i32::from(**n)).abs())
                                .unwrap()
                        }
                    };
                    back.push(v.wrapping_add(guess));
                }
            }
            assert!(back == dots.data, "{size}");
        }
    }

    /// Every way a camera can be held leads to the same picture.
    #[test]
    fn pictures_are_turned_upright() {
        let make = |width, height, text: &[u8]| Dots {
            width,
            height,
            size: 1,
            data: text.to_vec(),
            profile: None,
            dpi: None,
        };
        // Upright it is "abc" over "def".
        for (way, width, text) in [
            (1, 3, b"abcdef"),
            (2, 3, b"cbafed"),
            (3, 3, b"fedcba"),
            (4, 3, b"defabc"),
            (5, 2, b"adbecf"),
            (6, 2, b"cfbead"),
            (7, 2, b"fcebda"),
            (8, 2, b"daebfc"),
        ] {
            let up = make(width, 6 / width, text).upright(way);
            assert_eq!((up.width, up.height), (3, 2), "{way}");
            assert_eq!(up.data, b"abcdef", "{way}");
        }
    }

    /// Of a WebP that moves the first picture is taken, at its place.
    #[test]
    fn a_moving_webp_stands_still() {
        let dots = slope(4, 2, 3);
        let mut still = Vec::new();
        image_webp::WebPEncoder::new(&mut still)
            .encode(&dots.data, 4, 2, image_webp::ColorType::Rgb8)
            .unwrap();
        let three = |n: u32| n.to_le_bytes()[..3].to_vec();
        let moving = |x: u32, y: u32, width: u32, height: u32| {
            let mut frame = [three(x / 2), three(y / 2), three(3), three(1)].concat();
            frame.extend([100, 0, 0, 0]);
            // The picture itself follows the twelve bytes of the file.
            frame.extend(&still[12..]);
            let mut out = b"RIFF\0\0\0\0WEBPVP8X\x0A\0\0\0\x12\0\0\0".to_vec();
            out.extend([three(width - 1), three(height - 1)].concat());
            out.extend(b"ANIM\x06\0\0\0\0\0\0\0\0\0ANMF");
            out.extend((frame.len() as u32).to_le_bytes());
            out.extend(&frame);
            out.extend(b"ANMF\xFF\xFF\xFF\xFF");
            out
        };
        let mut left = ALL_DOTS;
        let (whole, _) = webp(&moving(0, 0, 4, 2), 100, &mut left).unwrap();
        assert_eq!((whole.width, whole.height), (4, 2));
        for (a, b) in whole.data.chunks(whole.size).zip(dots.data.chunks(3)) {
            assert_eq!(a[..3], *b);
        }
        let (part, _) = webp(&moving(2, 2, 8, 6), 100, &mut left).unwrap();
        assert_eq!((part.width, part.height, part.size), (8, 6, 4));
        assert_eq!(part.data[..4], [0; 4]);
        assert_eq!(part.data[(2 * 8 + 2) * 4..][..4], [0, 0, 90, 255]);
        // What does not fit is cut off, and what is torn is told.
        assert!(webp(&moving(6, 0, 8, 1), 100, &mut left).is_ok());
        let torn = &moving(0, 0, 4, 2)[..70];
        assert!(webp(torn, 100, &mut left).is_err());
    }

    /// What is written as JPEG is nearly what it was.
    #[test]
    fn a_jpeg_keeps_the_picture() {
        for (w, h) in [(1, 1), (50, 33), (16, 16)] {
            let dots = slope(w, h, 3);
            let data = jpeg(&dots);
            assert!(crate::picture::probe(&data, 100).is_ok());
            // A TIFF may carry a JPEG, so the reader for one reads it.
            let back = tiff_around(&data, w, h);
            let mut left = ALL_DOTS;
            let back = tiff(&back, 100, &mut left).unwrap();
            assert_eq!((back.width, back.height, back.size), (w, h, 3));
            for (a, b) in dots.data.iter().zip(&back.data) {
                assert!(a.abs_diff(*b) < 14, "{a} {b} in {w} by {h}");
            }
        }
    }

    /// A TIFF around data of a JPEG.
    fn tiff_around(data: &[u8], w: usize, h: usize) -> Vec<u8> {
        let mut out = b"II*\0\x08\0\0\0".to_vec();
        let tags: &[(u16, u16, u32, u32)] = &[
            (256, 4, 1, w as u32),
            (257, 4, 1, h as u32),
            (258, 3, 3, 8 + 2 + 9 * 12 + 4),
            (259, 3, 1, 7),
            (262, 3, 1, 6),
            (273, 4, 1, 8 + 2 + 9 * 12 + 4 + 6),
            (277, 3, 1, 3),
            (278, 4, 1, h as u32),
            (279, 4, 1, data.len() as u32),
        ];
        out.extend((tags.len() as u16).to_le_bytes());
        for (tag, kind, count, value) in tags {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(value.to_le_bytes());
        }
        out.extend([0; 4]);
        out.extend([8, 0, 8, 0, 8, 0]);
        out.extend(data);
        out
    }

    /// A WebP comes back dot by dot, with and without cover.
    #[test]
    fn a_webp_becomes_a_png() {
        for (size, kind) in [
            (3, image_webp::ColorType::Rgb8),
            (4, image_webp::ColorType::Rgba8),
        ] {
            let dots = slope(30, 20, size);
            let mut file = Vec::new();
            image_webp::WebPEncoder::new(&mut file)
                .encode(&dots.data, 30, 20, kind)
                .unwrap();
            let (back, _) = webp(&file, 100, &mut { ALL_DOTS }).unwrap();
            assert!(back.size == size && back.data == dots.data);
            let png = shown(&file, 100, &mut { ALL_DOTS }).unwrap();
            assert!(png.starts_with(b"\x89PNG"));
            assert!(shown(&file, 25, &mut { ALL_DOTS }).is_err());
            for end in 0..file.len() {
                let _ = shown(&file[..end], 100, &mut { ALL_DOTS });
            }
        }
    }

    #[test]
    fn large_and_torn_pictures_end_early() {
        let mut left = ALL_DOTS;
        assert!(spend(9000, 9000, 30_000, &mut left).is_err());
        assert!(spend(7000, 7000, 30_000, &mut left).is_ok());
        for _ in 0..3 {
            let _ = spend(7000, 7000, 30_000, &mut left);
        }
        assert!(spend(7000, 7000, 30_000, &mut left).is_err());
        let whole = tiff_around(&jpeg(&slope(20, 20, 3)), 20, 20);
        for end in 0..whole.len() {
            let _ = shown(&whole[..end], 100, &mut { ALL_DOTS });
        }
        assert!(shown(b"RIFF\0\0\0\0WEBPVP8 ", 100, &mut left).is_err());
    }

    /// A grey JPEG of one shade, which is as short as a JPEG of its size
    /// can be.
    fn plain_jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
        out.extend([1; 64]);
        out.extend([0xFF, 0xC0, 0, 11, 8]);
        out.extend(height.to_be_bytes());
        out.extend(width.to_be_bytes());
        out.extend([1, 1, 0x11, 0]);
        for table in [0x00, 0x10] {
            out.extend([0xFF, 0xC4, 0, 20, table, 1]);
            out.extend([0; 16]);
        }
        out.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
        let blocks = usize::from(width).div_ceil(8) * usize::from(height).div_ceil(8);
        out.extend(vec![0; (blocks * 2).div_ceil(8)]);
        out.extend([0xFF, 0xD9]);
        out
    }

    /// A grey TIFF whose strips, each of so many rows, all are this JPEG.
    fn tiff_of(jpeg: &[u8], width: u32, height: u32, rows: u32) -> Vec<u8> {
        let strips = height.div_ceil(rows);
        let mut out = b"II*\0\0\0\0\0".to_vec();
        out.extend(jpeg);
        out.resize(out.len().next_multiple_of(2), 0);
        let starts = out.len() as u32;
        out.extend(8u32.to_le_bytes().repeat(strips as usize));
        let lengths = out.len() as u32;
        let length = jpeg.len() as u32;
        out.extend(length.to_le_bytes().repeat(strips as usize));
        let directory = out.len() as u32;
        out[4..8].copy_from_slice(&directory.to_le_bytes());
        let one = strips == 1;
        let tags = [
            (256u16, 4u16, 1, width),
            (257, 4, 1, height),
            (258, 3, 1, 8),
            (259, 3, 1, 7),
            (262, 3, 1, 1),
            (273, 4, strips, if one { 8 } else { starts }),
            (277, 3, 1, 1),
            (278, 4, 1, rows),
            (279, 4, strips, if one { length } else { lengths }),
        ];
        out.extend((tags.len() as u16).to_le_bytes());
        for (tag, kind, count, value) in tags {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(value.to_le_bytes());
        }
        out.extend([0; 4]);
        out
    }

    #[test]
    fn strips_of_a_tiff_do_not_share_their_bytes() {
        // Each strip in its own JPEG is the picture it says it is.
        let mut left = ALL_DOTS;
        let whole = tiff_of(&plain_jpeg(16, 16), 16, 16, 16);
        let dots = tiff(&whole, 100, &mut left).unwrap();
        assert_eq!((dots.width, dots.height, left), (16, 16, ALL_DOTS - 256));
        // Three strips that all name the one JPEG name more bytes than the
        // file has.
        let shared = tiff_of(&plain_jpeg(16, 8), 16, 24, 8);
        let why = tiff(&shared, 100, &mut left).err().unwrap();
        assert!(why.contains("damaged"), "{why}");
    }

    #[test]
    fn a_jpeg_in_a_tiff_counts_with_its_own_size() {
        // A strip of eight by eight dots in a JPEG of 64 by 64: all of the
        // JPEG is read, so all of it is counted, whatever becomes of it.
        let mut left = ALL_DOTS;
        let _ = tiff(&tiff_of(&plain_jpeg(64, 64), 8, 8, 8), 100, &mut left);
        assert_eq!(left, ALL_DOTS - 64 * 64);
        // And one that holds more than twice the most a picture may have is
        // not read at all.
        let mut left = ALL_DOTS;
        let large = tiff_of(&plain_jpeg(10_001, 10_000), 8, 8, 8);
        let why = tiff(&large, 100, &mut left).err().unwrap();
        assert!(why.contains("far more than the picture shows"), "{why}");
        assert_eq!(left, ALL_DOTS - 64);
        // Nor when the document has no dots left for it.
        let mut left = 100;
        let why = tiff(&tiff_of(&plain_jpeg(64, 64), 8, 8, 8), 100, &mut left);
        assert!(why.err().unwrap().contains("together"));
    }
}
