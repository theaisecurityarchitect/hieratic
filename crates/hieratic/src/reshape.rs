//! Turns fonts of other kinds into the one Word takes into a document.
//!
//! Word embeds plain TrueType fonts only. Fonts for web pages are packed
//! ones, a collection holds several, a variable font holds all weights at
//! once, and many `.otf` files draw their letters with cubic curves in place
//! of quadratic ones. All of these can be put into the plain form: the
//! letters stay the same to within a thousandth of their height.
//!
//! Everything here reads files from anywhere, so every length is checked and
//! what is built is bounded.

use std::collections::BTreeMap;

use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::prelude::{LocationRef, Size};
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::font::Fault;

/// The most bytes a font may have once it is unpacked or written anew.
const MAX_BYTES: usize = 64 << 20;
/// The most points all letters of a font may have together.
const MAX_POINTS: usize = 12_000_000;
/// The most tables of one font.
const MAX_TABLES: usize = 64;
/// The most fonts that are taken out of one collection.
const MAX_FACES: usize = 32;

type Tables = BTreeMap<[u8; 4], Vec<u8>>;

const WHOLE: &str = "hand over a whole font file (.ttf, .otf, .ttc, .woff or .woff2)";

fn damaged(what: &str) -> Fault {
    (format!("the font is damaged: {what}"), WHOLE)
}

/// Reads big-endian numbers one after the other.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let part = self.data.get(self.at..self.at.checked_add(len)?)?;
        self.at += len;
        Some(part)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    fn i16(&mut self) -> Option<i16> {
        self.take(2).map(|b| i16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn size(&mut self) -> Option<usize> {
        usize::try_from(self.u32()?).ok()
    }

    fn tag(&mut self) -> Option<[u8; 4]> {
        self.take(4).map(|b| [b[0], b[1], b[2], b[3]])
    }

    /// A number in up to five bytes of seven bits each.
    fn base128(&mut self) -> Option<usize> {
        let mut value: u32 = 0;
        for i in 0..5 {
            let byte = self.u8()?;
            if i == 0 && byte == 0x80 || value & 0xFE00_0000 != 0 {
                return None;
            }
            value = value << 7 | u32::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                return usize::try_from(value).ok();
            }
        }
        None
    }

    /// A small number in one to three bytes.
    fn short255(&mut self) -> Option<u16> {
        match self.u8()? {
            253 => self.u16(),
            255 => Some(u16::from(self.u8()?) + 253),
            254 => Some(u16::from(self.u8()?) + 506),
            small => Some(u16::from(small)),
        }
    }
}

/// The tables of a font that starts at `at`.
fn tables_at(data: &[u8], at: usize) -> Option<Tables> {
    let mut r = Reader { data, at };
    r.take(4)?;
    let count = usize::from(r.u16()?);
    r.take(6)?;
    if count == 0 || count > MAX_TABLES {
        return None;
    }
    let mut out = Tables::new();
    for _ in 0..count {
        let tag = r.tag()?;
        r.u32()?;
        let (offset, len) = (r.size()?, r.size()?);
        let table = data.get(offset..offset.checked_add(len)?)?;
        if out.insert(tag, table.to_vec()).is_some() {
            return None;
        }
    }
    Some(out)
}

/// The sum of a table, as the format wants it.
fn sum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, part| {
        let mut word = [0; 4];
        word[..part.len()].copy_from_slice(part);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// Writes tables as one font.
fn assemble(tables: &Tables) -> Option<Vec<u8>> {
    let count = u16::try_from(tables.len()).ok().filter(|n| *n > 0)?;
    let power = count.ilog2();
    let range = 16u16 << power;
    let mut out = Vec::new();
    let cff = tables.contains_key(b"CFF ") || tables.contains_key(b"CFF2");
    out.extend(if cff { *b"OTTO" } else { [0, 1, 0, 0] });
    for n in [count, range, power as u16, count * 16 - range] {
        out.extend(n.to_be_bytes());
    }
    let mut at = 12 + tables.len() * 16;
    for (tag, data) in tables {
        out.extend(tag);
        out.extend(sum(data).to_be_bytes());
        out.extend(u32::try_from(at).ok()?.to_be_bytes());
        out.extend(u32::try_from(data.len()).ok()?.to_be_bytes());
        at = at.checked_add(data.len())?.next_multiple_of(4);
    }
    if at > MAX_BYTES {
        return None;
    }
    let mut head = None;
    for (tag, data) in tables {
        if tag == b"head" {
            head = Some(out.len() + 8);
        }
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    if let Some(place) = head.and_then(|at| out.get_mut(at..at + 4)) {
        place.fill(0);
        let all = 0xB1B0_AFBAu32.wrapping_sub(sum(&out));
        let at = head?;
        out.get_mut(at..at + 4)?.copy_from_slice(&all.to_be_bytes());
    }
    Some(out)
}

/// Unpacks a font for web pages of the first kind.
fn unpack(data: &[u8]) -> Option<Tables> {
    let mut r = Reader::new(data);
    r.take(12)?;
    let count = usize::from(r.u16()?);
    r.take(30)?;
    if count == 0 || count > MAX_TABLES {
        return None;
    }
    let (mut out, mut room) = (Tables::new(), MAX_BYTES);
    for _ in 0..count {
        let tag = r.tag()?;
        let (offset, packed, plain) = (r.size()?, r.size()?, r.size()?);
        r.u32()?;
        let part = data.get(offset..offset.checked_add(packed)?)?;
        room = room.checked_sub(plain)?;
        let table = if packed == plain {
            part.to_vec()
        } else {
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(part, plain).ok()?
        };
        if table.len() != plain || out.insert(tag, table).is_some() {
            return None;
        }
    }
    Some(out)
}

/// The tables the second kind of font for web pages knows by number.
const KNOWN: &[u8; 252] = b"cmapheadhheahmtxmaxpnameOS/2postcvt fpgmglyflocaprepCFF VORGEBDTEBLCgasphdmxkernLTSHPCLTVDMXvheavmtxBASEGDEFGPOSGSUBEBSCJSTFMATHCBDTCBLCCOLRCPALSVG sbixacntavarbdatblocbslncvarfdscfeatfmtxfvargvarhstyjustlcarmortmorxopbdproptrakZapfSilfGlatGlocFeatSill";

/// Takes what does not fit away from a writer, so that a small file cannot
/// unpack to a huge one.
struct Bounded {
    data: Vec<u8>,
    limit: usize,
}

impl std::io::Write for Bounded {
    fn write(&mut self, part: &[u8]) -> std::io::Result<usize> {
        if self.data.len() + part.len() > self.limit {
            return Err(std::io::Error::other("too large"));
        }
        self.data.extend(part);
        Ok(part.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Unpacks a font for web pages of the second kind.
fn unpack2(data: &[u8]) -> Option<Tables> {
    let mut r = Reader::new(data);
    r.take(4)?;
    // A collection in this form is rare; its fonts are handed over singly.
    if r.tag()? == *b"ttcf" {
        return None;
    }
    r.u32()?;
    let count = usize::from(r.u16()?);
    r.u16()?;
    r.u32()?;
    let packed = r.size()?;
    r.take(24)?;
    if count == 0 || count > MAX_TABLES {
        return None;
    }
    let mut list = Vec::new();
    let mut total = 0usize;
    for _ in 0..count {
        let flags = r.u8()?;
        let known = usize::from(flags & 0x3F);
        let tag = match known {
            63 => r.tag()?,
            n => KNOWN.get(n * 4..n * 4 + 4)?.try_into().ok()?,
        };
        let plain = r.base128()?;
        let letters = matches!(&tag, b"glyf" | b"loca");
        let changed = (flags >> 6 == 0) == letters;
        let stored = if changed { r.base128()? } else { plain };
        total = total.checked_add(stored).filter(|t| *t <= MAX_BYTES)?;
        list.push((tag, changed, stored));
    }
    let mut stream = r.take(packed)?;
    let mut all = Bounded {
        data: Vec::new(),
        limit: total,
    };
    brotli_decompressor::BrotliDecompress(&mut stream, &mut all).ok()?;
    let mut parts = Reader::new(&all.data);
    let mut out = Tables::new();
    let (mut glyphs, mut widths) = (None, None);
    for (tag, changed, stored) in list {
        let part = parts.take(stored)?;
        match &tag {
            b"glyf" if changed => glyphs = Some(part),
            b"loca" if changed => {}
            b"hmtx" if changed => widths = Some(part),
            _ => {
                if out.insert(tag, part.to_vec()).is_some() {
                    return None;
                }
            }
        }
    }
    let mut lefts = None;
    if let Some(part) = glyphs {
        let (glyf, loca, long, sides) = letters_of(part)?;
        out.insert(*b"glyf", glyf);
        out.insert(*b"loca", loca);
        lefts = Some(sides);
        let head = out.get_mut(b"head")?;
        head.get_mut(50..52)?
            .copy_from_slice(&u16::from(long).to_be_bytes());
    }
    if let Some(part) = widths {
        let longs = usize::from(
            Reader {
                data: out.get(b"hhea")?,
                at: 34,
            }
            .u16()?,
        );
        let table = widths_of(part, longs, &lefts?)?;
        out.insert(*b"hmtx", table);
    }
    Some(out)
}

/// Puts back the distances at the left of the letters, which were left out
/// because the letters say them.
fn widths_of(part: &[u8], longs: usize, lefts: &[i16]) -> Option<Vec<u8>> {
    let mut r = Reader::new(part);
    let flags = r.u8()?;
    if longs == 0 || longs > lefts.len() {
        return None;
    }
    let widths: Vec<u16> = (0..longs).map(|_| r.u16()).collect::<Option<_>>()?;
    let mut sides = lefts.to_vec();
    for (range, kept) in [
        (0..longs, flags & 1 == 0),
        (longs..lefts.len(), flags & 2 == 0),
    ] {
        if kept {
            for side in &mut sides[range] {
                *side = r.i16()?;
            }
        }
    }
    let mut out = Vec::new();
    for (i, side) in sides.iter().enumerate() {
        if let Some(width) = widths.get(i) {
            out.extend(width.to_be_bytes());
        }
        out.extend(side.to_be_bytes());
    }
    Some(out)
}

/// One point of a letter: its place, and whether the line goes through it.
#[derive(Clone, Copy, PartialEq)]
struct Point {
    x: i16,
    y: i16,
    on: bool,
}

/// Writes one letter made of outlines into the table of letters.
fn put_letter(
    out: &mut Vec<u8>,
    outlines: &[Vec<Point>],
    hints: &[u8],
    bounds: Option<[i16; 4]>,
) -> Option<()> {
    let points: Vec<Point> = outlines.iter().flatten().copied().collect();
    if points.is_empty() {
        return Some(());
    }
    let of = |f: fn(&Point) -> i16| points.iter().map(f);
    let bounds = bounds.unwrap_or([
        of(|p| p.x).min()?,
        of(|p| p.y).min()?,
        of(|p| p.x).max()?,
        of(|p| p.y).max()?,
    ]);
    out.extend(i16::try_from(outlines.len()).ok()?.to_be_bytes());
    for n in bounds {
        out.extend(n.to_be_bytes());
    }
    let mut end = 0usize;
    for outline in outlines {
        end += outline.len();
        out.extend(u16::try_from(end.checked_sub(1)?).ok()?.to_be_bytes());
    }
    out.extend(u16::try_from(hints.len()).ok()?.to_be_bytes());
    out.extend(hints);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    let (mut x, mut y) = (0i32, 0i32);
    for point in &points {
        let mut flag = u8::from(point.on);
        for (to, from, list, short, same) in [
            (point.x, &mut x, &mut xs, 2u8, 16u8),
            (point.y, &mut y, &mut ys, 4, 32),
        ] {
            let step = i32::from(to) - *from;
            *from = i32::from(to);
            match step {
                0 => flag |= same,
                1..=255 => {
                    flag |= short | same;
                    list.push(step as u8);
                }
                -255..=-1 => {
                    flag |= short;
                    list.push(step.unsigned_abs() as u8);
                }
                _ => list.extend(i16::try_from(step).ok()?.to_be_bytes()),
            }
        }
        out.push(flag);
    }
    out.extend(xs);
    out.extend(ys);
    out.resize(out.len().next_multiple_of(4), 0);
    Some(())
}

/// Puts the letters of a font for web pages back into their table: the
/// table, the places of the letters in it, whether these take four bytes,
/// and how far each letter stands from its left edge.
#[allow(clippy::type_complexity)]
fn letters_of(part: &[u8]) -> Option<(Vec<u8>, Vec<u8>, bool, Vec<i16>)> {
    let mut r = Reader::new(part);
    r.u16()?;
    let overlaps = r.u16()? & 1 != 0;
    let count = r.u16()?;
    r.u16()?;
    let sizes: Vec<usize> = (0..7).map(|_| r.size()).collect::<Option<_>>()?;
    let mut streams = Vec::new();
    for size in &sizes {
        streams.push(Reader::new(r.take(*size)?));
    }
    let overlap = if overlaps {
        r.take(usize::from(count).div_ceil(8))?
    } else {
        &[]
    };
    let mut streams = streams.into_iter();
    let (mut contours, mut counts, mut flags, mut places, mut parts) = (
        streams.next()?,
        streams.next()?,
        streams.next()?,
        streams.next()?,
        streams.next()?,
    );
    let (mut boxes, mut hints) = (streams.next()?, streams.next()?);
    let marked = boxes.take(usize::from(count).div_ceil(32) * 4)?;
    let mut glyf: Vec<u8> = Vec::new();
    let mut starts = vec![0u32];
    let mut lefts = Vec::new();
    let mut total = 0usize;
    for n in 0..usize::from(count) {
        let bit = |list: &[u8]| list.get(n / 8).is_some_and(|b| b & (0x80 >> (n % 8)) != 0);
        let begin = glyf.len();
        let own = if bit(marked) {
            let mut sides = [0; 4];
            for side in &mut sides {
                *side = boxes.i16()?;
            }
            Some(sides)
        } else {
            None
        };
        let outlines = contours.i16()?;
        if outlines == 0 {
            if own.is_some() {
                return None;
            }
            lefts.push(0);
        } else if outlines < 0 {
            // A letter put together from others.
            let sides = own?;
            glyf.extend((-1i16).to_be_bytes());
            for side in sides {
                glyf.extend(side.to_be_bytes());
            }
            let mut hinted = false;
            loop {
                let word = parts.take(2)?;
                let flag = u16::from_be_bytes([word[0], word[1]]);
                let mut more = 2 + if flag & 1 != 0 { 4 } else { 2 };
                more += match flag {
                    f if f & 8 != 0 => 2,
                    f if f & 0x40 != 0 => 4,
                    f if f & 0x80 != 0 => 8,
                    _ => 0,
                };
                glyf.extend(word);
                glyf.extend(parts.take(more)?);
                hinted |= flag & 0x100 != 0;
                if flag & 0x20 == 0 {
                    break;
                }
            }
            if hinted {
                let len = places.short255()?;
                glyf.extend(len.to_be_bytes());
                glyf.extend(hints.take(usize::from(len))?);
            }
            glyf.resize(glyf.len().next_multiple_of(4), 0);
            lefts.push(sides[0]);
        } else {
            let (mut x, mut y) = (0i32, 0i32);
            let mut list: Vec<Vec<Point>> = Vec::new();
            let lens: Vec<u16> = (0..outlines)
                .map(|_| counts.short255())
                .collect::<Option<_>>()?;
            for len in lens {
                total += usize::from(len);
                if total > MAX_POINTS {
                    return None;
                }
                let mut outline = Vec::with_capacity(usize::from(len));
                for _ in 0..len {
                    let flag = flags.u8()?;
                    let (dx, dy) = step(flag & 0x7F, &mut places)?;
                    (x, y) = (x + dx, y + dy);
                    outline.push(Point {
                        x: i16::try_from(x).ok()?,
                        y: i16::try_from(y).ok()?,
                        on: flag & 0x80 == 0,
                    });
                }
                list.push(outline);
            }
            let len = places.short255()?;
            let hints = hints.take(usize::from(len))?;
            put_letter(&mut glyf, &list, hints, own)?;
            let least = list.iter().flatten().map(|p| p.x).min().unwrap_or(0);
            lefts.push(own.map_or(least, |b| b[0]));
            if bit(overlap) {
                // The first flag stands behind the ends and the hints.
                let at = begin + 10 + list.len() * 2 + 2 + hints.len();
                *glyf.get_mut(at)? |= 0x40;
            }
        }
        if glyf.len() > MAX_BYTES {
            return None;
        }
        starts.push(u32::try_from(glyf.len()).ok()?);
    }
    let loca = starts.iter().flat_map(|s| s.to_be_bytes()).collect();
    Some((glyf, loca, true, lefts))
}

/// The step from one point to the next: how it is written depends on the
/// flag.
fn step(flag: u8, r: &mut Reader) -> Option<(i32, i32)> {
    let f = i32::from(flag);
    let signed = |bit: i32, n: i32| if bit & 1 != 0 { n } else { -n };
    let mut byte = || r.u8().map(i32::from);
    Some(match f {
        0..10 => (0, signed(f, ((f & 14) << 7) + byte()?)),
        10..20 => (signed(f, (((f - 10) & 14) << 7) + byte()?), 0),
        20..84 => {
            let (b0, b1) = (f - 20, byte()?);
            (
                signed(f, 1 + (b0 & 0x30) + (b1 >> 4)),
                signed(f >> 1, 1 + ((b0 & 0x0C) << 2) + (b1 & 15)),
            )
        }
        84..120 => {
            let b0 = f - 84;
            let (b1, b2) = (byte()?, byte()?);
            (
                signed(f, 1 + ((b0 / 12) << 8) + b1),
                signed(f >> 1, 1 + (((b0 % 12) >> 2) << 8) + b2),
            )
        }
        120..124 => {
            let (b1, b2, b3) = (byte()?, byte()?, byte()?);
            (
                signed(f, (b1 << 4) + (b2 >> 4)),
                signed(f >> 1, ((b2 & 15) << 8) + b3),
            )
        }
        _ => {
            let (b1, b2, b3, b4) = (byte()?, byte()?, byte()?, byte()?);
            (signed(f, (b1 << 8) + b2), signed(f >> 1, (b3 << 8) + b4))
        }
    })
}

/// Takes down the outlines of a letter with quadratic curves.
#[derive(Default)]
struct Tracer {
    outlines: Vec<Vec<Point>>,
    now: Vec<Point>,
    last: (f64, f64),
    /// How far a curve may lie from the one it stands for.
    near: f64,
    points: usize,
    fault: bool,
}

impl Tracer {
    fn push(&mut self, x: f64, y: f64, on: bool) {
        self.points += 1;
        let fits = |n: f64| n.is_finite() && n.abs() <= 16_000.0;
        if !fits(x) || !fits(y) || self.points > MAX_POINTS {
            self.fault = true;
            return;
        }
        let point = Point {
            x: x.round() as i16,
            y: y.round() as i16,
            on,
        };
        if self.now.last() != Some(&point) {
            self.now.push(point);
        }
        if on {
            self.last = (x, y);
        }
    }

    fn finish(&mut self) {
        let mut outline = std::mem::take(&mut self.now);
        // The end meets the beginning by itself.
        if outline.len() > 1 && outline.first() == outline.last() {
            outline.pop();
        }
        if outline.len() > 1 {
            self.outlines.push(outline);
        }
    }
}

impl OutlinePen for Tracer {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish();
        self.push(x.into(), y.into(), true);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.push(x.into(), y.into(), true);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.push(cx.into(), cy.into(), false);
        self.push(x.into(), y.into(), true);
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let p = [
            self.last,
            (ax.into(), ay.into()),
            (bx.into(), by.into()),
            (x.into(), y.into()),
        ];
        // How much a cubic curve differs from quadratic ones goes by its
        // third derivative and falls with the third power of their number.
        let third =
            |f: fn(&(f64, f64)) -> f64| f(&p[3]) - 3.0 * f(&p[2]) + 3.0 * f(&p[1]) - f(&p[0]);
        let off = third(|q| q.0).hypot(third(|q| q.1)) * 3f64.sqrt() / 36.0;
        let n = (off / self.near).cbrt().ceil().clamp(1.0, 32.0);
        let steps = if n.is_finite() { n as u32 } else { 1 };
        let at = |t: f64| {
            let u = 1.0 - t;
            let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let sum = |f: fn(&(f64, f64)) -> f64| (0..4).map(|i| k[i] * f(&p[i])).sum::<f64>();
            (sum(|q| q.0), sum(|q| q.1))
        };
        let slope = |t: f64| {
            let u = 1.0 - t;
            let k = [u * u, 2.0 * u * t, t * t];
            let sum = |f: fn(&(f64, f64)) -> f64| {
                (0..3)
                    .map(|i| 3.0 * k[i] * (f(&p[i + 1]) - f(&p[i])))
                    .sum::<f64>()
            };
            (sum(|q| q.0), sum(|q| q.1))
        };
        let d = 1.0 / f64::from(steps);
        for i in 0..steps {
            let (t0, t1) = (f64::from(i) * d, f64::from(i + 1) * d);
            let (a, b) = (at(t0), at(t1));
            let (da, db) = (slope(t0), slope(t1));
            // The middle of the two handles a cubic piece would have.
            let mid = |a: f64, b: f64, da: f64, db: f64| (a + b) / 2.0 + (da - db) * d / 4.0;
            self.push(mid(a.0, b.0, da.0, db.0), mid(a.1, b.1, da.1, db.1), false);
            self.push(b.0, b.1, true);
        }
        self.last = p[3];
    }

    fn close(&mut self) {
        self.finish();
    }
}

/// Tables that speak of outlines or weights the new font does not have.
const GONE: &[[u8; 4]] = &[
    *b"CFF ", *b"CFF2", *b"VORG", *b"cvt ", *b"fpgm", *b"prep", *b"hdmx", *b"LTSH", *b"VDMX",
    *b"gasp", *b"DSIG", *b"fvar", *b"gvar", *b"avar", *b"cvar", *b"HVAR", *b"VVAR", *b"MVAR",
    *b"STAT", *b"EBDT", *b"EBLC", *b"EBSC", *b"CBDT", *b"CBLC", *b"sbix", *b"SVG ", *b"COLR",
    *b"CPAL",
];

/// Draws all letters anew: at one weight, and with quadratic curves.
fn redrawn(data: &[u8], tables: &Tables, weight: Option<f32>) -> Option<Tables> {
    let font = FontRef::new(data).ok()?;
    let location = font
        .axes()
        .location(weight.map(|w| ("wght", w)).as_slice().iter().copied());
    let at: LocationRef = (&location).into();
    let cubic = tables.contains_key(b"CFF ") || tables.contains_key(b"CFF2");
    let units = f64::from(
        Reader {
            data: tables.get(b"head")?,
            at: 18,
        }
        .u16()?,
    );
    let metrics = font.glyph_metrics(Size::unscaled(), at);
    let letters = font.outline_glyphs();
    let count = u16::try_from(metrics.glyph_count())
        .ok()
        .filter(|n| *n > 0)?;
    let (mut glyf, mut loca, mut hmtx) = (Vec::new(), Vec::new(), Vec::new());
    let mut all = 0usize;
    let mut most = (0u16, 0u16);
    let mut bounds = [i16::MAX, i16::MAX, i16::MIN, i16::MIN];
    let mut widest = 0u16;
    for n in 0..count {
        let id = GlyphId::new(n.into());
        loca.extend(u32::try_from(glyf.len()).ok()?.to_be_bytes());
        let mut tracer = Tracer {
            near: units / 1000.0 / 2.0,
            points: all,
            ..Tracer::default()
        };
        if let Some(letter) = letters.get(id) {
            let settings = DrawSettings::unhinted(Size::unscaled(), at);
            // A letter that cannot be drawn stays empty, as in Word.
            if letter.draw(settings, &mut tracer).is_err() {
                tracer.outlines.clear();
                tracer.now.clear();
            }
            tracer.finish();
        }
        if tracer.fault {
            return None;
        }
        all = tracer.points;
        if cubic {
            // The two kinds of fonts draw round letters in opposite
            // directions.
            for outline in &mut tracer.outlines {
                outline.reverse();
                // It still begins where the pen was set down, with a point
                // the line goes through.
                outline.rotate_right(1);
            }
        }
        let outlines = &tracer.outlines;
        let left = outlines.iter().flatten().map(|p| p.x).min().unwrap_or(0);
        for p in outlines.iter().flatten() {
            bounds = [
                bounds[0].min(p.x),
                bounds[1].min(p.y),
                bounds[2].max(p.x),
                bounds[3].max(p.y),
            ];
        }
        let points = outlines.iter().map(Vec::len).sum::<usize>();
        most = (
            most.0.max(u16::try_from(points).ok()?),
            most.1.max(u16::try_from(outlines.len()).ok()?),
        );
        put_letter(&mut glyf, outlines, &[], None)?;
        if glyf.len() > MAX_BYTES {
            return None;
        }
        let width = metrics.advance_width(id).unwrap_or(0.0);
        let width = width.round().clamp(0.0, 65_535.0) as u16;
        widest = widest.max(width);
        hmtx.extend(width.to_be_bytes());
        hmtx.extend(left.to_be_bytes());
    }
    loca.extend(u32::try_from(glyf.len()).ok()?.to_be_bytes());
    if bounds[0] > bounds[2] {
        bounds = [0; 4];
    }
    let mut out = tables.clone();
    out.retain(|tag, _| !GONE.contains(tag));
    let mut put = |tag: &[u8; 4], at: usize, n: u16| {
        let place = out.get_mut(tag)?.get_mut(at..at + 2)?;
        place.copy_from_slice(&n.to_be_bytes());
        Some(())
    };
    for (i, n) in bounds.into_iter().enumerate() {
        put(b"head", 36 + i * 2, n.cast_unsigned())?;
    }
    put(b"head", 50, 1)?;
    put(b"head", 52, 0)?;
    put(b"hhea", 10, widest)?;
    put(b"hhea", 34, count)?;
    let mut maxp = vec![0, 1, 0, 0];
    // Letters, points, outlines, the same for letters put together from
    // others, and the zones of hints.
    for n in [count, most.0, most.1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0] {
        maxp.extend(n.to_be_bytes());
    }
    out.insert(*b"maxp", maxp);
    out.insert(*b"glyf", glyf);
    out.insert(*b"loca", loca);
    out.insert(*b"hmtx", hmtx);
    Some(out)
}

/// Writes the names of a font anew: what the maker says about rights stays,
/// the family and the face are as given.
pub(crate) fn named(names: &[u8], family: &str, face: &str) -> Option<Vec<u8>> {
    let mut r = Reader::new(names);
    r.u16()?;
    let count = r.u16()?;
    let store = usize::from(r.u16()?);
    let mut list: BTreeMap<u16, Vec<u8>> = BTreeMap::new();
    for _ in 0..count.min(4096) {
        let (platform, encoding, language, kind) = (r.u16()?, r.u16()?, r.u16()?, r.u16()?);
        let (len, offset) = (usize::from(r.u16()?), usize::from(r.u16()?));
        // Rights, maker, licence.
        if (platform, encoding, language) == (3, 1, 0x409)
            && matches!(kind, 0 | 5 | 7..=9 | 11 | 13 | 14)
        {
            let at = store.checked_add(offset)?;
            if let Some(text) = names.get(at..at.checked_add(len)?) {
                list.entry(kind).or_insert_with(|| text.to_vec());
            }
        }
    }
    let utf16 =
        |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_be_bytes).collect() };
    let full = if face == "Regular" {
        family.to_owned()
    } else {
        format!("{family} {face}")
    };
    let plain: String = full
        .chars()
        .map(|c| if c == ' ' { '-' } else { c })
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(63)
        .collect();
    for (kind, text) in [
        (1, family),
        (2, face),
        (3, &full),
        (4, &full),
        (6, if plain.is_empty() { "Font" } else { &plain }),
    ] {
        list.insert(kind, utf16(text));
    }
    let (mut records, mut texts): (Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new());
    for (kind, text) in &list {
        for n in [
            3,
            1,
            0x409,
            *kind,
            u16::try_from(text.len()).ok()?,
            u16::try_from(texts.len()).ok()?,
        ] {
            records.extend(n.to_be_bytes());
        }
        texts.extend(text);
    }
    let mut out = Vec::new();
    let count = u16::try_from(list.len()).ok()?;
    for n in [0, count, 6 + count * 12] {
        out.extend(n.to_be_bytes());
    }
    out.extend(records);
    out.extend(texts);
    Some(out)
}

/// The same font under another name for its family.
pub(crate) fn renamed(data: &[u8], family: &str, face: &str) -> Option<Vec<u8>> {
    let mut tables = tables_at(data, 0)?;
    let names = named(tables.get(b"name")?, family, face)?;
    tables.insert(*b"name", names);
    assemble(&tables)
}

/// The weights a variable font is taken with: that of text, and bold.
fn weights(data: &[u8]) -> Option<Vec<(Option<f32>, bool)>> {
    let font = FontRef::new(data).ok()?;
    let Some(axis) = font.axes().iter().find(|a| a.tag() == "wght") else {
        return Some(vec![(None, false)]);
    };
    let (least, most) = (axis.min_value(), axis.max_value());
    let mut out = vec![(Some(400f32.clamp(least, most.max(least))), false)];
    if least < 600.0 && most >= 600.0 {
        out.push((Some(700f32.min(most)), true));
    }
    Some(out)
}

/// Marks a font as the bold one of its family, or as the plain one.
fn weighed(tables: &mut Tables, family: &str, bold: bool, weight: f32) -> Option<()> {
    let head = tables.get_mut(b"head")?.get_mut(44..46)?;
    let italic = head[1] & 2 != 0;
    head[1] = head[1] & !1 | u8::from(bold);
    let os2 = tables.get_mut(b"OS/2")?;
    let class = weight.round().clamp(1.0, 1000.0) as u16;
    os2.get_mut(4..6)?.copy_from_slice(&class.to_be_bytes());
    let look = os2.get_mut(62..64)?;
    let mut bits = u16::from_be_bytes([look[0], look[1]]) & !0x60;
    if bold {
        bits |= 0x20;
    } else if !italic {
        bits |= 0x40;
    }
    look.copy_from_slice(&bits.to_be_bytes());
    let face = match (bold, italic) {
        (false, false) => "Regular",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (true, true) => "Bold Italic",
    };
    let names = named(tables.get(b"name")?, family, face)?;
    tables.insert(*b"name", names);
    Some(())
}

/// All fonts a file holds, each in the plain form. `family` reads the name
/// of the family out of the table of names.
pub(crate) fn faces(
    data: &[u8],
    family: impl Fn(&[u8]) -> Option<String>,
) -> Result<Vec<Vec<u8>>, Fault> {
    let packed = || damaged("it cannot be unpacked");
    let singles: Vec<Tables> = match data.get(..4) {
        Some(b"wOFF") => vec![unpack(data).ok_or_else(packed)?],
        Some(b"wOF2") => vec![unpack2(data).ok_or_else(packed)?],
        Some(b"ttcf") => {
            let mut r = Reader { data, at: 8 };
            let count = r.size().ok_or_else(packed)?;
            if count == 0 || count > MAX_FACES {
                return Err((
                    format!(
                        "a collection holds 1 to {MAX_FACES} fonts here, and this one says {count}"
                    ),
                    WHOLE,
                ));
            }
            let mut out = Vec::new();
            let mut room = MAX_BYTES * 4;
            for _ in 0..count {
                let tables = r
                    .size()
                    .and_then(|at| tables_at(data, at))
                    .ok_or_else(packed)?;
                let size = tables.values().map(Vec::len).sum::<usize>();
                room = room
                    .checked_sub(size)
                    .ok_or_else(|| damaged("it is too large"))?;
                out.push(tables);
            }
            out
        }
        Some([0, 1, 0, 0] | b"true" | b"OTTO") => {
            // What is wrong with one that cannot be read is said when it is
            // looked at.
            let Some(tables) = tables_at(data, 0) else {
                return Ok(vec![data.to_vec()]);
            };
            let plain = |tag: &[u8; 4]| tables.contains_key(tag);
            if !plain(b"CFF ") && !plain(b"CFF2") && !plain(b"fvar") {
                return Ok(vec![data.to_vec()]);
            }
            vec![tables]
        }
        _ => return Err(("this is not a font".into(), WHOLE)),
    };
    let mut out = Vec::new();
    for tables in singles {
        let lost = || damaged("its letters cannot be read");
        let whole = assemble(&tables).ok_or_else(lost)?;
        let has = |tag: &[u8; 4]| tables.contains_key(tag);
        if has(b"fvar") {
            let name = tables
                .get(b"name")
                .and_then(|n| family(n))
                .ok_or_else(|| damaged("it does not say the name of its family"))?;
            for (weight, bold) in weights(&whole).ok_or_else(lost)? {
                let mut tables = redrawn(&whole, &tables, weight).ok_or_else(lost)?;
                let class = weight.unwrap_or(400.0);
                weighed(&mut tables, &name, bold, class).ok_or_else(lost)?;
                out.push(assemble(&tables).ok_or_else(lost)?);
            }
        } else if has(b"CFF ") || has(b"CFF2") {
            let tables = redrawn(&whole, &tables, None).ok_or_else(lost)?;
            out.push(assemble(&tables).ok_or_else(lost)?);
        } else {
            out.push(whole);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_stay_where_they_were() {
        // A quarter of a circle of 1000 units.
        let k = 552.284_7;
        let mut t = Tracer {
            near: 0.5,
            ..Tracer::default()
        };
        t.move_to(1000.0, 0.0);
        t.curve_to(1000.0, k, k, 1000.0, 0.0, 1000.0);
        t.line_to(0.0, 0.0);
        t.close();
        let outline = &t.outlines[0];
        assert!(!t.fault && outline.len() > 4);
        // Halfway along each piece the new curve is on the circle too.
        for three in outline.windows(3).filter(|w| w[0].on && !w[1].on) {
            let mid = |f: fn(&Point) -> i16| {
                (f64::from(f(&three[0])) + 2.0 * f64::from(f(&three[1])) + f64::from(f(&three[2])))
                    / 4.0
            };
            let radius = mid(|p| p.x).hypot(mid(|p| p.y));
            assert!((radius - 1000.0).abs() < 2.0, "{radius}");
        }
    }

    #[test]
    fn places_beyond_all_bounds_are_a_fault() {
        for x in [f32::NAN, f32::INFINITY, 1e9] {
            let mut t = Tracer::default();
            t.move_to(0.0, 0.0);
            t.curve_to(x, 0.0, 0.0, x, 1.0, 1.0);
            assert!(t.fault);
        }
    }

    #[test]
    fn steps_are_read_as_they_are_packed() {
        let at = |flag, bytes: &[u8]| step(flag, &mut Reader::new(bytes));
        assert_eq!(at(0, &[5]), Some((0, -5)));
        assert_eq!(at(3, &[5]), Some((0, 261)));
        assert_eq!(at(11, &[7]), Some((7, 0)));
        assert_eq!(at(23, &[0x21]), Some((3, 2)));
        assert_eq!(at(127, &[1, 0, 0, 9]), Some((256, 9)));
        assert_eq!(at(127, &[1, 0, 0]), None);
    }
}
