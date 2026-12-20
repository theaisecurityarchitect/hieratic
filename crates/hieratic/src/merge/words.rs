//! Numbers in words, up to 999 999 as in Word: in English, German, French,
//! Spanish, Italian and Dutch.

/// The largest number Word writes in words.
const MOST: u64 = 999_999;

fn known(n: u64, lang: &str) -> Result<(usize, &str), String> {
    let two = lang.get(..2).unwrap_or(lang);
    if !matches!(two, "en" | "de" | "fr" | "es" | "it" | "nl") {
        return Err(format!(
            "numbers in words are known in English, German, French, Spanish, Italian and Dutch, not in \"{two}\""
        ));
    }
    if n > MOST {
        return Err("numbers are written in words up to 999999".into());
    }
    Ok((usize::try_from(n).unwrap_or(0), two))
}

/// The word between an amount and its cents.
pub(super) fn and(lang: &str) -> Result<&'static str, String> {
    Ok(match known(0, lang)?.1 {
        "de" => "und",
        "fr" => "et",
        "es" => "y",
        "it" => "e",
        "nl" => "en",
        _ => "and",
    })
}

pub(super) fn cardinal(n: u64, lang: &str) -> Result<String, String> {
    let (n, lang) = known(n, lang)?;
    Ok(match lang {
        "de" => german(n),
        "fr" => french(n),
        "es" => spanish(n),
        "it" => italian(n),
        "nl" => dutch(n),
        _ => english(n),
    })
}

pub(super) fn ordinal(n: u64, lang: &str) -> Result<String, String> {
    let (n, lang) = known(n, lang)?;
    Ok(match lang {
        "de" => german_ordinal(n),
        "fr" => french_ordinal(n),
        "es" => spanish_ordinal(n),
        "it" => italian_ordinal(n),
        "nl" => dutch_ordinal(n),
        _ => english_ordinal(n),
    })
}

const EN: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const EN_TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// Puts the rest behind, if there is one.
fn with(front: String, gap: &str, rest: usize, words: fn(usize) -> String) -> String {
    if rest == 0 {
        front
    } else {
        format!("{front}{gap}{}", words(rest))
    }
}

fn english(n: usize) -> String {
    match n {
        0..20 => EN[n].into(),
        20..100 => with(EN_TENS[n / 10].into(), "-", n % 10, english),
        100..1000 => with(format!("{} hundred", EN[n / 100]), " ", n % 100, english),
        _ => with(
            format!("{} thousand", english(n / 1000)),
            " ",
            n % 1000,
            english,
        ),
    }
}

fn english_ordinal(n: usize) -> String {
    let words = english(n);
    let at = words.rfind([' ', '-']).map_or(0, |i| i + 1);
    let (front, last) = words.split_at(at);
    let last = match last {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        tens if tens.ends_with('y') => format!("{}ieth", &tens[..tens.len() - 1]),
        other => format!("{other}th"),
    };
    format!("{front}{last}")
}

const DE: [&str; 20] = [
    "null",
    "eins",
    "zwei",
    "drei",
    "vier",
    "fünf",
    "sechs",
    "sieben",
    "acht",
    "neun",
    "zehn",
    "elf",
    "zwölf",
    "dreizehn",
    "vierzehn",
    "fünfzehn",
    "sechzehn",
    "siebzehn",
    "achtzehn",
    "neunzehn",
];
const DE_TENS: [&str; 10] = [
    "", "", "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig", "neunzig",
];

/// A German number in front of another word: "ein", not "eins".
fn german_front(n: usize) -> String {
    let words = german(n);
    match words.strip_suffix("eins") {
        Some(front) => format!("{front}ein"),
        None => words,
    }
}

fn german(n: usize) -> String {
    match n {
        0..20 => DE[n].into(),
        20..100 if n.is_multiple_of(10) => DE_TENS[n / 10].into(),
        20..100 => format!("{}und{}", german_front(n % 10), DE_TENS[n / 10]),
        100..200 => with("hundert".into(), "", n % 100, german),
        200..1000 => with(format!("{}hundert", DE[n / 100]), "", n % 100, german),
        _ => {
            let front = format!("{}tausend", german_front(n / 1000));
            // "eintausendeinhunderteins", as Word writes it.
            let rest = n % 1000;
            if (100..200).contains(&rest) {
                format!("{front}ein{}", german(rest))
            } else {
                with(front, "", rest, german)
            }
        }
    }
}

fn german_ordinal(n: usize) -> String {
    let last = n % 100;
    let front = |words: &str| {
        let all = german(n);
        let cut = german(last).len();
        format!("{}{words}", &all[..all.len() - cut])
    };
    match last {
        1 => front("erste"),
        3 => front("dritte"),
        7 => front("siebte"),
        8 => front("achte"),
        _ if n == 0 || (1..20).contains(&last) => format!("{}te", german(n)),
        _ => format!("{}ste", german(n)),
    }
}

const FR: [&str; 20] = [
    "zéro", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze",
    "douze", "treize", "quatorze", "quinze", "seize", "dix-sept", "dix-huit", "dix-neuf",
];

fn french(n: usize) -> String {
    let tens = |word: &str, rest: usize| match rest {
        0 => word.to_owned(),
        1 | 11 => format!("{word} et {}", FR[rest]),
        _ => format!("{word}-{}", FR[rest]),
    };
    match n {
        0..20 => FR[n].into(),
        20..30 => tens("vingt", n - 20),
        30..40 => tens("trente", n - 30),
        40..50 => tens("quarante", n - 40),
        50..60 => tens("cinquante", n - 50),
        60..80 => tens("soixante", n - 60),
        80 => "quatre-vingts".into(),
        81..100 => format!("quatre-vingt-{}", FR[n - 80]),
        100..200 => with("cent".into(), " ", n % 100, french),
        200..1000 if n.is_multiple_of(100) => format!("{} cents", FR[n / 100]),
        200..1000 => format!("{} cent {}", FR[n / 100], french(n % 100)),
        1000..2000 => with("mille".into(), " ", n % 1000, french),
        _ => {
            let front = french(n / 1000);
            // The plural goes in front of "mille".
            let front = match front.strip_suffix("vingts") {
                Some(f) => format!("{f}vingt"),
                None => front
                    .strip_suffix("cents")
                    .map_or(front.clone(), |f| format!("{f}cent")),
            };
            with(format!("{front} mille"), " ", n % 1000, french)
        }
    }
}

fn french_ordinal(n: usize) -> String {
    if n == 1 {
        return "premier".into();
    }
    let words = french(n);
    if words.ends_with("cinq") {
        return format!("{words}uième");
    }
    if let Some(front) = words.strip_suffix("neuf") {
        return format!("{front}neuvième");
    }
    let front = words
        .strip_suffix("vingts")
        .map(|f| format!("{f}vingt"))
        .or_else(|| words.strip_suffix("cents").map(|f| format!("{f}cent")))
        .unwrap_or(words);
    format!("{}ième", front.strip_suffix('e').unwrap_or(&front))
}

const ES: [&str; 30] = [
    "cero",
    "uno",
    "dos",
    "tres",
    "cuatro",
    "cinco",
    "seis",
    "siete",
    "ocho",
    "nueve",
    "diez",
    "once",
    "doce",
    "trece",
    "catorce",
    "quince",
    "dieciséis",
    "diecisiete",
    "dieciocho",
    "diecinueve",
    "veinte",
    "veintiuno",
    "veintidós",
    "veintitrés",
    "veinticuatro",
    "veinticinco",
    "veintiséis",
    "veintisiete",
    "veintiocho",
    "veintinueve",
];
const ES_TENS: [&str; 10] = [
    "",
    "",
    "",
    "treinta",
    "cuarenta",
    "cincuenta",
    "sesenta",
    "setenta",
    "ochenta",
    "noventa",
];
const ES_HUNDREDS: [&str; 10] = [
    "",
    "ciento",
    "doscientos",
    "trescientos",
    "cuatrocientos",
    "quinientos",
    "seiscientos",
    "setecientos",
    "ochocientos",
    "novecientos",
];

fn spanish(n: usize) -> String {
    match n {
        0..30 => ES[n].into(),
        30..100 => with(ES_TENS[n / 10].into(), " y ", n % 10, spanish),
        100 => "cien".into(),
        101..1000 => with(ES_HUNDREDS[n / 100].into(), " ", n % 100, spanish),
        1000..2000 => with("mil".into(), " ", n % 1000, spanish),
        _ => {
            let front = spanish(n / 1000);
            let front = match front.strip_suffix("veintiuno") {
                Some(f) => format!("{f}veintiún"),
                None => front
                    .strip_suffix("uno")
                    .map_or(front.clone(), |f| format!("{f}un")),
            };
            with(format!("{front} mil"), " ", n % 1000, spanish)
        }
    }
}

fn spanish_ordinal(n: usize) -> String {
    const ONES: [&str; 13] = [
        "",
        "primero",
        "segundo",
        "tercero",
        "cuarto",
        "quinto",
        "sexto",
        "séptimo",
        "octavo",
        "noveno",
        "décimo",
        "undécimo",
        "duodécimo",
    ];
    const TENS: [&str; 10] = [
        "",
        "decimo",
        "vigésimo",
        "trigésimo",
        "cuadragésimo",
        "quincuagésimo",
        "sexagésimo",
        "septuagésimo",
        "octogésimo",
        "nonagésimo",
    ];
    const HUNDREDS: [&str; 10] = [
        "",
        "centésimo",
        "ducentésimo",
        "tricentésimo",
        "cuadringentésimo",
        "quingentésimo",
        "sexcentésimo",
        "septingentésimo",
        "octingentésimo",
        "noningentésimo",
    ];
    match n {
        0 => "cero".into(),
        1..13 => ONES[n].into(),
        18 => "decimoctavo".into(),
        13..20 => format!("decimo{}", ONES[n - 10]),
        20..100 => with(TENS[n / 10].into(), " ", n % 10, spanish_ordinal),
        100..1000 => with(HUNDREDS[n / 100].into(), " ", n % 100, spanish_ordinal),
        1000..2000 => with("milésimo".into(), " ", n % 1000, spanish_ordinal),
        _ => {
            let front = spanish(n / 1000 * 1000).replace(' ', "");
            let front = front.strip_suffix("mil").unwrap_or(&front).to_owned();
            with(format!("{front}milésimo"), " ", n % 1000, spanish_ordinal)
        }
    }
}

const IT: [&str; 20] = [
    "zero",
    "uno",
    "due",
    "tre",
    "quattro",
    "cinque",
    "sei",
    "sette",
    "otto",
    "nove",
    "dieci",
    "undici",
    "dodici",
    "tredici",
    "quattordici",
    "quindici",
    "sedici",
    "diciassette",
    "diciotto",
    "diciannove",
];
const IT_TENS: [&str; 10] = [
    "",
    "",
    "venti",
    "trenta",
    "quaranta",
    "cinquanta",
    "sessanta",
    "settanta",
    "ottanta",
    "novanta",
];

fn italian(n: usize) -> String {
    match n {
        0..20 => IT[n].into(),
        20..100 => {
            let tens = IT_TENS[n / 10];
            match n % 10 {
                0 => tens.into(),
                one @ (1 | 8) => format!("{}{}", &tens[..tens.len() - 1], IT[one]),
                3 => format!("{tens}tré"),
                one => format!("{tens}{}", IT[one]),
            }
        }
        100..200 => with("cento".into(), "", n % 100, italian),
        200..1000 => with(format!("{}cento", IT[n / 100]), "", n % 100, italian),
        1000..2000 => with("mille".into(), "", n % 1000, italian),
        _ => {
            let front = italian(n / 1000).replace("tré", "tre");
            let front = match front.strip_suffix("uno") {
                Some(f) => format!("{f}un"),
                None => front,
            };
            with(format!("{front}mila"), "", n % 1000, italian)
        }
    }
}

fn italian_ordinal(n: usize) -> String {
    const ONES: [&str; 11] = [
        "zeresimo", "primo", "secondo", "terzo", "quarto", "quinto", "sesto", "settimo", "ottavo",
        "nono", "decimo",
    ];
    if n <= 10 {
        return ONES[n].into();
    }
    let words = italian(n);
    if let Some(front) = words.strip_suffix("mila") {
        return format!("{front}millesimo");
    }
    if let Some(front) = words.strip_suffix("tré") {
        return format!("{front}treesimo");
    }
    let tenth = (n % 100) / 10;
    // The vowel at the end stays in "ventiseiesimo".
    if n % 10 == 6 && tenth != 1 {
        return format!("{words}esimo");
    }
    let mut front = words;
    front.pop();
    format!("{front}esimo")
}

const NL: [&str; 20] = [
    "nul",
    "een",
    "twee",
    "drie",
    "vier",
    "vijf",
    "zes",
    "zeven",
    "acht",
    "negen",
    "tien",
    "elf",
    "twaalf",
    "dertien",
    "veertien",
    "vijftien",
    "zestien",
    "zeventien",
    "achttien",
    "negentien",
];
const NL_TENS: [&str; 10] = [
    "", "", "twintig", "dertig", "veertig", "vijftig", "zestig", "zeventig", "tachtig", "negentig",
];

fn dutch(n: usize) -> String {
    match n {
        0..20 => NL[n].into(),
        20..100 => match n % 10 {
            0 => NL_TENS[n / 10].into(),
            one @ (2 | 3) => format!("{}ën{}", NL[one], NL_TENS[n / 10]),
            one => format!("{}en{}", NL[one], NL_TENS[n / 10]),
        },
        100..200 => with("honderd".into(), "", n % 100, dutch),
        200..1000 => with(format!("{}honderd", NL[n / 100]), "", n % 100, dutch),
        1000..2000 => with("duizend".into(), " ", n % 1000, dutch),
        _ => with(format!("{}duizend", dutch(n / 1000)), " ", n % 1000, dutch),
    }
}

fn dutch_ordinal(n: usize) -> String {
    let words = dutch(n);
    let last = n % 100;
    let cut = |end: &str, new: &str| {
        let front = words.strip_suffix(end).unwrap_or(&words);
        format!("{front}{new}")
    };
    match last {
        1 => cut("een", "eerste"),
        3 => cut("drie", "derde"),
        8 => format!("{words}ste"),
        _ if n == 0 || (2..20).contains(&last) => format!("{words}de"),
        _ => format!("{words}ste"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_words() {
        for (lang, pairs) in [
            (
                "en",
                &[
                    (0, "zero"),
                    (40, "forty"),
                    (115, "one hundred fifteen"),
                    (1234, "one thousand two hundred thirty-four"),
                    (
                        999_999,
                        "nine hundred ninety-nine thousand nine hundred ninety-nine",
                    ),
                ][..],
            ),
            (
                "de",
                &[
                    (1, "eins"),
                    (31, "einunddreißig"),
                    (101, "hunderteins"),
                    (1101, "eintausendeinhunderteins"),
                    (21_000, "einundzwanzigtausend"),
                    (
                        999_999,
                        "neunhundertneunundneunzigtausendneunhundertneunundneunzig",
                    ),
                ],
            ),
            (
                "fr",
                &[
                    (21, "vingt et un"),
                    (71, "soixante et onze"),
                    (80, "quatre-vingts"),
                    (91, "quatre-vingt-onze"),
                    (200, "deux cents"),
                    (1001, "mille un"),
                    (80_000, "quatre-vingt mille"),
                    (200_300, "deux cent mille trois cents"),
                ],
            ),
            (
                "es",
                &[
                    (22, "veintidós"),
                    (31, "treinta y uno"),
                    (100, "cien"),
                    (555, "quinientos cincuenta y cinco"),
                    (21_000, "veintiún mil"),
                    (101_001, "ciento un mil uno"),
                ],
            ),
            (
                "it",
                &[
                    (21, "ventuno"),
                    (23, "ventitré"),
                    (28, "ventotto"),
                    (101, "centouno"),
                    (2000, "duemila"),
                    (21_000, "ventunmila"),
                ],
            ),
            (
                "nl",
                &[
                    (22, "tweeëntwintig"),
                    (41, "eenenveertig"),
                    (365, "driehonderdvijfenzestig"),
                    (2300, "tweeduizend driehonderd"),
                ],
            ),
        ] {
            for (n, words) in pairs {
                assert_eq!(cardinal(*n, lang).as_deref(), Ok(*words));
            }
        }
        assert!(cardinal(1_000_000, "en").is_err());
        assert!(cardinal(1, "ja").is_err());
    }

    #[test]
    fn places_in_words() {
        for (lang, pairs) in [
            (
                "en",
                &[
                    (1, "first"),
                    (12, "twelfth"),
                    (20, "twentieth"),
                    (32, "thirty-second"),
                    (100, "one hundredth"),
                ][..],
            ),
            (
                "de",
                &[
                    (1, "erste"),
                    (3, "dritte"),
                    (8, "achte"),
                    (12, "zwölfte"),
                    (20, "zwanzigste"),
                    (101, "hunderterste"),
                    (1000, "eintausendste"),
                ],
            ),
            (
                "fr",
                &[
                    (1, "premier"),
                    (4, "quatrième"),
                    (5, "cinquième"),
                    (9, "neuvième"),
                    (21, "vingt et unième"),
                    (80, "quatre-vingtième"),
                    (200, "deux centième"),
                ],
            ),
            (
                "es",
                &[
                    (3, "tercero"),
                    (17, "decimoséptimo"),
                    (18, "decimoctavo"),
                    (21, "vigésimo primero"),
                    (2000, "dosmilésimo"),
                ],
            ),
            (
                "it",
                &[
                    (6, "sesto"),
                    (11, "undicesimo"),
                    (16, "sedicesimo"),
                    (23, "ventitreesimo"),
                    (26, "ventiseiesimo"),
                    (100, "centesimo"),
                    (2000, "duemillesimo"),
                ],
            ),
            (
                "nl",
                &[
                    (1, "eerste"),
                    (3, "derde"),
                    (8, "achtste"),
                    (12, "twaalfde"),
                    (21, "eenentwintigste"),
                    (101, "honderdeerste"),
                ],
            ),
        ] {
            for (n, words) in pairs {
                assert_eq!(ordinal(*n, lang).as_deref(), Ok(*words));
            }
        }
    }
}
