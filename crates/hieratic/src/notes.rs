//! What a picture says about the one who took it: the place, the camera,
//! the time, the program, words and small copies of the picture. None of it
//! is shown, and none of it should go into a document unasked.
//!
//! Only what surrounds the picture is taken out; its data stays as it is.

/// The picture without such notes, or `None` if it has none or is not made
/// as it should be; then it stays as it is.
pub fn without_notes(data: &[u8]) -> Option<Vec<u8>> {
    let out = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(data)
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        jpeg(data)
    } else if data.starts_with(b"GIF8") {
        gif(data)
    } else {
        None
    }?;
    (out.len() != data.len() || out != data).then_some(out)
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
        if *data.get(at)? != 0xFF {
            return None;
        }
        while *data.get(at + 1)? == 0xFF {
            at += 1;
        }
        let marker = data[at + 1];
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
            0xE1 | 0xE3..=0xED | 0xEF | 0xFE => false,
            _ => true,
        };
        if keep {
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
                .position(|w| w[0] == 0xFF && !matches!(w[1], 0 | 0xFF | 0xD0..=0xD7))?;
            out.extend_from_slice(&rest[..end]);
            at += end;
        }
    }
}

/// The parts of a PNG that have to do with how it looks, besides those every
/// reader must know.
const PNG_LOOK: &[&[u8; 4]] = &[
    b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"cICP", b"mDCV", b"cLLI", b"sBIT", b"bKGD",
    b"pHYs", b"sPLT", b"hIST", b"acTL", b"fcTL", b"fdAT",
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
        if kind[0].is_ascii_uppercase() || PNG_LOOK.contains(&kind) {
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
                let keep = matches!(label, 0x01 | 0xF9) || (label == 0xFF && repeats);
                (blocks(at + 2)?, keep)
            }
            _ => return None,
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
    fn damaged_pictures_stay_as_they_are() {
        for whole in [
            photo(6),
            solid_png(3, 3, [0; 4]),
            b"GIF89a\x01\0\x01\0\x80\0\0".to_vec(),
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
