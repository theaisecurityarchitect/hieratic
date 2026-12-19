//! The quotation marks of a language.

/// The quote marks of a language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quotes {
    /// Opens a quotation within a quotation.
    pub single_open: &'static str,
    /// Closes a quotation within a quotation.
    pub single_close: &'static str,
    /// Opens a quotation.
    pub double_open: &'static str,
    /// Closes a quotation.
    pub double_close: &'static str,
}

const fn quotes(
    single_open: &'static str,
    single_close: &'static str,
    double_open: &'static str,
    double_close: &'static str,
) -> Quotes {
    Quotes {
        single_open,
        single_close,
        double_open,
        double_close,
    }
}

const DEFAULT: Quotes = quotes("\u{2018}", "\u{2019}", "\u{201c}", "\u{201d}");
const LOW_HIGH: Quotes = quotes("\u{201a}", "\u{2018}", "\u{201e}", "\u{201c}");
const GUILLEMETS_IN: Quotes = quotes("\u{203a}", "\u{2039}", "\u{bb}", "\u{ab}");
const GUILLEMETS_OUT: Quotes = quotes("\u{2039}", "\u{203a}", "\u{ab}", "\u{bb}");

impl Quotes {
    /// The marks for a language and region. `alternative` asks for the
    /// second convention of languages that have two, such as guillemets in
    /// German.
    pub fn of(lang: &str, region: Option<&str>, alternative: bool) -> Self {
        let lang = lang.to_ascii_lowercase();
        let region = region.map(str::to_ascii_uppercase);
        let region = region.as_deref();
        match lang.as_str() {
            "de" if matches!(region, Some("CH" | "LI")) => {
                if alternative {
                    LOW_HIGH
                } else {
                    GUILLEMETS_OUT
                }
            }
            "fr" if region == Some("CH") => {
                if alternative {
                    DEFAULT
                } else {
                    quotes(
                        "\u{2039}\u{202f}",
                        "\u{202f}\u{203a}",
                        "\u{ab}\u{202f}",
                        "\u{202f}\u{bb}",
                    )
                }
            }
            "cs" | "da" | "de" | "sk" | "sl" if alternative => GUILLEMETS_IN,
            "cs" | "de" | "et" | "is" | "lt" | "lv" | "sk" | "sl" => LOW_HIGH,
            "da" => DEFAULT,
            "fr" if alternative => DEFAULT,
            "fr" => quotes("\u{201c}", "\u{201d}", "\u{ab}\u{202f}", "\u{202f}\u{bb}"),
            "fi" | "sv" if alternative => quotes("\u{2019}", "\u{2019}", "\u{bb}", "\u{bb}"),
            "bs" | "fi" | "sv" => quotes("\u{2019}", "\u{2019}", "\u{201d}", "\u{201d}"),
            "it" if alternative => DEFAULT,
            "la" if alternative => {
                quotes("\u{201c}", "\u{201d}", "\u{ab}\u{202f}", "\u{202f}\u{bb}")
            }
            "it" | "la" => quotes("\u{201c}", "\u{201d}", "\u{ab}", "\u{bb}"),
            "es" if matches!(region, Some("ES") | None) => {
                quotes("\u{201c}", "\u{201d}", "\u{ab}", "\u{bb}")
            }
            "hu" | "pl" | "ro" => quotes("\u{2019}", "\u{2019}", "\u{201e}", "\u{201d}"),
            "no" | "nb" | "nn" if alternative => LOW_HIGH,
            "no" | "nb" | "nn" => quotes("\u{2019}", "\u{2019}", "\u{ab}", "\u{bb}"),
            "ru" | "uk" => quotes("\u{201e}", "\u{201c}", "\u{ab}", "\u{bb}"),
            "el" => quotes("\u{2018}", "\u{2019}", "\u{ab}", "\u{bb}"),
            "he" => quotes("\u{2019}", "\u{2019}", "\u{201d}", "\u{201d}"),
            "hr" => quotes("\u{2018}", "\u{2019}", "\u{201e}", "\u{201d}"),
            "bg" => quotes("\u{2019}", "\u{2019}", "\u{201e}", "\u{201c}"),
            "ar" if !alternative => quotes("\u{2019}", "\u{2018}", "\u{ab}", "\u{bb}"),
            "ar" | "fa" | "ur" | "ps" | "yi" | "dv" | "sd" | "ug" | "ku" => {
                quotes("\u{2019}", "\u{2018}", "\u{201d}", "\u{201c}")
            }
            _ => DEFAULT,
        }
    }
}
