//! The ZIP container of an Office file: a writer that gives the same bytes
//! for the same input, and a reader for archives that may be hostile.
//!
//! Only what Office files need is here: stored and deflated entries, no
//! ZIP64, no encryption, no archives in several parts.

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
/// 1 January 1980, the earliest date ZIP knows. A fixed date keeps the
/// output the same from run to run.
const DOS_DATE: u16 = 0x0021;

/// The CRC-32 of `data`, as ZIP uses it.
pub fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    let mut c = 0xFFFF_FFFFu32;
    for b in data {
        c = TABLE[((c ^ u32::from(*b)) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

struct Written {
    name: String,
    crc: u32,
    packed: u32,
    size: u32,
    method: u16,
    offset: u32,
}

/// Writes a ZIP archive into memory.
#[derive(Default)]
pub struct ZipWriter {
    out: Vec<u8>,
    entries: Vec<Written>,
    names: std::collections::BTreeSet<String>,
    /// The most bytes the files may have together before compression.
    /// Zero stands for no limit of its own.
    pub max_bytes: usize,
    total: usize,
}

fn u16le(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn u32le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

impl ZipWriter {
    /// An empty archive.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file. Fails if the archive would outgrow what ZIP without
    /// ZIP64 can hold, or if the name is taken.
    pub fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        if !self.names.insert(name.to_owned()) {
            return Err(format!("the archive already has a file named {name}"));
        }
        self.total = self.total.saturating_add(data.len());
        if self.max_bytes != 0 && self.total > self.max_bytes {
            return Err(format!(
                "the file would be larger than {} bytes",
                self.max_bytes
            ));
        }
        if self.entries.len() >= 65_000 {
            return Err("the archive has too many files".into());
        }
        let size = u32::try_from(data.len()).map_err(|_| "a file is too large".to_owned())?;
        let deflated = compress_to_vec(data, 6);
        let (method, body): (u16, &[u8]) = if deflated.len() < data.len() {
            (8, &deflated)
        } else {
            (0, data)
        };
        let offset =
            u32::try_from(self.out.len()).map_err(|_| "the archive is too large".to_owned())?;
        if u64::from(offset) + body.len() as u64 + 1024 > u64::from(u32::MAX) {
            return Err("the archive is too large".into());
        }
        let crc = crc32(data);
        let out = &mut self.out;
        u32le(out, LOCAL);
        u16le(out, 20);
        u16le(out, 0);
        u16le(out, method);
        u16le(out, 0);
        u16le(out, DOS_DATE);
        u32le(out, crc);
        u32le(out, body.len() as u32);
        u32le(out, size);
        u16le(out, name.len() as u16);
        u16le(out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(body);
        self.entries.push(Written {
            name: name.to_owned(),
            crc,
            packed: body.len() as u32,
            size,
            method,
            offset,
        });
        Ok(())
    }

    /// Ends the archive and gives its bytes.
    pub fn finish(mut self) -> Result<Vec<u8>, String> {
        let start =
            u32::try_from(self.out.len()).map_err(|_| "the archive is too large".to_owned())?;
        let out = &mut self.out;
        for e in &self.entries {
            u32le(out, CENTRAL);
            u16le(out, 20);
            u16le(out, 20);
            u16le(out, 0);
            u16le(out, e.method);
            u16le(out, 0);
            u16le(out, DOS_DATE);
            u32le(out, e.crc);
            u32le(out, e.packed);
            u32le(out, e.size);
            u16le(out, e.name.len() as u16);
            u16le(out, 0);
            u16le(out, 0);
            u16le(out, 0);
            u16le(out, 0);
            u32le(out, 0);
            u32le(out, e.offset);
            out.extend_from_slice(e.name.as_bytes());
        }
        let size = u32::try_from(out.len() - start as usize)
            .map_err(|_| "the archive is too large".to_owned())?;
        // Without ZIP64 the whole archive stays under 4 GiB, its list of
        // files and the end record included.
        if out.len() as u64 + 22 > u64::from(u32::MAX) {
            return Err("the archive is too large".into());
        }
        u32le(out, END);
        u16le(out, 0);
        u16le(out, 0);
        u16le(out, self.entries.len() as u16);
        u16le(out, self.entries.len() as u16);
        u32le(out, size);
        u32le(out, start);
        u16le(out, 0);
        Ok(self.out)
    }
}

/// Limits for reading an archive that may be hostile.
#[derive(Debug, Clone, Copy)]
pub struct ZipLimits {
    /// The most files.
    pub max_entries: usize,
    /// The most bytes one file may unpack to.
    pub max_entry_bytes: usize,
    /// The most bytes all files together may unpack to.
    pub max_total_bytes: usize,
}

impl Default for ZipLimits {
    fn default() -> Self {
        Self {
            max_entries: 4096,
            max_entry_bytes: 64 << 20,
            max_total_bytes: 256 << 20,
        }
    }
}

/// A file of an archive, unpacked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name, with `/` between folders.
    pub name: String,
    /// The content.
    pub data: Vec<u8>,
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn u16(&mut self) -> Result<u16, String> {
        let b = self
            .data
            .get(self.pos..self.pos + 2)
            .ok_or("the archive is cut off")?;
        self.pos += 2;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self
            .data
            .get(self.pos..self.pos + 4)
            .ok_or("the archive is cut off")?;
        self.pos += 4;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn bytes(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.pos.checked_add(n).ok_or("the archive is cut off")?;
        let b = self
            .data
            .get(self.pos..end)
            .ok_or("the archive is cut off")?;
        self.pos = end;
        Ok(b)
    }
}

/// Whether a name is safe to use as a part name: relative, with `/` between
/// folders, no `..`, no drive, no control characters.
pub fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 260
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains(':')
        && !name.chars().any(char::is_control)
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Unpacks an archive. Every file is checked against its checksum.
pub fn read(data: &[u8], limits: ZipLimits) -> Result<Vec<Entry>, String> {
    if data.len() < 22 {
        return Err("this is not a ZIP archive".into());
    }
    // The end record is at the very end, before a comment of up to 64 KiB.
    let floor = data.len().saturating_sub(22 + 65_535);
    let mut at = data.len() - 22;
    loop {
        if data[at..at + 4] == END.to_le_bytes() {
            break;
        }
        if at == floor {
            return Err("this is not a ZIP archive".into());
        }
        at -= 1;
    }
    let mut c = Cursor { data, pos: at + 4 };
    let disk = c.u16()?;
    let cd_disk = c.u16()?;
    let here = c.u16()?;
    let count = c.u16()?;
    let cd_size = c.u32()?;
    let cd_start = c.u32()?;
    if disk != 0 || cd_disk != 0 || here != count {
        return Err("archives in several parts are not accepted".into());
    }
    if count == 0xFFFF || cd_start == u32::MAX || cd_size == u32::MAX {
        return Err("ZIP64 archives are not accepted".into());
    }
    if usize::from(count) > limits.max_entries {
        return Err(format!(
            "the archive has more than {} files",
            limits.max_entries
        ));
    }
    // Counted in 64 bits, so that the sum cannot wrap where `usize` is
    // 32 bits wide.
    let cd_end = u64::from(cd_start) + u64::from(cd_size);
    if cd_end > at as u64 {
        return Err("the archive is damaged".into());
    }
    let cd_end = cd_end as usize;
    let mut c = Cursor {
        data,
        pos: cd_start as usize,
    };
    let mut out: Vec<Entry> = Vec::with_capacity(usize::from(count));
    let mut total = 0usize;
    for _ in 0..count {
        if c.u32()? != CENTRAL {
            return Err("the archive is damaged".into());
        }
        c.u16()?;
        c.u16()?;
        let flags = c.u16()?;
        let method = c.u16()?;
        c.u32()?;
        let crc = c.u32()?;
        let packed = c.u32()? as usize;
        let size = c.u32()? as usize;
        let name_len = usize::from(c.u16()?);
        let extra_len = usize::from(c.u16()?);
        let comment_len = usize::from(c.u16()?);
        c.u16()?;
        c.u16()?;
        c.u32()?;
        let offset = c.u32()? as usize;
        let name = std::str::from_utf8(c.bytes(name_len)?)
            .map_err(|_| "a file name is not UTF-8".to_owned())?
            .to_owned();
        c.bytes(extra_len + comment_len)?;
        // The list of files ends where the archive says it does.
        if c.pos > cd_end {
            return Err("the archive is damaged".into());
        }
        if flags & 0x0001 != 0 {
            return Err("encrypted archives are not accepted".into());
        }
        if packed == u32::MAX as usize || size == u32::MAX as usize {
            return Err("ZIP64 archives are not accepted".into());
        }
        // Folders have no content and are not needed.
        if name.ends_with('/') && size == 0 {
            continue;
        }
        if !safe_name(&name) {
            return Err("a file name in the archive is not safe".into());
        }
        if out.iter().any(|e| e.name.eq_ignore_ascii_case(&name)) {
            return Err("a file name is in the archive twice".into());
        }
        if size > limits.max_entry_bytes {
            return Err(format!(
                "a file unpacks to more than {} bytes",
                limits.max_entry_bytes
            ));
        }
        total = total.saturating_add(size);
        if total > limits.max_total_bytes {
            return Err(format!(
                "the archive unpacks to more than {} bytes",
                limits.max_total_bytes
            ));
        }
        // The local header repeats the lengths of the name and extra field.
        let mut l = Cursor { data, pos: offset };
        if l.u32()? != LOCAL {
            return Err("the archive is damaged".into());
        }
        l.bytes(22)?;
        let skip = usize::from(l.u16()?) + usize::from(l.u16()?);
        l.bytes(skip)?;
        let body = l.bytes(packed)?;
        let unpacked = match method {
            0 if packed == size => body.to_vec(),
            8 => decompress_to_vec_with_limit(body, size)
                .map_err(|_| "a file in the archive cannot be unpacked".to_owned())?,
            0 => return Err("the archive is damaged".into()),
            _ => return Err("the archive uses a compression that is not accepted".into()),
        };
        if unpacked.len() != size || crc32(&unpacked) != crc {
            return Err("a file in the archive fails its checksum".into());
        }
        out.push(Entry {
            name,
            data: unpacked,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_of_known_text() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn round_trip() {
        let mut w = ZipWriter::new();
        w.add("a.txt", b"hello").unwrap();
        w.add("dir/b.xml", "x".repeat(10_000).as_bytes()).unwrap();
        assert!(w.add("a.txt", b"again").is_err());
        let bytes = w.finish().unwrap();
        let entries = read(&bytes, ZipLimits::default()).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].data, b"hello");
        assert_eq!(entries[1].name, "dir/b.xml");
        assert_eq!(entries[1].data.len(), 10_000);
        assert!(bytes.len() < 2_000, "deflate should shrink repeated text");
    }

    #[test]
    fn limits_are_reached() {
        let mut w = ZipWriter::new();
        w.add("a", &vec![0u8; 100_000]).unwrap();
        w.add("b", &vec![0u8; 100_000]).unwrap();
        let bytes = w.finish().unwrap();
        let small = ZipLimits {
            max_entry_bytes: 50_000,
            ..ZipLimits::default()
        };
        assert!(read(&bytes, small).unwrap_err().contains("unpacks to more"));
        let total = ZipLimits {
            max_total_bytes: 150_000,
            ..ZipLimits::default()
        };
        assert!(read(&bytes, total).unwrap_err().contains("archive unpacks"));
        let few = ZipLimits {
            max_entries: 1,
            ..ZipLimits::default()
        };
        assert!(read(&bytes, few).unwrap_err().contains("more than 1 files"));
    }

    #[test]
    fn refuses_unsafe_names_and_damage() {
        for name in ["../x", "/abs", "a\\b", "c:x", "a//b", "a/./b"] {
            assert!(!safe_name(name), "{name}");
        }
        let mut w = ZipWriter::new();
        w.add("../evil", b"x").unwrap();
        let bytes = w.finish().unwrap();
        assert!(read(&bytes, ZipLimits::default()).is_err());

        let mut w = ZipWriter::new();
        w.add("ok", b"some text that is long enough").unwrap();
        let mut bytes = w.finish().unwrap();
        bytes[32] ^= 0xFF;
        assert!(read(&bytes, ZipLimits::default()).is_err());
        assert!(read(b"not a zip at all, not a zip", ZipLimits::default()).is_err());
        // Any cut of a good archive is refused without a panic.
        let mut w = ZipWriter::new();
        w.add("ok", b"text").unwrap();
        let good = w.finish().unwrap();
        for cut in 0..good.len() {
            let _ = read(&good[..cut], ZipLimits::default());
        }
    }
}
