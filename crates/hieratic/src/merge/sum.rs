//! Formulas in fields, such as `= { MERGEFIELD Price } * 1,19`.

use super::look::{decimal_sign, read_number};
use crate::data::locale_of_lang;
use crate::format::Decimal;

/// How deep a formula can be nested.
const MAX_DEPTH: usize = 40;
/// The longest formula, in pieces.
const MAX_PIECES: usize = 2000;

/// A piece of a formula as it stands in the file.
pub(super) enum Bit {
    /// Text of the formula itself.
    Text(String),
    /// The value of a field in it.
    Value(String, Option<Decimal>),
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(Decimal),
    Name(String),
    Sign(&'static str),
}

/// What a formula gives: the number, and the text it is shown as without a
/// picture.
pub(super) fn work_out(bits: &[Bit], lang: &str) -> Result<(Decimal, String), String> {
    let mut money = None;
    let mut grouped = false;
    let mut places = 2;
    let tokens = read(bits, lang, &mut money, &mut grouped, &mut places)?;
    if tokens.len() > MAX_PIECES {
        return Err("the formula is too long".into());
    }
    let mut reader = Reader {
        tokens: &tokens,
        at: 0,
        depth: 0,
    };
    let value = reader.compare()?;
    if reader.at < tokens.len() {
        return Err("the formula cannot be read to its end".into());
    }
    let value = value.round(places);
    let decimal = decimal_sign(lang);
    let shown = if let Some(sign) = money {
        let minus = if value.is_negative() { "-" } else { "" };
        let size = if minus.is_empty() {
            value
        } else {
            value.negated()
        };
        format!("{minus}{} {sign}", locale_of_lang(lang).number(size, 2))
    } else {
        let text = value.fixed(places);
        let text = text.trim_end_matches('0').trim_end_matches('.');
        match text.split_once('.') {
            _ if grouped => {
                let places = text.split_once('.').map_or(0, |(_, d)| d.len());
                let shown = locale_of_lang(lang).number(value, u32::try_from(places).unwrap_or(0));
                shown.replace('\u{2212}', "-")
            }
            Some((whole, rest)) => format!("{whole}{decimal}{rest}"),
            None => text.to_owned(),
        }
    };
    Ok((value, shown))
}

fn is_money(c: char) -> bool {
    matches!(c, '$' | '€' | '£' | '¥')
}

fn read(
    bits: &[Bit],
    lang: &str,
    money: &mut Option<char>,
    grouped: &mut bool,
    places: &mut u32,
) -> Result<Vec<Token>, String> {
    let decimal = decimal_sign(lang);
    let mut out = Vec::new();
    let mut within = 0usize;
    for bit in bits {
        let text = match bit {
            Bit::Value(text, number) => {
                let n = number
                    .or_else(|| read_number(text, lang))
                    .ok_or_else(|| format!("\"{}\" is no number", crate::edit::shorten(text)))?;
                *money = money.or_else(|| text.chars().find(|c| is_money(*c)));
                *grouped |=
                    number.is_none() && text.chars().filter(|c| matches!(c, '.' | ',')).count() > 1;
                *places = (*places).max(n.places().min(6));
                out.push(Token::Number(n));
                continue;
            }
            Bit::Text(text) => text,
        };
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            if is_money(c) {
                *money = money.or(Some(c));
                i += 1;
                continue;
            }
            if c.is_ascii_digit()
                || matches!(c, '.' | ',')
                    && digit(i + 1)
                    && !(c == ',' && within > 0 && decimal == '.')
            {
                let mut end = i;
                while digit(end)
                    || matches!(chars.get(end), Some('.' | ','))
                        && digit(end + 1)
                        && !(chars[end] == ',' && within > 0 && decimal == '.')
                {
                    end += 1;
                }
                let word: String = chars[i..end].iter().collect();
                let n = read_number(&word, lang)
                    .ok_or_else(|| format!("\"{}\" is no number", crate::edit::shorten(&word)))?;
                *places = (*places).max(n.places().min(6));
                *grouped |= word.contains('.') && word.contains(',');
                out.push(Token::Number(n));
                i = end;
                continue;
            }
            if c.is_alphabetic() {
                let end = i + chars[i..]
                    .iter()
                    .take_while(|c| c.is_alphanumeric())
                    .count();
                out.push(Token::Name(
                    chars[i..end]
                        .iter()
                        .collect::<String>()
                        .to_ascii_uppercase(),
                ));
                i = end;
                continue;
            }
            let two: String = chars[i..].iter().take(2).collect();
            let sign = match two.as_str() {
                "<=" => "<=",
                ">=" => ">=",
                "<>" => "<>",
                _ => match c {
                    '+' => "+",
                    '-' | '\u{2212}' => "-",
                    '*' => "*",
                    '/' => "/",
                    '^' => "^",
                    '%' => "%",
                    '(' => "(",
                    ')' => ")",
                    ';' | ',' => ";",
                    '=' => "=",
                    '<' => "<",
                    '>' => ">",
                    _ => return Err(format!("\"{c}\" has no meaning in a formula")),
                },
            };
            match sign {
                "(" => within += 1,
                ")" => within = within.saturating_sub(1),
                _ => {}
            }
            out.push(Token::Sign(sign));
            i += sign.len();
        }
    }
    Ok(out)
}

struct Reader<'t> {
    tokens: &'t [Token],
    at: usize,
    depth: usize,
}

type Done = Result<Decimal, String>;

fn too_large<E>(_: E) -> String {
    "the result cannot be worked out: it is too large, or something is divided by zero".into()
}

fn truth(yes: bool) -> Decimal {
    Decimal::from_int(i64::from(yes))
}

impl Reader<'_> {
    fn sign(&self) -> Option<&'static str> {
        match self.tokens.get(self.at) {
            Some(Token::Sign(s)) => Some(s),
            _ => None,
        }
    }

    fn take(&mut self, signs: &[&str]) -> Option<&'static str> {
        let sign = self.sign().filter(|s| signs.contains(s))?;
        self.at += 1;
        Some(sign)
    }

    fn compare(&mut self) -> Done {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("the formula stands too deep in brackets".into());
        }
        let mut left = self.sum()?;
        while let Some(sign) = self.take(&["=", "<>", "<", ">", "<=", ">="]) {
            let right = self.sum()?;
            let order = left.cmp_value(&right).ok_or_else(|| too_large(()))?;
            left = truth(match sign {
                "=" => order.is_eq(),
                "<>" => order.is_ne(),
                "<" => order.is_lt(),
                ">" => order.is_gt(),
                "<=" => order.is_le(),
                _ => order.is_ge(),
            });
        }
        self.depth -= 1;
        Ok(left)
    }

    fn sum(&mut self) -> Done {
        let mut left = self.product()?;
        while let Some(sign) = self.take(&["+", "-"]) {
            let right = self.product()?;
            left = if sign == "+" {
                left.plus(right)
            } else {
                left.minus(right)
            }
            .map_err(too_large)?;
        }
        Ok(left)
    }

    fn product(&mut self) -> Done {
        let mut left = self.power()?;
        while let Some(sign) = self.take(&["*", "/"]) {
            let right = self.power()?;
            left = if sign == "*" {
                left.times_rounded(right, 10)
            } else {
                left.over(right)
            }
            .map_err(too_large)?;
        }
        Ok(left)
    }

    fn power(&mut self) -> Done {
        let mut left = self.value()?;
        while self.take(&["^"]).is_some() {
            let right = self.value()?;
            let times = right
                .fixed(0)
                .parse::<u32>()
                .ok()
                .filter(|n| *n <= 100 && right.round(0) == right.round(right.places()))
                .ok_or("a power in a formula is a whole number from 0 to 100")?;
            let mut out = Decimal::from_int(1);
            for _ in 0..times {
                out = out.times_rounded(left, 10).map_err(too_large)?;
            }
            left = out;
        }
        Ok(left)
    }

    fn value(&mut self) -> Done {
        let mut minus = false;
        while let Some(sign) = self.take(&["+", "-"]) {
            minus ^= sign == "-";
        }
        let token = self
            .tokens
            .get(self.at)
            .ok_or("the formula ends where a number is expected")?;
        self.at += 1;
        let mut n = match token {
            Token::Number(n) => *n,
            Token::Sign("(") => {
                let n = self.compare()?;
                self.take(&[")"])
                    .ok_or("a bracket in the formula is not closed")?;
                n
            }
            Token::Name(name) => self.function(name)?,
            Token::Sign(sign) => {
                return Err(format!("\"{sign}\" stands where a number is expected"));
            }
        };
        while self.take(&["%"]).is_some() {
            n = n.over(Decimal::from_int(100)).map_err(too_large)?;
        }
        Ok(if minus { n.negated() } else { n })
    }

    fn function(&mut self, name: &str) -> Done {
        if matches!(name, "TRUE" | "FALSE") && self.sign() != Some("(") {
            return Ok(truth(name == "TRUE"));
        }
        self.take(&["("]).ok_or_else(|| {
            format!(
                "\"{}\" is a place Word looks up itself",
                crate::edit::shorten(name)
            )
        })?;
        let mut values = Vec::new();
        if self.sign() != Some(")") {
            loop {
                values.push(self.compare()?);
                if self.take(&[";"]).is_none() {
                    break;
                }
            }
        }
        self.take(&[")"])
            .ok_or("a bracket in the formula is not closed")?;
        let best = |wanted: std::cmp::Ordering| {
            let mut all = values.iter().copied();
            let first = all.next()?;
            all.try_fold(first, |best, n| {
                Some(if n.cmp_value(&best)? == wanted {
                    n
                } else {
                    best
                })
            })
        };
        let sum = || {
            values
                .iter()
                .try_fold(Decimal::from_int(0), |sum, n| sum.plus(*n))
                .map_err(too_large)
        };
        let size = |n: Decimal| if n.is_negative() { n.negated() } else { n };
        // Towards zero, as Word does it.
        let whole = |n: Decimal| {
            let text = size(n).fixed(n.places());
            let cut = Decimal::parse(text.split('.').next().unwrap_or("0"));
            cut.map(|c| if n.is_negative() { c.negated() } else { c })
        };
        let result = match (name, values.as_slice()) {
            ("SUM", _) => Some(sum()?),
            ("COUNT", _) => i64::try_from(values.len()).ok().map(Decimal::from_int),
            ("AVERAGE", [_, ..]) => {
                let count = Decimal::from_int(i64::try_from(values.len()).unwrap_or(1));
                Some(sum()?.over(count).map_err(too_large)?)
            }
            ("PRODUCT", [_, ..]) => Some(
                values
                    .iter()
                    .try_fold(Decimal::from_int(1), |p, n| p.times_rounded(*n, 10))
                    .map_err(too_large)?,
            ),
            ("MIN", [_, ..]) => best(std::cmp::Ordering::Less),
            ("MAX", [_, ..]) => best(std::cmp::Ordering::Greater),
            ("ABS", [n]) => Some(size(*n)),
            ("INT", [n]) => whole(*n),
            ("SIGN", [n]) => Some(if n.is_zero() {
                truth(false)
            } else if n.is_negative() {
                Decimal::from_int(-1)
            } else {
                truth(true)
            }),
            ("ROUND", [n]) => Some(n.round(0)),
            ("ROUND", [n, places]) => places
                .fixed(0)
                .parse()
                .ok()
                .map(|p: u32| n.round(p.min(10))),
            ("MOD", [n, by]) => {
                let times = whole(n.over(*by).map_err(too_large)?).ok_or_else(|| too_large(()))?;
                let less = times.times(*by).map_err(too_large)?;
                Some(n.minus(less).map_err(too_large)?)
            }
            ("IF", [test, yes, no]) => Some(if test.is_zero() { *no } else { *yes }),
            ("NOT", [n]) => Some(truth(n.is_zero())),
            ("AND", [_, ..]) => Some(truth(values.iter().all(|n| !n.is_zero()))),
            ("OR", [_, ..]) => Some(truth(values.iter().any(|n| !n.is_zero()))),
            _ => None,
        };
        result.ok_or_else(|| {
            format!(
                "the function \"{}\" is not known in a formula, or has the wrong number of values",
                crate::edit::shorten(name)
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_work_like_in_word() {
        for (formula, shown) in [
            ("10/4", "2,5"),
            ("1/3", "0,33"),
            ("2*3+4", "10"),
            ("2^3", "8"),
            ("10%", "0,1"),
            ("100*19%", "19"),
            ("-2+5", "3"),
            ("(1+2)*3", "9"),
            ("1234,50+1", "1235,5"),
            ("3-5", "-2"),
            ("SUM(1;2)", "3"),
            ("ROUND(1,256;2)", "1,26"),
            ("1 > 2", "0"),
            ("MAX(1;5;3) - MIN(2;1)", "4"),
            ("IF(1>2;5;6)", "6"),
            ("AND(1;0)", "0"),
            ("INT(5,7) + ABS(-3) + MOD(7;4)", "11"),
            ("AVERAGE(1;2;6)", "3"),
            ("-2^2", "4"),
            ("2+3*4^2/8-1", "7"),
            ("10 - 2 - 3", "5"),
            ("1234567,125", "1234567,125"),
            ("0,005", "0,005"),
            ("12,50 € + 1", "13,50 €"),
        ] {
            let done = work_out(&[Bit::Text(formula.into())], "de-DE");
            assert_eq!(done.map(|(_, s)| s).as_deref(), Ok(shown), "{formula}");
        }
        let done = work_out(
            &[
                Bit::Value("1.234,50".into(), None),
                Bit::Text(" * 2".into()),
            ],
            "de",
        );
        assert_eq!(done.map(|(_, s)| s).as_deref(), Ok("2.469"));
        let done = work_out(&[Bit::Text("MAX(1,2) + 1,000".into())], "en");
        assert_eq!(done.map(|(_, s)| s).as_deref(), Ok("1002"));
        for formula in [
            "5/0",
            "1;2",
            "SUM(ABOVE)",
            "A1",
            "(1",
            "1+",
            "",
            "2^200",
            "#",
        ] {
            let done = work_out(&[Bit::Text(formula.into())], "de");
            assert!(done.is_err(), "{formula}");
        }
        let deep = "(".repeat(5000);
        assert!(work_out(&[Bit::Text(deep)], "de").is_err());
    }
}
