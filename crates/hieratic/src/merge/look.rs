//! How the fields of Word show a value: numbers and dates by a picture,
//! numbers in words, and letters in capitals.
//!
//! What Word does was asked of Word itself, field by field; the tests hold
//! its answers.

use crate::data::locale_of_lang;
use crate::format::{Date, Decimal};

/// The longest picture that is read.
const MAX_PICTURE: usize = 200;

/// What a field says about the look of its value.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Look {
    /// `\#`: a number by a picture.
    pub number: Option<String>,
    /// `\@`: a date by a picture.
    pub date: Option<String>,
    /// `\*`: the words for it, in their order.
    pub hows: Vec<How>,
}

/// A word behind `\*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    Upper,
    Lower,
    Caps,
    FirstCap,
    Arabic,
    ArabicDash,
    Roman(bool),
    Alphabetic(bool),
    Ordinal,
    CardText,
    OrdText,
    DollarText,
    Hex,
}

impl How {
    /// Reads the word behind `\*`. `Some(None)` is one that changes nothing
    /// in the text.
    pub fn read(word: &str) -> Option<Option<Self>> {
        let small = word.starts_with(|c: char| c.is_ascii_lowercase());
        Some(Some(match word.to_ascii_lowercase().as_str() {
            "mergeformat" | "charformat" => return Some(None),
            "upper" => Self::Upper,
            "lower" => Self::Lower,
            "caps" => Self::Caps,
            "firstcap" => Self::FirstCap,
            "arabic" => Self::Arabic,
            "arabicdash" => Self::ArabicDash,
            "roman" => Self::Roman(!small),
            "alphabetic" => Self::Alphabetic(!small),
            "ordinal" => Self::Ordinal,
            "cardtext" => Self::CardText,
            "ordtext" => Self::OrdText,
            "dollartext" => Self::DollarText,
            "hex" => Self::Hex,
            _ => return None,
        }))
    }
}

impl Look {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// Shows a value. `number` is its exact number, if it is one by nature;
    /// a text that holds one number is read by the language. A text that is
    /// no number, or no date, stays as it is, like in Word.
    pub fn show(&self, text: &str, number: Option<Decimal>, lang: &str) -> Result<String, String> {
        let mut out = text.to_owned();
        let mut value = number.or_else(|| read_number(text, lang));
        if let Some(picture) = &self.number
            && let Some(n) = value
        {
            out = by_picture(n, picture, lang);
        }
        if let Some(picture) = &self.date
            && let Some((date, time)) = read_date(text, lang)
        {
            out = date_by_picture(date, time, picture, lang);
            value = None;
        }
        for how in &self.hows {
            let whole = value.map(|n| n.round(0));
            let count = whole.and_then(|n| n.fixed(0).parse::<u64>().ok());
            let far = || "the number is too large, or below zero, for this look".to_owned();
            // What is no number keeps its text.
            let counts = !matches!(
                how,
                How::Upper | How::Lower | How::Caps | How::FirstCap | How::Arabic
            );
            if counts && value.is_none() {
                continue;
            }
            out = match how {
                How::Upper => out.to_uppercase(),
                How::Lower => out.to_lowercase(),
                How::Caps => capitals(&out),
                How::FirstCap => first_capital(&out),
                How::Arabic => out,
                How::ArabicDash => format!("- {out} -"),
                How::Roman(large) => roman(count.ok_or_else(far)?, *large).ok_or_else(far)?,
                How::Alphabetic(large) => {
                    letters(count.ok_or_else(far)?, *large).ok_or_else(far)?
                }
                How::Ordinal => ordinal(count.ok_or_else(far)?, lang),
                How::Hex => format!("{:X}", count.ok_or_else(far)?),
                How::CardText => {
                    in_case(super::words::cardinal(count.ok_or_else(far)?, lang)?, lang)
                }
                How::OrdText => in_case(super::words::ordinal(count.ok_or_else(far)?, lang)?, lang),
                How::DollarText => {
                    let cents = value.map(|n| n.round(2).fixed(2)).unwrap_or_default();
                    let (whole, cents) = cents.split_once('.').unwrap_or((&cents, "00"));
                    let whole = whole.parse().map_err(|_| far())?;
                    let words = in_case(super::words::cardinal(whole, lang)?, lang);
                    format!("{words} {} {cents}/100", super::words::and(lang)?)
                }
            };
        }
        Ok(out)
    }
}

/// Word begins numbers in words with a capital in German.
fn in_case(words: String, lang: &str) -> String {
    if lang.starts_with("de") {
        first_capital(&words)
    } else {
        words
    }
}

fn first_capital(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn capitals(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut within = false;
    for c in text.chars() {
        if within {
            out.extend(c.to_lowercase());
        } else {
            out.extend(c.to_uppercase());
        }
        within = c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}');
    }
    out
}

pub(super) fn roman(mut n: u64, large: bool) -> Option<String> {
    if !(1..=32_767).contains(&n) {
        return None;
    }
    const SIGNS: [(u64, &str); 13] = [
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
    let mut out = String::new();
    for (value, sign) in SIGNS {
        while n >= value {
            out.push_str(sign);
            n -= value;
        }
    }
    Some(if large { out.to_uppercase() } else { out })
}

/// 1 is a, 26 is z, 27 is aa, 28 is bb.
fn letters(n: u64, large: bool) -> Option<String> {
    if !(1..=780).contains(&n) {
        return None;
    }
    let n = usize::try_from(n - 1).ok()?;
    let letter = char::from(b'a' + u8::try_from(n % 26).ok()?);
    let out = letter.to_string().repeat(n / 26 + 1);
    Some(if large { out.to_uppercase() } else { out })
}

fn ordinal(n: u64, lang: &str) -> String {
    let end = match lang.get(..2).unwrap_or(lang) {
        "en" => match (n % 10, n % 100) {
            (_, 11..=13) => "th",
            (1, _) => "st",
            (2, _) => "nd",
            (3, _) => "rd",
            _ => "th",
        },
        "fr" => {
            if n == 1 {
                "er"
            } else {
                "e"
            }
        }
        "es" | "it" | "pt" => "\u{ba}",
        "nl" => "e",
        _ => ".",
    };
    format!("{n}{end}")
}

/// What stands in front of the decimal places in a language.
pub(super) fn decimal_sign(lang: &str) -> char {
    let shown = locale_of_lang(lang).number(Decimal::from_int(1), 1);
    shown.chars().nth(1).unwrap_or('.')
}

/// Reads the number a text holds, such as `1.234,50 €`, `(12)` or `19%`.
/// Nothing if it holds none, or several.
pub(super) fn read_number(text: &str, lang: &str) -> Option<Decimal> {
    let text = text.trim();
    let from = text.find(|c: char| c.is_ascii_digit())?;
    let to = text.rfind(|c: char| c.is_ascii_digit())? + 1;
    let (before, digits, after) = (&text[..from], &text[from..to], &text[to..]);
    if text.len() > 100 {
        return None;
    }
    let clean = number_in(digits, decimal_sign(lang))?;
    let mut number = Decimal::parse(&clean)?;
    // ",5" has no digit in front.
    if let Some(sign) = before.chars().last()
        && matches!(sign, '.' | ',')
        && !before[..before.len() - 1].ends_with(char::is_alphabetic)
        && clean.bytes().all(|b| b.is_ascii_digit())
    {
        number = Decimal::parse(&format!("0.{clean}"))?;
    }
    if after.trim_start().starts_with('%') {
        number = number.over(Decimal::from_int(100)).ok()?;
    }
    let minus = before.trim_end().ends_with(['-', '\u{2212}'])
        || before.trim_start().starts_with(['-', '\u{2212}'])
        || before.trim_end().ends_with('(') && after.contains(')');
    Some(if minus { number.negated() } else { number })
}

/// Digits with separators, as a number is written in JSON.
fn number_in(digits: &str, decimal: char) -> Option<String> {
    let mut seps: Vec<(usize, char)> = Vec::new();
    for (i, c) in digits.char_indices() {
        match c {
            '0'..='9' => {}
            '.' | ',' | '\'' | '\u{2019}' | ' ' | '\u{a0}' | '\u{202f}' => seps.push((i, c)),
            _ => return None,
        }
    }
    let Some(&(last, sign)) = seps.last() else {
        return Some(digits.to_owned());
    };
    let alone = seps.iter().filter(|(_, c)| *c == sign).count() == 1;
    let behind = digits.len() - last - sign.len_utf8();
    let groups = |text: &str| {
        let mut parts = text.split(|c: char| !c.is_ascii_digit());
        let first = parts.next().unwrap_or_default().len();
        (1..=3).contains(&first) && parts.all(|p| p.len() == 3)
    };
    let splits = matches!(sign, '.' | ',')
        && alone
        && (sign == decimal || behind != 3 || seps.len() > 1)
        && (seps.len() == 1 || groups(&digits[..last]));
    let only = |text: &str| {
        text.chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
    };
    if splits {
        return Some(format!(
            "{}.{}",
            only(&digits[..last]),
            only(&digits[last..])
        ));
    }
    // One kind of sign between groups of three.
    (groups(digits) && seps.iter().all(|(_, c)| *c == sign)).then(|| only(digits))
}

/// A piece of the picture of a number.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Piece {
    /// A digit, or a zero in its place.
    Zero,
    /// A digit, or a space in its place.
    Space,
    /// A digit; what stands in front of it is cut off, or it is the last.
    Cut,
    Point(char),
    Plus,
    Minus,
    Sign(char),
}

impl Piece {
    fn is_digit(self) -> bool {
        matches!(self, Self::Zero | Self::Space | Self::Cut)
    }
}

/// Shows a number by a picture such as `#.##0,00 €`.
pub(super) fn by_picture(n: Decimal, picture: &str, lang: &str) -> String {
    let parts = sections(picture);
    let first = parts.first().map(String::as_str).unwrap_or_default();
    let (part, own_sign) = if n.is_negative() && parts.len() > 1 {
        (parts[1].as_str(), true)
    } else if n.is_zero() && parts.len() > 2 {
        (parts[2].as_str(), true)
    } else {
        (first, false)
    };
    let (pieces, group) = pieces(part, decimal_sign(lang));
    let point = pieces.iter().position(|p| matches!(p, Piece::Point(_)));
    let (whole, rest) = pieces.split_at(point.unwrap_or(pieces.len()));
    let places = rest.iter().filter(|p| p.is_digit()).count();
    let rounded = n.round(u32::try_from(places).unwrap_or(0));
    let minus = rounded.is_negative();
    let text = if minus { rounded.negated() } else { rounded };
    let text = text.fixed(u32::try_from(places).unwrap_or(0));
    let (digits, decimals) = text.split_once('.').unwrap_or((&text, ""));

    // The digits in front of the point, each at its place from the right.
    let slots = whole.iter().filter(|p| p.is_digit()).count();
    let zeros = whole
        .iter()
        .filter(|p| p.is_digit())
        .position(|p| *p != Piece::Space)
        .map_or(0, |at| slots - at);
    let mut digits = digits.trim_start_matches('0').to_owned();
    if digits.len() < zeros {
        digits = format!("{digits:0>zeros$}");
    }
    if let Some(at) = whole.iter().position(|p| *p == Piece::Cut) {
        let keep = whole[at..].iter().filter(|p| p.is_digit()).count();
        if digits.len() > keep {
            digits = digits[digits.len() - keep..].to_owned();
        }
    }
    let mut signed = own_sign
        || pieces
            .iter()
            .any(|p| matches!(p, Piece::Plus | Piece::Minus));
    let mut out = String::new();
    let mut slot = 0;
    let mut digits = digits.chars().peekable();
    let mut left = digits.clone().count();
    let mut give = |out: &mut String, count: usize| {
        for _ in 0..count {
            if let Some(c) = digits.next() {
                out.push(c);
                left -= 1;
                if let Some(sign) = group
                    && left > 0
                    && left.is_multiple_of(3)
                {
                    out.push(sign);
                }
            }
        }
        left
    };
    let sign_of = |p: Piece| match p {
        Piece::Plus if minus => '-',
        Piece::Plus if !rounded.is_zero() => '+',
        Piece::Minus if minus => '-',
        _ => ' ',
    };
    for p in whole {
        match p {
            p if p.is_digit() => {
                if !signed && minus {
                    out.push('-');
                }
                signed = true;
                let behind = slots - slot - 1;
                let there = give(&mut out, 0);
                if there > behind {
                    give(&mut out, if slot == 0 { there - behind } else { 1 });
                } else {
                    out.push(' ');
                }
                slot += 1;
            }
            Piece::Sign(c) => out.push(*c),
            p => out.push(sign_of(*p)),
        }
    }
    let mut decimals = decimals.chars().enumerate();
    let all = text.split_once('.').map_or("", |(_, d)| d);
    for p in rest {
        match p {
            Piece::Point(c) => {
                if slots == 0 && !signed && minus {
                    out.push('-');
                    signed = true;
                }
                out.push(*c);
            }
            p if p.is_digit() => {
                let Some((i, c)) = decimals.next() else {
                    continue;
                };
                // Zeros at the end are left out where the picture allows.
                let empty = i > 0 && all[i..].bytes().all(|b| b == b'0');
                out.push(if *p == Piece::Space && empty { ' ' } else { c });
            }
            Piece::Sign(c) => out.push(*c),
            p => out.push(sign_of(*p)),
        }
    }
    out
}

/// The parts of a picture: for numbers above zero, below zero, and zero.
fn sections(picture: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    for c in picture.chars().take(MAX_PICTURE) {
        quoted ^= c == '\'';
        if c == ';' && !quoted {
            out.push(String::new());
        } else if let Some(last) = out.last_mut() {
            last.push(c);
        }
    }
    out
}

/// Cuts a picture into pieces, and says what stands between thousands.
///
/// Word takes the separators of the computer it runs on. Here the picture
/// itself says which is which, and only where it does not, the language.
fn pieces(picture: &str, decimal: char) -> (Vec<Piece>, Option<char>) {
    let mut quoted = false;
    let mut marks: Vec<(usize, char)> = Vec::new();
    let mut out: Vec<Piece> = Vec::new();
    for c in picture.chars() {
        if c == '\'' {
            quoted = !quoted;
            continue;
        }
        let digit = out.iter().any(|p| p.is_digit());
        out.push(match c {
            _ if quoted => Piece::Sign(c),
            '0' => Piece::Zero,
            '#' => Piece::Space,
            'x' => Piece::Cut,
            '+' => Piece::Plus,
            '-' => Piece::Minus,
            '.' | ',' => {
                marks.push((out.len(), c));
                Piece::Sign(c)
            }
            _ => Piece::Sign(c),
        });
        let _ = digit;
    }
    // Signs that stand at a digit; a full stop behind a word is none.
    let at_digit = |i: usize| {
        out.get(i + 1).is_some_and(|p| p.is_digit())
            || i > 0 && out[i - 1].is_digit() && !out[i..].iter().any(|p| p.is_digit())
    };
    let marks: Vec<(usize, char)> = marks.into_iter().filter(|(i, _)| at_digit(*i)).collect();
    let mut point = None;
    if let Some(&(at, sign)) = marks.last() {
        let alone = marks.iter().filter(|(_, c)| *c == sign).count() == 1;
        let behind: Vec<Piece> = out[at + 1..]
            .iter()
            .copied()
            .take_while(|p| p.is_digit())
            .collect();
        let front = at > 0 && out[..at].iter().any(|p| p.is_digit());
        // "#.##0" is a whole number wherever it is written.
        let thousands = front && marks.len() == 1 && behind.len() == 3 && {
            behind == [Piece::Space, Piece::Space, Piece::Zero]
                || behind == [Piece::Space; 3]
                || sign != decimal
        };
        if alone && !thousands {
            point = Some((at, sign));
        }
    }
    let group = marks
        .iter()
        .find(|(i, _)| point.is_none_or(|(at, _)| *i != at))
        .map(|(_, c)| *c);
    if let Some((at, sign)) = point {
        out[at] = Piece::Point(sign);
    }
    let mut kept = Vec::with_capacity(out.len());
    for (i, p) in out.into_iter().enumerate() {
        let groups = marks.iter().any(|(at, _)| *at == i) && !matches!(p, Piece::Point(_));
        if !groups {
            kept.push(p);
        }
    }
    (kept, group)
}

/// The time of day: hours, minutes, seconds.
pub(crate) type Time = (u8, u8, u8);

/// Reads a date, with a time if there is one: as in data (`2026-03-05`), as
/// it is written in the language, or with the name of the month.
pub(super) fn read_date(text: &str, lang: &str) -> Option<(Option<Date>, Option<Time>)> {
    let text = text.trim();
    if text.is_empty() || text.len() > 100 {
        return None;
    }
    let mut numbers: Vec<(u32, usize)> = Vec::new();
    let mut month = None;
    let mut time = None;
    // The time goes first: it has colons.
    let mut rest = text.to_owned();
    if let Some(at) = text.find(':') {
        let from = text[..at]
            .rfind(|c: char| !c.is_ascii_digit())
            .map_or(0, |i| {
                i + text[i..].chars().next().map_or(1, char::len_utf8)
            });
        let to = text[at..]
            .find(|c: char| !c.is_ascii_digit() && !matches!(c, ':' | '.'))
            .map_or(text.len(), |i| at + i);
        let mut parts = text[from..to]
            .split([':', '.'])
            .map(|p| p.parse::<u8>().ok());
        let (mut hour, minute) = (parts.next()??, parts.next()??);
        let second = parts.next().flatten().unwrap_or(0);
        let mut after = text[to..].trim_start();
        let half = after.get(..2).map(str::to_ascii_lowercase);
        if let Some(half @ ("am" | "pm")) = half.as_deref() {
            hour = hour % 12 + if half == "pm" { 12 } else { 0 };
            after = &after[2..];
        }
        if hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        time = Some((hour, minute, second));
        // What stands behind it is a zone or "Uhr".
        rest = text[..from].trim_end_matches(['T', 't']).to_owned();
        if rest.trim().is_empty() {
            rest = after.trim_start_matches(['Z', 'z']).to_owned();
        }
        if rest.trim().is_empty() || rest.trim().eq_ignore_ascii_case("uhr") {
            return Some((None, time));
        }
    }
    for word in rest.split(|c: char| c.is_whitespace() || matches!(c, '.' | '/' | '-' | ',')) {
        if word.is_empty() {
            continue;
        }
        if word.bytes().all(|b| b.is_ascii_digit()) {
            numbers.push((word.parse().ok()?, word.len()));
            continue;
        }
        let digits = word.trim_end_matches(|c: char| c.is_alphabetic());
        if !digits.is_empty() && digits.len() < 3 && digits.bytes().all(|b| b.is_ascii_digit()) {
            // "5th", "1er".
            numbers.push((digits.parse().ok()?, digits.len()));
            continue;
        }
        if month.is_none()
            && let Some(n) = month_named(word, lang)
        {
            month = Some((n, numbers.len()));
            continue;
        }
        let lower = word.to_lowercase();
        if !is_weekday(&lower, lang)
            && !matches!(lower.as_str(), "de" | "den" | "der" | "the" | "of" | "le")
        {
            return None;
        }
    }
    let year = |(n, len): (u32, usize)| -> Option<i32> {
        let n = i32::try_from(n).ok()?;
        Some(match len {
            4 => n,
            1 | 2 if n < 50 => 2000 + n,
            1 | 2 => 1900 + n,
            _ => return None,
        })
    };
    let small = |(n, _): (u32, usize)| u8::try_from(n).ok();
    let date = match (month, numbers.as_slice()) {
        (Some((m, _)), [y]) if y.1 == 4 => Date::new(year(*y)?, m, 1),
        (Some((m, _)), [d, y]) => {
            Date::new(year(*y)?, m, small(*d)?).or_else(|| Date::new(year(*d)?, m, small(*y)?))
        }
        (None, [y, m]) if y.1 == 4 => Date::new(year(*y)?, small(*m)?, 1),
        (None, [m, y]) if y.1 == 4 => Date::new(year(*y)?, small(*m)?, 1),
        (None, [y, m, d]) if y.1 == 4 => Date::new(year(*y)?, small(*m)?, small(*d)?),
        (None, [a, b, y]) => {
            let (y, a, b) = (year(*y)?, small(*a)?, small(*b)?);
            let (day, month) = if month_first(lang) { (b, a) } else { (a, b) };
            Date::new(y, month, day).or_else(|| Date::new(y, day, month))
        }
        _ => None,
    }?;
    Some((Some(date), time))
}

/// Whether a language writes the month of a date first.
fn month_first(lang: &str) -> bool {
    Date::new(2001, 2, 3)
        .map(|d| locale_of_lang(lang).date(d, "short"))
        .is_some_and(|s| s.starts_with("02"))
}

/// The languages whose names of months are read besides the document's own.
const LANGS: [&str; 8] = ["en", "de", "fr", "es", "it", "nl", "pt", "pl"];

fn month_named(word: &str, lang: &str) -> Option<u8> {
    let word = word.to_lowercase();
    if word.chars().count() < 3 {
        return None;
    }
    for lang in [lang].into_iter().chain(LANGS) {
        let locale = locale_of_lang(lang);
        for n in 1..=12u8 {
            let name = locale
                .month(usize::from(n))
                .unwrap_or_default()
                .to_lowercase();
            let short = Date::new(2001, n, 1)
                .map(|d| locale.date(d, "MMM").to_lowercase())
                .unwrap_or_default();
            if name == word || short.trim_end_matches('.') == word {
                return Some(n);
            }
        }
    }
    None
}

fn is_weekday(word: &str, lang: &str) -> bool {
    [lang].into_iter().chain(LANGS).any(|lang| {
        let locale = locale_of_lang(lang);
        (1..=7).filter_map(|d| Date::new(2001, 1, d)).any(|d| {
            let name = locale.date(d, "dddd").to_lowercase();
            let short = locale.date(d, "ddd").to_lowercase();
            name == word || short.trim_end_matches('.') == word
        })
    })
}

/// Shows a date by a picture such as `dddd, d. MMMM yyyy` or `HH:mm`.
fn date_by_picture(date: Option<Date>, time: Option<Time>, picture: &str, lang: &str) -> String {
    let locale = locale_of_lang(lang);
    let (hour, minute, second) = time.unwrap_or_default();
    let chars: Vec<char> = picture.chars().take(MAX_PICTURE).collect();
    let mut out = String::new();
    let mut i = 0;
    let twelve = |h: u8| if h.is_multiple_of(12) { 12 } else { h % 12 };
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            let end = chars[i + 1..].iter().position(|c| *c == '\'');
            let end = end.map_or(chars.len(), |n| i + 1 + n);
            out.extend(&chars[i + 1..end]);
            i = end + 1;
            continue;
        }
        let half: String = chars[i..].iter().take(5).collect();
        if half.eq_ignore_ascii_case("am/pm") {
            out.push_str(if hour < 12 { "AM" } else { "PM" });
            i += 5;
            continue;
        }
        let most = match c {
            'd' | 'D' | 'M' | 'y' | 'Y' => 4,
            'h' | 'H' | 'm' | 's' => 2,
            _ => 1,
        };
        let run = chars[i..]
            .iter()
            .take(most)
            .take_while(|x| **x == c)
            .count();
        let two = |n: u8| {
            if run == 1 {
                n.to_string()
            } else {
                format!("{n:02}")
            }
        };
        let part = match (c, run) {
            ('d' | 'D', 1) => "D",
            ('d' | 'D', 2) => "DD",
            ('d' | 'D', 3) => "ddd",
            ('d' | 'D', _) => "dddd",
            ('M', 1) => "M",
            ('M', 2) => "MM",
            ('M', 3) => "MMM",
            ('M', _) => "MMMM",
            ('y' | 'Y', 1 | 2) => "YY",
            ('y' | 'Y', _) => "YYYY",
            _ => "",
        };
        match c {
            _ if !part.is_empty() => {
                if let Some(date) = date {
                    let shown = locale.date(date, part);
                    // The picture has its own full stop behind a short name.
                    let stop = part == "MMM" || part == "ddd";
                    let next = chars.get(i + run) == Some(&'.');
                    out.push_str(if stop && next {
                        shown.trim_end_matches('.')
                    } else {
                        &shown
                    });
                }
            }
            'H' => out.push_str(&two(hour)),
            'h' => out.push_str(&two(twelve(hour))),
            'm' => out.push_str(&two(minute)),
            's' => out.push_str(&two(second)),
            c => out.push(c),
        }
        i += run;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(value: &str, picture: &str) -> String {
        by_picture(Decimal::parse(value).unwrap(), picture, "de-DE")
    }

    /// What Word for Mac shows, on a computer set to German.
    #[test]
    fn numbers_look_like_in_word() {
        for (value, picture, shown) in [
            ("1234.567", "0,00", "1234,57"),
            ("1234.567", "#.##0,00", "1.234,57"),
            ("1234.567", "#.##0,00 €", "1.234,57 €"),
            ("1234.567", "€ #.##0,00", "€ 1.234,57"),
            ("12", "0000", "0012"),
            ("12", "####", "  12"),
            ("12.3", "#.###,##", "  12,3 "),
            ("0.5", "#,##", " ,5 "),
            ("0", "#,##", " ,0 "),
            ("-5", "0,00", "-5,00"),
            ("5", "+0,00", "+5,00"),
            ("-5", "+0,00", "-5,00"),
            ("5", "-0,00", " 5,00"),
            ("0", "+0", " 0"),
            ("-1234.5", "#.##0,00;(#.##0,00)", "(1.234,50)"),
            ("-1234.5", "#.##0,00;-#.##0,00;'null'", "-1.234,50"),
            ("0", "#.##0,00;-#.##0,00;'null'", "null"),
            ("1234.5", "'ca.' 0 'Stück'", "ca. 1235 Stück"),
            ("123456", "x##", "456"),
            ("0.125678", "0,00x", "0,126"),
            ("1234.5", "#.##0", "1.235"),
            ("1234567.891", "#.###", "1.234.568"),
            ("0.256", "0,0%", "0,3%"),
            ("2.5", "0", "3"),
            ("1234", "$#.##0,00", "$1.234,00"),
            ("12", "$#####,00", "$   12,00"),
            ("5", "00,00 EUR", "05,00 EUR"),
            ("12", "#.##0,00", "  12,00"),
            ("5", "#.##0,00 €", "   5,00 €"),
            ("-12", "€ #.##0,00", "€ -  12,00"),
            ("-12", "0000", "-0012"),
            ("-12", "'x' 0", "x -12"),
            ("12", "#,00", "12,00"),
            ("1.5", "0,0#", "1,5 "),
            ("1.239", "0,0#", "1,24"),
            ("1234567", "#.##0", "1.234.567"),
            ("1234567", "0.000", "1.234.567"),
            ("1234567", "#####0", "1234567"),
            ("12.345", "# ##0,00", "   12,35"),
            ("12", "0 'a b' c", "12 a b c"),
            ("1234", "00-00", "12 34"),
            ("123456789", "000 000 000", "123 456 789"),
            ("12.5", ",00", ",50"),
            ("0.005", "0,00", "0,01"),
            ("-0.001", "0,00", "0,00"),
            ("5", "", ""),
            ("5", "abc", "abc"),
            ("-5", "0,00-", "5,00-"),
            ("-5", "(0,00)", "(-5,00)"),
            // A picture from a computer set to English says so itself.
            ("1234.5", "#,##0.00", "1,234.50"),
            ("1234.5", "0.00", "1234.50"),
        ] {
            assert_eq!(number(value, picture), shown, "{value} {picture}");
        }
    }

    #[test]
    fn numbers_are_read_from_text() {
        let read = |text: &str, lang: &str| read_number(text, lang).map(|n| n.fixed(2));
        for (text, lang, value) in [
            ("1.234,50 €", "de", Some("1234.50")),
            ("1,234.50", "de", Some("1234.50")),
            ("1.234", "de", Some("1234.00")),
            ("1.234", "en", Some("1.23")),
            ("12 EUR", "de", Some("12.00")),
            ("(12)", "de", Some("-12.00")),
            ("-12,5", "de", Some("-12.50")),
            ("19%", "de", Some("0.19")),
            ("1 234 567", "fr", Some("1234567.00")),
            ("2026-03-05", "de", None),
            ("abc", "de", None),
            ("", "de", None),
            ("12 34", "de", None),
        ] {
            assert_eq!(read(text, lang).as_deref(), value, "{text}");
        }
    }

    #[test]
    fn dates_look_like_in_word() {
        for (text, picture, shown) in [
            (
                "2026-03-05",
                "dddd, d. MMMM yyyy",
                "Donnerstag, 5. März 2026",
            ),
            ("2026-03-05 14:07", "dd.MM.yy HH:mm", "05.03.26 14:07"),
            ("2026-03-05 14:07", "h:mm am/pm", "2:07 PM"),
            ("5.3.2026", "ddd MMM yyyy", "Do. März 2026"),
            ("2026-03-05", "'am' d.M.yyyy", "am 5.3.2026"),
            ("xyz", "d.M.yyyy", "xyz"),
            ("2026-03-05", "D.M.YYYY", "5.3.2026"),
            ("5 March 2026", "MMMM yyyy", "März 2026"),
            ("2026-03-05T14:07:09", "HH:mm:ss", "14:07:09"),
            ("2026-03-05 00:05", "hh:mm AM/PM", "12:05 AM"),
            ("05/03/26", "d MMMM yyyy", "5 März 2026"),
            ("2026-03", "dd.MM.yyyy", "01.03.2026"),
            ("March 2026", "dd.MM.yyyy", "01.03.2026"),
            ("2026", "dd.MM.yyyy", "2026"),
            ("12", "dd.MM.yyyy", "12"),
            ("14:30", "HH 'Uhr' mm", "14 Uhr 30"),
            ("3/5/2026", "d.M.yyyy", "3.5.2026"),
            ("3/13/2026", "d.M.yyyy", "13.3.2026"),
            ("Donnerstag, 5. März 2026", "d.M.yyyy", "5.3.2026"),
            ("2026-13-45", "d.M.yyyy", "2026-13-45"),
        ] {
            let look = Look {
                date: Some(picture.into()),
                ..Look::default()
            };
            assert_eq!(
                look.show(text, None, "de-DE").as_deref(),
                Ok(shown),
                "{text}"
            );
        }
        let look = Look {
            date: Some("MMMM d, yyyy".into()),
            ..Look::default()
        };
        let shown = look.show("3/5/2026", None, "en-US");
        assert_eq!(shown.as_deref(), Ok("March 5, 2026"));
    }

    #[test]
    fn letters_and_words_look_like_in_word() {
        let show = |text: &str, hows: &[How], lang: &str| {
            let look = Look {
                hows: hows.to_vec(),
                ..Look::default()
            };
            look.show(text, None, lang)
        };
        for (text, how, lang, shown) in [
            ("öl straße", How::Upper, "de", "ÖL STRASSE"),
            ("hello wORLD two", How::Caps, "en", "Hello World Two"),
            (
                "öl-kanne o'neill mcdonald",
                How::Caps,
                "de",
                "Öl-Kanne O'neill Mcdonald",
            ),
            ("hello wORLD", How::FirstCap, "en", "Hello wORLD"),
            ("9", How::Roman(false), "de", "ix"),
            ("28", How::Alphabetic(true), "de", "BB"),
            ("3", How::Ordinal, "de", "3."),
            ("3", How::Ordinal, "en", "3rd"),
            ("21", How::CardText, "de", "Einundzwanzig"),
            ("21", How::CardText, "en", "twenty-one"),
            ("21", How::OrdText, "en", "twenty-first"),
            ("5,7", How::Roman(true), "de", "VI"),
            ("255", How::Hex, "de", "FF"),
            ("5", How::ArabicDash, "de", "- 5 -"),
            ("abc", How::Roman(true), "de", "abc"),
            (
                "1234,56",
                How::DollarText,
                "de",
                "Eintausendzweihundertvierunddreißig und 56/100",
            ),
            (
                "1234.56",
                How::DollarText,
                "en",
                "one thousand two hundred thirty-four and 56/100",
            ),
            ("0,5", How::DollarText, "de", "Null und 50/100"),
        ] {
            assert_eq!(show(text, &[how], lang).as_deref(), Ok(shown), "{text}");
        }
        assert!(show("40000", &[How::Roman(true)], "de").is_err());
        assert!(show("-1", &[How::CardText], "de").is_err());
        let both = show("21", &[How::CardText, How::Upper], "de");
        assert_eq!(both.as_deref(), Ok("EINUNDZWANZIG"));
    }
}
