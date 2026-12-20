//! Numbering patterns such as `1.`, `a)` or `1.1`, and how they become the
//! level texts of a Word numbering definition.

/// How a number is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counter {
    /// 1, 2, 3.
    Decimal,
    /// Digits, at least so many: 01, or 001 and up to five.
    Zeros(u8),
    /// a, b, c.
    LowerLetter,
    /// A, B, C.
    UpperLetter,
    /// i, ii, iii.
    LowerRoman,
    /// I, II, III.
    UpperRoman,
    /// \*, †, ‡, §.
    Symbols,
    /// α, β, γ.
    LowerGreek,
    /// Α, Β, Γ.
    UpperGreek,
    /// The Hebrew letters as numbers.
    Hebrew,
    /// The Arabic letters in the order of numbers.
    Abjad,
    /// The digits of Hindi.
    Hindi,
    /// The Chinese numbers of every day.
    Chinese,
    /// Those on cheques.
    ChineseFormal,
    /// The katakana in the order of the syllables.
    Katakana,
    /// The katakana in the order of the old poem.
    Iroha,
    /// The Korean consonants.
    Jamo,
    /// The Korean syllables.
    Hangul,
    /// Numbers in a circle.
    Circled,
}

const ABJAD: &str = "أبجدهوزحطيكلمنسعفصقرشتثخذضظغ";
const KATAKANA: &str =
    "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン";
const IROHA: &str = "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセスン";
const JAMO: &str = "ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ";
const HANGUL: &str = "가나다라마바사아자차카타파하";

impl Counter {
    /// The counting sign of a pattern. Zeros before a `1` are read there.
    fn from_char(c: char) -> Option<Self> {
        Some(match c {
            '1' => Self::Decimal,
            'a' => Self::LowerLetter,
            'A' => Self::UpperLetter,
            'i' => Self::LowerRoman,
            'I' => Self::UpperRoman,
            '*' => Self::Symbols,
            'α' => Self::LowerGreek,
            'Α' => Self::UpperGreek,
            'א' => Self::Hebrew,
            'أ' | 'ا' => Self::Abjad,
            '१' => Self::Hindi,
            '一' => Self::Chinese,
            '壹' => Self::ChineseFormal,
            'ア' => Self::Katakana,
            'イ' => Self::Iroha,
            'ㄱ' => Self::Jamo,
            '가' => Self::Hangul,
            '①' => Self::Circled,
            _ => return None,
        })
    }

    /// A counting sign of Medu that Word has no format for, and what to
    /// take instead.
    fn unknown(c: char) -> Option<&'static str> {
        Some(match c {
            'あ' => "Word counts in katakana only: write \"ア\"",
            'い' => "Word counts in katakana only: write \"イ\"",
            '⓵' => "Word has single circles only: write \"①\"",
            '١' | '۱' => {
                "Word has no such format: write \"1\", which Word can show in these digits by its settings, or \"أ\" for letters"
            }
            '১' | 'ক' => "Word has no numbers in Bengali: write \"1\"",
            _ => return None,
        })
    }

    /// A counter written alone, such as `"i"`, `"001"` or `"lower_roman"`.
    pub fn parse(s: &str) -> Option<Self> {
        let mut chars = s.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            return Self::from_char(c);
        }
        if let Some(zeros) = s.strip_suffix('1')
            && (1..=4).contains(&zeros.len())
            && zeros.bytes().all(|b| b == b'0')
        {
            return Some(Self::Zeros(s.len() as u8));
        }
        Some(
            match s.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
                "decimal" | "arabic" => Self::Decimal,
                "lower_roman" | "roman" => Self::LowerRoman,
                "upper_roman" => Self::UpperRoman,
                "lower_letter" => Self::LowerLetter,
                "upper_letter" => Self::UpperLetter,
                "symbols" | "chicago" => Self::Symbols,
                "lower_greek" | "greek" => Self::LowerGreek,
                "upper_greek" => Self::UpperGreek,
                _ => return None,
            },
        )
    }

    /// The Word name of the number format.
    pub fn fmt(self) -> &'static str {
        match self {
            Self::Decimal => "decimal",
            Self::Zeros(2) => "decimalZero",
            Self::Zeros(_) | Self::LowerGreek | Self::UpperGreek => "custom",
            Self::LowerLetter => "lowerLetter",
            Self::UpperLetter => "upperLetter",
            Self::LowerRoman => "lowerRoman",
            Self::UpperRoman => "upperRoman",
            Self::Symbols => "chicago",
            Self::Hebrew => "hebrew1",
            Self::Abjad => "arabicAbjad",
            Self::Hindi => "hindiNumbers",
            Self::Chinese => "chineseCountingThousand",
            Self::ChineseFormal => "chineseLegalSimplified",
            Self::Katakana => "aiueoFullWidth",
            Self::Iroha => "irohaFullWidth",
            Self::Jamo => "chosung",
            Self::Hangul => "ganada",
            Self::Circled => "decimalEnclosedCircle",
        }
    }

    /// The format that newer versions of Word spell out, for lists alone.
    pub fn custom(self) -> Option<&'static str> {
        Some(match self {
            Self::Zeros(3) => "001, 002, 003, ...",
            Self::Zeros(4) => "0001, 0002, 0003, ...",
            Self::Zeros(5..) => "00001, 00002, 00003, ...",
            Self::LowerGreek => "α, β, γ, ...",
            Self::UpperGreek => "Α, Β, Γ, ...",
            _ => return None,
        })
    }

    /// The counter of a number format of Word.
    pub fn of_word(fmt: &str, custom: Option<&str>) -> Option<Self> {
        const ALL: &[Counter] = &[
            Counter::Decimal,
            Counter::Zeros(2),
            Counter::Zeros(3),
            Counter::Zeros(4),
            Counter::Zeros(5),
            Counter::LowerLetter,
            Counter::UpperLetter,
            Counter::LowerRoman,
            Counter::UpperRoman,
            Counter::Symbols,
            Counter::LowerGreek,
            Counter::UpperGreek,
            Counter::Hebrew,
            Counter::Abjad,
            Counter::Hindi,
            Counter::Chinese,
            Counter::ChineseFormal,
            Counter::Katakana,
            Counter::Iroha,
            Counter::Jamo,
            Counter::Hangul,
            Counter::Circled,
        ];
        ALL.iter().copied().find(|c| match c.custom() {
            Some(format) => fmt == "custom" && custom == Some(format),
            None => c.fmt() == fmt,
        })
    }

    /// The switch of a field that counts so. `None` where fields know no
    /// such format.
    pub fn switch(self) -> Option<&'static str> {
        Some(match self {
            Self::Decimal => "\\* ARABIC",
            Self::Zeros(2) => "\\# \"00\"",
            Self::Zeros(3) => "\\# \"000\"",
            Self::Zeros(4) => "\\# \"0000\"",
            Self::Zeros(_) => "\\# \"00000\"",
            Self::LowerLetter => "\\* alphabetic",
            Self::UpperLetter => "\\* ALPHABETIC",
            Self::LowerRoman => "\\* roman",
            Self::UpperRoman => "\\* ROMAN",
            Self::Hebrew => "\\* HEBREW1",
            Self::Abjad => "\\* ARABICABJAD",
            Self::Hindi => "\\* HINDIARABIC",
            Self::Chinese => "\\* CHINESENUM3",
            Self::Katakana => "\\* AIUEO",
            Self::Iroha => "\\* IROHA",
            Self::Jamo => "\\* CHOSUNG",
            Self::Hangul => "\\* GANADA",
            Self::Circled => "\\* CIRCLENUM",
            Self::Symbols | Self::LowerGreek | Self::UpperGreek | Self::ChineseFormal => {
                return None;
            }
        })
    }

    /// The counter a field names by the two words of such a switch.
    pub fn of_switch(sign: &str, name: &str) -> Option<Self> {
        const SWITCHES: &[Counter] = &[
            Counter::Decimal,
            Counter::LowerLetter,
            Counter::UpperLetter,
            Counter::LowerRoman,
            Counter::UpperRoman,
            Counter::Hebrew,
            Counter::Abjad,
            Counter::Hindi,
            Counter::Chinese,
            Counter::Katakana,
            Counter::Iroha,
            Counter::Jamo,
            Counter::Hangul,
            Counter::Circled,
            Counter::Zeros(2),
            Counter::Zeros(3),
            Counter::Zeros(4),
            Counter::Zeros(5),
        ];
        let name = name.trim_matches('"');
        SWITCHES.iter().copied().find(|c| {
            let own = c.switch().and_then(|s| s.split_once(' '));
            own.is_some_and(|(s, n)| s == sign && n.trim_matches('"') == name)
        })
    }

    /// Writes `n` in this format, as Word would show it.
    pub fn format(self, n: u32) -> String {
        // Word repeats the letter: a … z, aa, bb, cc.
        let repeated = |letters: &str, most: usize| {
            let count = letters.chars().count() as u32;
            let Some(at) = n.checked_sub(1) else {
                return "0".to_owned();
            };
            let letter = letters.chars().nth((at % count) as usize);
            let times = ((at / count + 1) as usize).min(most);
            letter.into_iter().collect::<String>().repeat(times)
        };
        match self {
            Self::Decimal => n.to_string(),
            Self::Zeros(digits) => format!("{n:0width$}", width = usize::from(digits)),
            Self::LowerLetter => repeated("abcdefghijklmnopqrstuvwxyz", 8),
            Self::UpperLetter => repeated("ABCDEFGHIJKLMNOPQRSTUVWXYZ", 8),
            Self::Symbols => repeated("*†‡§", 8),
            Self::Abjad => repeated(ABJAD, 8),
            Self::Katakana => repeated(KATAKANA, 1),
            Self::Iroha => repeated(IROHA, 1),
            Self::Jamo => repeated(JAMO, 1),
            Self::Hangul => repeated(HANGUL, 1),
            Self::LowerRoman => roman(n),
            Self::UpperRoman => roman(n).to_ascii_uppercase(),
            Self::LowerGreek => greek(n),
            Self::UpperGreek => greek(n).to_uppercase(),
            Self::Hebrew => hebrew(n),
            Self::Hindi => n
                .to_string()
                .bytes()
                .filter_map(|b| char::from_u32(u32::from('०') + u32::from(b - b'0')))
                .collect(),
            Self::Chinese => chinese(n, false),
            Self::ChineseFormal => chinese(n, true),
            Self::Circled => match n {
                1..=20 => char::from_u32(0x245f + n).into_iter().collect(),
                _ => n.to_string(),
            },
        }
    }
}

fn roman(mut n: u32) -> String {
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
    let mut s = String::new();
    for (value, sign) in TABLE {
        while n >= *value {
            s.push_str(sign);
            n -= value;
        }
    }
    s
}

/// The sign of one place of a number, from units to hundreds.
fn places(n: u32, signs: &[&'static str; 27]) -> [&'static str; 3] {
    [0, 1, 2].map(|place| {
        let digit = (n / 10_u32.pow(place) % 10) as usize;
        match digit {
            0 => "",
            _ => signs[place as usize * 9 + digit - 1],
        }
    })
}

fn greek(n: u32) -> String {
    const SIGNS: [&str; 27] = [
        "α", "β", "γ", "δ", "ε", "στ", "ζ", "η", "θ", "ι", "κ", "λ", "μ", "ν", "ξ", "ο", "π", "ϟ",
        "ρ", "σ", "τ", "υ", "φ", "χ", "ψ", "ω", "ϡ",
    ];
    if n == 0 || n > 999 {
        return n.to_string();
    }
    let [ones, tens, hundreds] = places(n, &SIGNS);
    format!("{hundreds}{tens}{ones}")
}

fn hebrew(n: u32) -> String {
    const SIGNS: [&str; 27] = [
        "א", "ב", "ג", "ד", "ה", "ו", "ז", "ח", "ט", "י", "כ", "ל", "מ", "נ", "ס", "ע", "פ", "צ",
        "ק", "ר", "ש", "ת", "תק", "תר", "תש", "תת", "תתק",
    ];
    if n == 0 || n > 999 {
        return n.to_string();
    }
    let [ones, tens, hundreds] = places(n, &SIGNS);
    match n % 100 {
        // These two would spell a name of God.
        15 => format!("{hundreds}טו"),
        16 => format!("{hundreds}טז"),
        _ => format!("{hundreds}{tens}{ones}"),
    }
}

/// A Chinese number, in the signs of every day or in those on cheques.
fn chinese(n: u32, formal: bool) -> String {
    const DIGITS: [[&str; 10]; 2] = [
        ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"],
        ["零", "壹", "贰", "叁", "肆", "伍", "陆", "柒", "捌", "玖"],
    ];
    const PLACES: [[&str; 4]; 2] = [["", "十", "百", "千"], ["", "拾", "佰", "仟"]];
    let of = usize::from(formal);
    if n > 9999 {
        return n.to_string();
    }
    if n == 0 {
        return DIGITS[of][0].to_owned();
    }
    let (mut out, mut gap) = (String::new(), false);
    for place in (0..4).rev() {
        let digit = (n / 10_u32.pow(place) % 10) as usize;
        if digit == 0 {
            gap = !out.is_empty();
            continue;
        }
        if std::mem::take(&mut gap) {
            out.push_str(DIGITS[of][0]);
        }
        // Ten begins without a one, but not on a cheque.
        if formal || digit != 1 || place != 1 || !out.is_empty() {
            out.push_str(DIGITS[of][digit]);
        }
        out.push_str(PLACES[of][place as usize]);
    }
    out
}

/// A parsed numbering pattern: counting signs with the text before each, and
/// the text after the last.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pattern {
    pieces: Vec<(String, Counter)>,
    suffix: String,
}

impl Pattern {
    /// The longest pattern, in characters.
    const MAX: usize = 100;

    /// Parses a pattern. What stands between two `'` is text, and so is
    /// everything that does not count.
    pub fn parse(s: &str) -> Result<Self, String> {
        if s.chars().count() > Self::MAX {
            return Err(format!(
                "a numbering pattern has at most {} characters",
                Self::MAX
            ));
        }
        if s.chars().any(|c| c.is_control() || c == '%') {
            return Err("a numbering pattern cannot contain \"%\" or control characters".into());
        }
        let mut pieces = Vec::new();
        let mut text = String::new();
        let mut rest = s;
        while let Some(c) = rest.chars().next() {
            let after = &rest[c.len_utf8()..];
            if c == '\''
                && let Some(end) = after.find('\'').filter(|end| *end > 0)
            {
                text.push_str(&after[..end]);
                rest = &after[end + 1..];
                continue;
            }
            let zeros = rest.len() - rest.trim_start_matches('0').len();
            if zeros > 0 && rest[zeros..].starts_with('1') {
                if zeros > 4 {
                    return Err("a number has at most five digits with zeros: 00001".into());
                }
                pieces.push((std::mem::take(&mut text), Counter::Zeros(zeros as u8 + 1)));
                rest = &rest[zeros + 1..];
                continue;
            }
            if let Some(instead) = Counter::unknown(c) {
                return Err(format!("\"{c}\" does not count here. {instead}"));
            }
            let sign = Counter::from_char(c);
            // "Page 1" would count with the "a" in it.
            let letter = |c: Option<char>| {
                c.is_some_and(|c| c.is_alphabetic() && Counter::from_char(c).is_none())
            };
            let word = letter(after.chars().next())
                || letter(s[..s.len() - rest.len()].chars().next_back());
            if sign.is_some() && c.is_ascii_alphabetic() && word {
                return Err(format!(
                    "the \"{c}\" in a word would count; a word stands between two apostrophes, as in \"'Annex' A\""
                ));
            }
            match sign {
                Some(counter) => pieces.push((std::mem::take(&mut text), counter)),
                None => text.push(c),
            }
            rest = after;
        }
        if pieces.is_empty() {
            return Err("a numbering pattern needs a counting sign such as 1, a, A, i or I".into());
        }
        if pieces.len() > 9 {
            return Err("a numbering pattern has at most 9 counting signs".into());
        }
        Ok(Self {
            pieces,
            suffix: text,
        })
    }

    /// The pattern as one for pages: the counter, the texts around the number
    /// and, if there is a second one for the number of all pages, the text
    /// behind it.
    #[allow(clippy::type_complexity)]
    pub fn of_pages(self) -> Result<(Counter, (String, String, Option<String>)), String> {
        let mut pieces = self.pieces.into_iter();
        let Some((before, counter)) = pieces.next() else {
            return Err("it has no counting sign".into());
        };
        match (pieces.next(), pieces.next()) {
            (None, _) => Ok((counter, (before, self.suffix, None))),
            (Some((between, Counter::Decimal)), None) => {
                Ok((counter, (before, between, Some(self.suffix))))
            }
            (Some(_), None) => Err("the number of all pages is written \"1\"".into()),
            _ => Err("it has at most two counting signs; words stand between two ' signs".into()),
        }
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
    pub(crate) fn piece(&self, level: usize) -> (&str, Counter) {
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

    /// As Word for Mac showed them.
    #[test]
    fn numbers_of_other_scripts() {
        for (counter, shown) in [
            (Counter::Symbols, ["*", "†", "‡", "§§§", "‡‡‡‡‡‡‡"]),
            (Counter::Hebrew, ["א", "ב", "ג", "יב", "כז"]),
            (Counter::Abjad, ["أ", "ب", "ج", "ل", "ظ"]),
            (Counter::Hindi, ["१", "२", "३", "१२", "२७"]),
            (Counter::Chinese, ["一", "二", "三", "十二", "二十七"]),
            (
                Counter::ChineseFormal,
                ["壹", "贰", "叁", "壹拾贰", "贰拾柒"],
            ),
            (Counter::Katakana, ["ア", "イ", "ウ", "シ", "ヒ"]),
            (Counter::Iroha, ["イ", "ロ", "ハ", "ヲ", "オ"]),
            (Counter::Jamo, ["ㄱ", "ㄴ", "ㄷ", "ㅌ", "ㅍ"]),
            (Counter::Hangul, ["가", "나", "다", "타", "파"]),
            (Counter::Circled, ["①", "②", "③", "⑫", "27"]),
            (Counter::LowerGreek, ["α", "β", "γ", "ιβ", "κζ"]),
            (Counter::UpperGreek, ["Α", "Β", "Γ", "ΙΒ", "ΚΖ"]),
            (Counter::Zeros(3), ["001", "002", "003", "012", "027"]),
        ] {
            assert_eq!([1, 2, 3, 12, 27].map(|n| counter.format(n)), shown);
            let of = Counter::of_word(counter.fmt(), counter.custom());
            assert_eq!(of, Some(counter));
            if let Some((sign, name)) = counter.switch().and_then(|s| s.split_once(' ')) {
                assert_eq!(Counter::of_switch(sign, name), Some(counter));
            }
        }
        assert_eq!(Counter::Chinese.format(121), "一百二十一");
        assert_eq!(Counter::Iroha.format(121), "ヰ");
        assert_eq!(Counter::Hebrew.format(121), "קכא");
    }

    #[test]
    fn words_stand_between_apostrophes() {
        let p = Pattern::parse("'Annex' A.01").unwrap();
        assert_eq!(p.display(&[2, 3]), "Annex B.03");
        assert_eq!(p.level_text(1, true), "Annex %1.%2");
        // A single one is text.
        assert_eq!(Pattern::parse("1'").unwrap().display(&[4]), "4'");
        assert_eq!(Counter::parse("001"), Some(Counter::Zeros(3)));
        assert_eq!(Counter::parse("I"), Some(Counter::UpperRoman));
        assert_eq!(Counter::parse("11"), None);
    }

    #[test]
    fn refuses_bad_patterns() {
        assert!(Pattern::parse("").is_err());
        assert!(Pattern::parse("--").is_err());
        assert!(Pattern::parse("%1").is_err());
        assert!(Pattern::parse(&"1".repeat(10)).is_err());
        assert!(Pattern::parse(&"x".repeat(101)).is_err());
        assert!(Pattern::parse("あ").is_err());
        assert!(Pattern::parse("000001").is_err());
        assert!(Pattern::parse("Page 1").is_err());
    }
}
