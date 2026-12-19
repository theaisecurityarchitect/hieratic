//! The ZIP container of an Office file: a writer that gives the same bytes
//! for the same input, and a reader for archives that may be hostile.
//!
//! The work is done by `kheru-ooxml`, which the projects share. Here stand
//! the limits and the rules for names that Word documents need on top.

use kheru_ooxml::Error;
pub use kheru_ooxml::zip::{Entry, crc32};

/// Writes a ZIP archive into memory.
#[derive(Default)]
pub struct ZipWriter {
    inner: kheru_ooxml::zip::Writer,
    /// The most bytes the files may have together before compression.
    /// Zero stands for no limit of its own.
    pub max_bytes: usize,
    total: usize,
}

impl ZipWriter {
    /// An empty archive.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file. Fails if the archive would outgrow what ZIP without
    /// ZIP64 can hold, or if the name is taken or not safe.
    pub fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        self.total = self.total.saturating_add(data.len());
        if self.max_bytes != 0 && self.total > self.max_bytes {
            return Err(format!(
                "the file would be larger than {} bytes",
                self.max_bytes
            ));
        }
        self.inner.add(name, data).map_err(said)
    }

    /// Ends the archive and gives its bytes.
    pub fn finish(self) -> Result<Vec<u8>, String> {
        self.inner.finish().map_err(said)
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

/// The archive without what a mail server or a download put behind it. The
/// record at its end says where that is.
fn trimmed(data: &[u8]) -> &[u8] {
    const MOST: usize = 4096;
    const RECORD: usize = 22;
    let from = data
        .len()
        .saturating_sub(RECORD + usize::from(u16::MAX) + MOST);
    let mut shorter = None;
    for (i, _) in data[from..]
        .windows(RECORD)
        .enumerate()
        .rev()
        .filter(|(_, w)| w.starts_with(b"PK\x05\x06"))
    {
        let at = from + i;
        let comment = usize::from(u16::from_le_bytes([data[at + 20], data[at + 21]]));
        let end = at + RECORD + comment;
        if end == data.len() {
            return data;
        }
        if end < data.len() && data.len() - end <= MOST && shorter.is_none() {
            shorter = Some(end);
        }
    }
    shorter.map_or(data, |end| &data[..end])
}

/// Unpacks an archive. Every file is checked against its checksum.
pub fn read(data: &[u8], limits: ZipLimits) -> Result<Vec<Entry>, String> {
    let data = trimmed(data);
    let bounds = kheru_ooxml::Limits {
        // Whoever hands over the bytes has bounded them.
        max_archive_bytes: u64::MAX,
        max_entries: limits.max_entries,
        max_part_bytes: limits.max_entry_bytes as u64,
        max_total_bytes: limits.max_total_bytes as u64,
        ..kheru_ooxml::Limits::default()
    };
    let entries = kheru_ooxml::zip::read(data, &bounds).map_err(said)?;
    if entries.iter().any(|e| !safe_name(&e.name)) {
        return Err("a file name in the archive is not safe".into());
    }
    Ok(entries)
}

/// What went wrong, as a message.
fn said(error: Error) -> String {
    match error {
        // It can hold a name from the archive, which may be long.
        Error::Zip(message) if message.chars().count() > 200 => {
            let mut short: String = message.chars().take(200).collect();
            short.push('…');
            short
        }
        Error::Zip(message) => message,
        other => other.to_string(),
    }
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
        // A little behind the end does no harm.
        for tail in [&b"\0"[..], b"\r\n", &[0; 4096]] {
            let longer = [&bytes[..], tail].concat();
            assert_eq!(read(&longer, ZipLimits::default()).unwrap().len(), 2);
        }
        let longer = [&bytes[..], &[0; 5000]].concat();
        assert!(read(&longer, ZipLimits::default()).is_err());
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
        assert!(
            read(&bytes, small)
                .unwrap_err()
                .contains("one file of the archive (limit 50000)")
        );
        let total = ZipLimits {
            max_total_bytes: 150_000,
            ..ZipLimits::default()
        };
        assert!(
            read(&bytes, total)
                .unwrap_err()
                .contains("all files of the archive (limit 150000)")
        );
        let few = ZipLimits {
            max_entries: 1,
            ..ZipLimits::default()
        };
        assert!(
            read(&bytes, few)
                .unwrap_err()
                .contains("entries in the archive (limit 1)")
        );
    }

    #[test]
    fn refuses_unsafe_names_and_damage() {
        for name in ["../x", "/abs", "a\\b", "c:x", "a//b", "a/./b"] {
            assert!(!safe_name(name), "{name}");
        }
        let mut w = ZipWriter::new();
        assert!(w.add("../evil", b"x").is_err());
        // Names the shared reader allows, and one it does not; the length
        // stays, so the archive itself is sound.
        for bad in ["c:/evil", "../evil", "\u{202e}/\n\n/"] {
            let mut w = ZipWriter::new();
            w.add("abcdefg", b"x").unwrap();
            let mut bytes = w.finish().unwrap();
            for at in 0..bytes.len() - 7 {
                if &bytes[at..at + 7] == b"abcdefg" {
                    bytes[at..at + 7].copy_from_slice(bad.as_bytes());
                }
            }
            let message = read(&bytes, ZipLimits::default()).unwrap_err();
            assert!(message.contains("name"), "{message}");
            assert!(!message.chars().any(crate::decode::steers), "{message}");
        }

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
