//! Pictures that keep their square dots when they are enlarged. Word and the
//! other programs always smooth what they enlarge, so the picture is written
//! anew with each dot repeated as often as it takes.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::convert::{Dots, spend};
use crate::picture::{Format, Info};

/// How long the longer side becomes at most, in dots: at the width of a page
/// more than a printer shows.
const SIDE: usize = 3600;

/// The bytes of a picture, shared.
type Bytes = Arc<[u8]>;

/// What was enlarged so far. A picture used a thousand times is written once.
#[derive(Debug, Default)]
pub struct Pixels {
    done: BTreeMap<usize, (Bytes, Result<crate::decode::Found, String>)>,
}

impl Pixels {
    /// The picture with its dots enlarged. Its size on the page stays.
    pub(crate) fn of(
        &mut self,
        data: &Bytes,
        info: Info,
        left: &mut u64,
    ) -> Result<crate::decode::Found, String> {
        let key = Arc::as_ptr(data).cast::<u8>() as usize;
        if let Some((_, found)) = self.done.get(&key) {
            return found.clone();
        }
        let found = enlarged(data, info, left).map(|new| match new {
            Some((data, info)) => (Arc::from(data), info),
            None => (data.clone(), info),
        });
        self.done.insert(key, (data.clone(), found.clone()));
        found
    }
}

/// `None` if the picture is drawn with lines, or has dots enough.
fn enlarged(data: &[u8], info: Info, left: &mut u64) -> Result<Option<(Vec<u8>, Info)>, String> {
    let (w, h) = (info.width as usize, info.height as usize);
    let times = SIDE / w.max(h).max(1);
    if info.format == Format::Svg || times < 2 {
        return Ok(None);
    }
    let dots = dots(data, info, left)?;
    let (width, height) = (w * times, h * times);
    spend(width as u32, height as u32, u32::MAX, left)?;
    let mut out = Vec::with_capacity(width * height * dots.size);
    let mut row = Vec::with_capacity(width * dots.size);
    for line in dots.data.chunks_exact(w * dots.size) {
        row.clear();
        for dot in line.chunks_exact(dots.size) {
            for _ in 0..times {
                row.extend_from_slice(dot);
            }
        }
        for _ in 0..times {
            out.extend_from_slice(&row);
        }
    }
    // It stays as large as it was.
    let (wide, high) = info.size_pt();
    let dpi = (
        width as f64 * 72.0 / wide.max(0.01),
        height as f64 * 72.0 / high.max(0.01),
    );
    let new = crate::convert::png(&Dots {
        width,
        height,
        data: out,
        dpi: Some(dpi),
        ..dots
    });
    let info = Info {
        format: Format::Png,
        width: width as u32,
        height: height as u32,
        dpi: Some(dpi),
    };
    Ok(Some((new, info)))
}

/// The dots of a picture that has some.
pub(crate) fn dots(data: &[u8], info: Info, left: &mut u64) -> Result<Dots, String> {
    spend(info.width, info.height, u32::MAX, left)?;
    let dots = match info.format {
        Format::Png => png(data)?,
        Format::Jpeg => jpeg(data)?,
        Format::Gif => gif(data)?,
        Format::Bmp => bmp(data)?,
        Format::Svg => return Err("an SVG has no dots".into()),
    };
    let (w, h) = (info.width as usize, info.height as usize);
    if (dots.width, dots.height) != (w, h) || dots.data.len() != w * h * dots.size {
        return Err(damaged());
    }
    Ok(dots)
}

fn damaged() -> String {
    "the picture is damaged".to_owned()
}

fn png(data: &[u8]) -> Result<Dots, String> {
    let limits = png::Limits { bytes: 200_000_000 };
    let mut reader = png::Decoder::new_with_limits(std::io::Cursor::new(data), limits);
    reader.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = reader.read_info().map_err(|_| damaged())?;
    let size = reader.output_buffer_size().ok_or_else(damaged)?;
    let mut out = vec![0; size];
    let frame = reader.next_frame(&mut out).map_err(|_| damaged())?;
    out.truncate(frame.buffer_size());
    let size = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(damaged()),
    };
    let profile = reader.info().icc_profile.as_ref().map(|p| p.to_vec());
    Ok(Dots {
        width: frame.width as usize,
        height: frame.height as usize,
        size,
        data: out,
        profile: crate::convert::profile(profile, if size < 3 { b"GRAY" } else { b"RGB " }),
        dpi: None,
    })
}

fn jpeg(data: &[u8]) -> Result<Dots, String> {
    use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(SIDE)
        .set_max_height(SIDE);
    let source = zune_jpeg::zune_core::bytestream::ZCursor::new(data);
    let mut reader = zune_jpeg::JpegDecoder::new_with_options(source, options);
    let out = reader.decode().map_err(|_| damaged())?;
    let (width, height) = reader.dimensions().ok_or_else(damaged)?;
    Ok(Dots {
        width,
        height,
        size: 3,
        data: out,
        profile: crate::convert::profile(reader.icc_profile(), b"RGB "),
        dpi: None,
    })
}

/// The bytes at a place, or the end of the file.
fn take<'d>(data: &'d [u8], at: &mut usize, len: usize) -> Result<&'d [u8], String> {
    let end = at.checked_add(len).ok_or_else(damaged)?;
    let out = data.get(*at..end).ok_or_else(damaged)?;
    *at = end;
    Ok(out)
}

/// The first picture of a GIF.
fn gif(data: &[u8]) -> Result<Dots, String> {
    let mut at = 6;
    let head = take(data, &mut at, 7)?;
    let word = |b: &[u8], i: usize| usize::from(u16::from_le_bytes([b[i], b[i + 1]]));
    let (width, height) = (word(head, 0), word(head, 2));
    let table = |flags: u8| 3usize << ((flags & 7) + 1);
    let colours = if head[4] & 0x80 == 0 {
        &[][..]
    } else {
        take(data, &mut at, table(head[4]))?
    };
    let mut clear = None;
    loop {
        match take(data, &mut at, 1)?[0] {
            b'!' => {
                let control = take(data, &mut at, 1)?[0] == 0xF9;
                loop {
                    let len = usize::from(take(data, &mut at, 1)?[0]);
                    if len == 0 {
                        break;
                    }
                    let body = take(data, &mut at, len)?;
                    if control && len >= 4 {
                        clear = (body[0] & 1 == 1).then_some(body[3]);
                    }
                }
            }
            b',' => break,
            _ => return Err(damaged()),
        }
    }
    let place = take(data, &mut at, 9)?;
    let (left, top, w, h) = (
        word(place, 0),
        word(place, 2),
        word(place, 4),
        word(place, 6),
    );
    let colours = if place[8] & 0x80 == 0 {
        colours
    } else {
        take(data, &mut at, table(place[8]))?
    };
    let bits = take(data, &mut at, 1)?[0];
    let mut packed = Vec::new();
    loop {
        let len = usize::from(take(data, &mut at, 1)?[0]);
        if len == 0 {
            break;
        }
        packed.extend_from_slice(take(data, &mut at, len)?);
    }
    let numbers = unpacked(&packed, bits, w * h)?;
    // Rows of an interlaced picture come in four rounds.
    let rows: Vec<usize> = if place[8] & 0x40 == 0 {
        (0..h).collect()
    } else {
        let rounds = [(0, 8), (4, 8), (2, 4), (1, 2)];
        rounds
            .into_iter()
            .flat_map(|(from, step)| (from..h).step_by(step))
            .collect()
    };
    let mut out = vec![0; width * height * 4];
    for (line, row) in numbers.chunks(w.max(1)).zip(rows) {
        for (column, n) in line.iter().enumerate() {
            let (x, y) = (left + column, top + row);
            let colour = usize::from(*n) * 3;
            if x < width
                && y < height
                && clear != Some(*n)
                && let Some(c) = colours.get(colour..colour + 3)
            {
                let at = (y * width + x) * 4;
                out[at..at + 3].copy_from_slice(c);
                out[at + 3] = 255;
            }
        }
    }
    Ok(Dots {
        width,
        height,
        size: 4,
        data: out,
        profile: None,
        dpi: None,
    })
}

/// Unpacks the numbers of a GIF: at most `most` of them. What is missing
/// stays 0.
fn unpacked(data: &[u8], bits: u8, most: usize) -> Result<Vec<u8>, String> {
    if !(2..=8).contains(&bits) {
        return Err(damaged());
    }
    let (clear, end) = (1usize << bits, (1usize << bits) + 1);
    let mut out: Vec<u8> = Vec::with_capacity(most.min(1 << 24));
    // Each code stands for a piece of what was written: where, and how long.
    let mut codes: Vec<(usize, usize)> = vec![(0, 0); end + 1];
    let (mut size, mut held, mut count) = (u32::from(bits) + 1, 0u32, 0u32);
    let mut last: Option<(usize, usize)> = None;
    for byte in data {
        held |= u32::from(*byte) << count;
        count += 8;
        while count >= size {
            let code = (held & ((1 << size) - 1)) as usize;
            held >>= size;
            count -= size;
            if code == clear {
                codes.truncate(end + 1);
                size = u32::from(bits) + 1;
                last = None;
                continue;
            }
            if code == end || out.len() >= most {
                out.resize(most, 0);
                return Ok(out);
            }
            let start = out.len();
            if code < clear {
                out.push(code as u8);
            } else {
                // The newest code is the last piece and its first number.
                let (from, len) = match codes.get(code) {
                    Some(piece) => *piece,
                    None => match last {
                        Some((from, len)) if code == codes.len() => (from, len + 1),
                        _ => return Err(damaged()),
                    },
                };
                for i in 0..len.min(most - start) {
                    out.push(out[from + i]);
                }
            }
            if let Some((from, len)) = last
                && codes.len() < 4096
            {
                codes.push((from, len + 1));
                if codes.len() == 1 << size && size < 12 {
                    size += 1;
                }
            }
            last = Some((start, out.len() - start));
        }
    }
    out.resize(most, 0);
    Ok(out)
}

/// A BMP that is not packed.
fn bmp(data: &[u8]) -> Result<Dots, String> {
    let odd = || {
        "the dots of this BMP cannot be read to keep them square; save the picture as PNG"
            .to_owned()
    };
    let long = |at: usize| {
        let b = data.get(at..at + 4).ok_or_else(damaged)?;
        Ok::<u32, String>(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let head = long(14)?;
    let (start, width, height) = (long(10)? as usize, long(18)?, long(22)?.cast_signed());
    let depth = long(28)? as usize & 0xFFFF;
    let masks = if head >= 52 || long(30)? == 3 {
        [long(54)?, long(58)?, long(62)?]
    } else {
        [0; 3]
    };
    let usual = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF];
    let plain = long(30)? == 0 || (long(30)? == 3 && masks == usual && depth == 32);
    if head < 40 || !plain || !matches!(depth, 1 | 4 | 8 | 24 | 32) {
        return Err(odd());
    }
    let (w, h) = (width as usize, height.unsigned_abs() as usize);
    let row = (w * depth).div_ceil(32) * 4;
    let table = 14 + head as usize;
    let mut out = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        // Most are written from below.
        let from = if height < 0 { y } else { h - 1 - y };
        let mut at = from
            .checked_mul(row)
            .and_then(|n| n.checked_add(start))
            .ok_or_else(damaged)?;
        let line = take(data, &mut at, row)?;
        for x in 0..w {
            let dot = if depth >= 24 {
                let at = x * depth / 8;
                &line[at..at + 3]
            } else {
                let bit = x * depth;
                let shift = 8 - depth - bit % 8;
                let n = usize::from(line[bit / 8] >> shift) & ((1 << depth) - 1);
                let at = table + n * 4;
                data.get(at..at + 3).ok_or_else(damaged)?
            };
            out.extend([dot[2], dot[1], dot[0]]);
        }
    }
    Ok(Dots {
        width: w,
        height: h,
        size: 3,
        data: out,
        profile: None,
        dpi: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: u64 = 100_000_000;

    /// The colours of the picture, read back from what was written: in the
    /// middle of each dot.
    fn back(data: &[u8]) -> (usize, Vec<[u8; 3]>) {
        let info = crate::picture::probe(data, u32::MAX).expect("a picture");
        let (new, large) = enlarged(data, info, &mut LEFT.clone())
            .expect("it can be read")
            .expect("it is small");
        assert_eq!(large.size_pt(), info.size_pt());
        let times = (large.width / info.width) as usize;
        let dots = png(&new).expect("a PNG");
        let mut out = Vec::new();
        for y in 0..info.height as usize {
            for x in 0..info.width as usize {
                let at = |x: usize, y: usize| (y * dots.width + x) * dots.size;
                let a = at(x * times, y * times);
                let b = at(x * times + times - 1, y * times + times - 1);
                let dot = |at: usize| {
                    let d = &dots.data[at..at + dots.size];
                    if dots.size < 3 {
                        [d[0]; 3]
                    } else {
                        [d[0], d[1], d[2]]
                    }
                };
                assert_eq!(dot(a), dot(b));
                out.push(dot(a));
            }
        }
        (times, out)
    }

    #[test]
    fn dots_stay_square() {
        let (r, g, b, w) = ([255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]);
        let data: Vec<u8> = [r, g, b, w].concat();
        let small = crate::convert::png(&Dots {
            width: 2,
            height: 2,
            size: 3,
            data,
            profile: None,
            dpi: None,
        });
        assert_eq!(back(&small), (1800, vec![r, g, b, w]));
    }

    #[test]
    fn a_gif_is_read() {
        // Three by one: red, green, red, with codes of three bits.
        let mut gif = b"GIF89a\x03\0\x01\0\x80\0\0".to_vec();
        gif.extend([255, 0, 0, 0, 255, 0]);
        gif.extend(b",\0\0\0\0\x03\0\x01\0\0\x02");
        // clear 4, 0, 1, 0, end 5
        let codes: [u32; 5] = [4, 0, 1, 0, 5];
        // The codes have three bits until eight of them are known.
        let mut bits = 0u32;
        for (i, c) in codes.iter().enumerate() {
            bits |= c << (3 * i);
        }
        gif.extend([2, bits as u8, (bits >> 8) as u8, 0, b';']);
        let (_, dots) = back(&gif);
        assert_eq!(dots, vec![[255, 0, 0], [0, 255, 0], [255, 0, 0]]);
    }

    #[test]
    fn a_bmp_is_read() {
        let mut bmp = b"BM".to_vec();
        for n in [70u32, 0, 54, 40, 2, 2] {
            bmp.extend(n.to_le_bytes());
        }
        bmp.extend([1, 0, 24, 0]);
        bmp.extend([0; 24]);
        // From below: blue, white; then red, green. Blue comes first.
        bmp.extend([255, 0, 0, 255, 255, 255, 0, 0]);
        bmp.extend([0, 0, 255, 0, 255, 0, 0, 0]);
        let (_, dots) = back(&bmp);
        let wanted = vec![[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]];
        assert_eq!(dots, wanted);
    }

    #[test]
    fn damaged_pictures_are_refused_not_followed() {
        for data in [&b"GIF89a\x03\0\x01\0\x80\0"[..], b"GIF89a", b""] {
            assert!(gif(data).is_err());
            assert!(bmp(data).is_err());
        }
        assert!(unpacked(&[0xFF; 40], 8, 100).is_err());
        // Nothing but "clear" gives nothing.
        assert_eq!(unpacked(&[], 2, 3), Ok(vec![0; 3]));
    }
}
