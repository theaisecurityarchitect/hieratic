//! Numbering patterns such as `1.`, `a)` or `1.1`, and how they become the
//! level texts of a Word numbering definition.

/// How a number is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counter {
    /// 1, 2, 3.
    Decimal,
    /// a, b, c.
    LowerLetter,
    /// A, B, C.
    UpperLetter,
    /// i, ii, iii.
    LowerRoman,
    /// I, II, III.
    UpperRoman,
}

impl Counter {
    fn from_char(c: char) -> Option<Self> {
        Some(match c {
            '1' => Self::Decimal,
            'a' => Self::LowerLetter,
            'A' => Self::UpperLetter,
            'i' => Self::LowerRoman,
            'I' => Self::UpperRoman,
            _ => return None,
        })
    }

    /// The Word name of the number format.
    pub fn fmt(self) -> &'static str {
        match self {
            Self::Decimal => "decimal",
            Self::LowerLetter => "lowerLetter",
            Self::UpperLetter => "upperLetter",
            Self::LowerRoman => "lowerRoman",
            Self::UpperRoman => "upperRoman",
        }
    }

    /// The name of the format in a field, after `\\*`.
    pub fn switch(self) -> &'static str {
        match self {
            Self::Decimal => "ARABIC",
            Self::LowerLetter => "alphabetic",
            Self::UpperLetter => "ALPHABETIC",
            Self::LowerRoman => "roman",
            Self::UpperRoman => "ROMAN",
        }
    }

    /// Writes `n` in this format, as Word would show it.
    pub fn format(self, n: u32) -> String {
        match self {
            Self::Decimal => n.to_string(),
            Self::LowerLetter | Self::UpperLetter => {
                if n == 0 {
                    return "0".into();
                }
                // Word repeats the letter: a … z, aa, bb, cc.
                let letter = (b'a' + ((n - 1) % 26) as u8) as char;
                let s: String =
                    std::iter::repeat_n(letter, ((n - 1) / 26 + 1).min(8) as usize).collect();
                if self == Self::UpperLetter {
                    s.to_ascii_uppercase()
                } else {
                    s
                }
            }
            Self::LowerRoman | Self::UpperRoman => {
                if n == 0 || n > 3999 {
                    return n.to_string();
                }
                const TABLE: &[(u32, &str)] = &[
                    (1000, "m"),
                    (900, "cm"),
                    (500, "d"),
                    (400, "cd"),
                    (100, "c"),
                    (90, "xc"),
                    (50, "l"),
                    (40, "xl"),
                    (10, "x"),
                    (9, "ix"),
                    (5, "v"),
                    (4, "iv"),
                    (1, "i"),
                ];
                let mut n = n;
                let mut s = String::new();
                for (value, sign) in TABLE {
                    while n >= *value {
                        s.push_str(sign);
                        n -= value;
                    }
                }
                if self == Self::UpperRoman {
                    s.to_ascii_uppercase()
                } else {
                    s
                }
            }
        }
    }
}

/// A parsed numbering pattern: counting signs with the text before each, and
/// the text after the last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    pieces: Vec<(String, Counter)>,
    suffix: String,
}

impl Pattern {
    /// Parses a pattern. The signs `1`, `a`, `A`, `i` and `I` count;
    /// everything else is text.
    pub fn parse(s: &str) -> Result<Self, String> {
        if s.chars().count() > 40 {
            return Err("a numbering pattern has at most 40 characters".into());
        }
        if s.chars().any(|c| c.is_control() || c == '%') {
            return Err("a numbering pattern cannot contain \"%\" or control characters".into());
        }
        let mut pieces = Vec::new();
        let mut text = String::new();
        for c in s.chars() {
            match Counter::from_char(c) {
                Some(counter) => pieces.push((std::mem::take(&mut text), counter)),
                None => text.push(c),
            }
        }
        if pieces.is_empty() {
            return Err("a numbering pattern needs a counting sign: 1, a, A, i or I".into());
        }
        if pieces.len() > 9 {
            return Err("a numbering pattern has at most 9 counting signs".into());
        }
        Ok(Self {
            pieces,
            suffix: text,
        })
    }

    /// How many counting signs the pattern has.
    pub fn signs(&self) -> usize {
        self.pieces.len()
    }

    /// The text before the first number, and the text after the last one.
    pub fn around(&self) -> (&str, &str) {
        (
            self.pieces.first().map_or("", |(text, _)| text),
            &self.suffix,
        )
    }

    /// The text before the number of `level` (from 0) and its format. Levels
    /// beyond the pattern repeat its last sign.
    fn piece(&self, level: usize) -> (&str, Counter) {
        match self.pieces.get(level) {
            Some((prefix, counter)) => (prefix, *counter),
            None => {
                let (prefix, counter) = &self.pieces[self.pieces.len() - 1];
                // With one sign only, as in "1.", the text after it also
                // separates the levels: 1.1.1.
                if self.pieces.len() == 1 {
                    (&self.suffix, *counter)
                } else {
                    (prefix, *counter)
                }
            }
        }
    }

    /// The format of the numbers of `level` (from 0).
    pub fn counter(&self, level: usize) -> Counter {
        self.piece(level).1
    }

    /// The level text for Word: `%1` stands for the number of the first
    /// level. With `full`, the numbers of the levels above are shown too.
    pub fn level_text(&self, level: usize, full: bool) -> String {
        let mut out = String::new();
        if full {
            for l in 0..=level {
                out.push_str(self.piece(l).0);
                out.push('%');
                out.push_str(&(l + 1).to_string());
            }
        } else {
            let prefix = if level < self.pieces.len() {
                self.pieces[level].0.as_str()
            } else {
                self.pieces[self.pieces.len() - 1].0.as_str()
            };
            // Without the levels above, the text between the signs would
            // dangle: of ".1" in "1.1" only the number is kept.
            if level == 0 || self.pieces.len() == 1 {
                out.push_str(&self.pieces[0].0);
            } else if !prefix
                .chars()
                .all(|c| matches!(c, '.' | '-' | ' ' | ':' | '/'))
            {
                out.push_str(prefix);
            }
            out.push('%');
            out.push_str(&(level + 1).to_string());
        }
        out.push_str(&self.suffix);
        out
    }

    /// Writes the numbers of one entry as Word would show them, for tables
    /// of contents that are filled in before Word opens the document.
    pub fn display(&self, numbers: &[u32]) -> String {
        let mut out = String::new();
        for (l, n) in numbers.iter().enumerate() {
            let (prefix, counter) = self.piece(l);
            out.push_str(prefix);
            out.push_str(&counter.format(*n));
        }
        out.push_str(&self.suffix);
        out
    }
}

/// The numbers alone, as Word takes them over into a caption: without the text
/// before the first and behind the last.
impl Pattern {
    pub fn bare(&self, numbers: &[u32]) -> String {
        let mut out = String::new();
        for (l, n) in numbers.iter().enumerate() {
            let (prefix, counter) = self.piece(l);
            if l > 0 {
                out.push_str(prefix);
            }
            out.push_str(&counter.format(*n));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_texts() {
        let p = Pattern::parse("1.1").unwrap();
        assert_eq!(p.level_text(0, true), "%1");
        assert_eq!(p.level_text(1, true), "%1.%2");
        assert_eq!(p.level_text(3, true), "%1.%2.%3.%4");
        let p = Pattern::parse("1.").unwrap();
        assert_eq!(p.level_text(0, false), "%1.");
        assert_eq!(p.level_text(1, false), "%2.");
        assert_eq!(p.level_text(2, true), "%1.%2.%3.");
        let p = Pattern::parse("(a)").unwrap();
        assert_eq!(p.level_text(0, false), "(%1)");
        assert_eq!(p.level_text(1, false), "(%2)");
        let p = Pattern::parse("§ 1.a)").unwrap();
        assert_eq!(p.level_text(0, true), "§ %1)");
        assert_eq!(p.level_text(1, true), "§ %1.%2)");
        assert_eq!(p.counter(1), Counter::LowerLetter);
        assert_eq!(p.counter(5), Counter::LowerLetter);
    }

    #[test]
    fn display_matches_word() {
        let p = Pattern::parse("1.a)").unwrap();
        assert_eq!(p.display(&[2, 3]), "2.c)");
        assert_eq!(Counter::UpperRoman.format(1994), "MCMXCIV");
        assert_eq!(Counter::LowerLetter.format(27), "aa");
        assert_eq!(Counter::LowerLetter.format(26), "z");
    }

    #[test]
    fn refuses_bad_patterns() {
        assert!(Pattern::parse("").is_err());
        assert!(Pattern::parse("--").is_err());
        assert!(Pattern::parse("%1").is_err());
        assert!(Pattern::parse(&"1".repeat(10)).is_err());
        assert!(Pattern::parse(&"x".repeat(41)).is_err());
    }
}
