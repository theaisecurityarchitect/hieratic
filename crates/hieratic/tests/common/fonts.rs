//! Fonts made for the tests.

/// What a font of the tests is like.
#[derive(Clone)]
pub struct Made {
    pub family: String,
    pub look: u16,
    pub rights: u16,
    pub leave_out: &'static str,
    pub more: Option<&'static [u8; 4]>,
    /// The encoding of its name.
    pub encoding: u16,
    /// The first 32 code pages.
    pub pages: u32,
    /// The whole table of names, in place of one with the family.
    pub names: Option<Vec<u8>>,
}

impl Made {
    pub fn new(family: &str) -> Self {
        Self {
            family: family.into(),
            look: 0x40,
            rights: 0,
            leave_out: "",
            more: None,
            encoding: 1,
            pages: 1,
            names: None,
        }
    }

    /// A font with the tables a font has, without letters.
    pub fn font(&self) -> Vec<u8> {
        let mut head = vec![0; 54];
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        let mut os2 = vec![0; 96];
        os2[1] = 4;
        os2[8..10].copy_from_slice(&self.rights.to_be_bytes());
        os2[32..42].copy_from_slice(&[2, 11, 6, 4, 2, 2, 2, 2, 2, 4]);
        os2[45] = 3;
        os2[62..64].copy_from_slice(&self.look.to_be_bytes());
        os2[78..82].copy_from_slice(&self.pages.to_be_bytes());
        let text: Vec<u8> = self
            .family
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        let mut name = vec![0, 0, 0, 1, 0, 18];
        for n in [3, self.encoding, 0x409, 1, text.len() as u16, 0] {
            name.extend(n.to_be_bytes());
        }
        name.extend(text);
        let mut tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
            (b"OS/2", os2),
            (b"cmap", vec![0; 8]),
            (b"glyf", vec![0; 8]),
            (b"head", head),
            (b"hhea", vec![0; 36]),
            (b"hmtx", vec![0; 8]),
            (b"loca", vec![0; 8]),
            (b"maxp", vec![0; 32]),
            (b"name", self.names.clone().unwrap_or(name)),
            (b"post", vec![0; 32]),
        ];
        tables.retain(|(t, _)| *t != self.leave_out.as_bytes());
        tables.extend(self.more.map(|t| (t, vec![0; 4])));
        let mut out = vec![0, 1, 0, 0, 0, tables.len() as u8, 0, 0, 0, 0, 0, 0];
        let mut at = 12 + tables.len() * 16;
        for (tag, data) in &tables {
            out.extend(*tag);
            out.extend([0; 4]);
            out.extend((at as u32).to_be_bytes());
            out.extend((data.len() as u32).to_be_bytes());
            at += data.len();
        }
        for (_, data) in &tables {
            out.extend(data);
        }
        out
    }
}
