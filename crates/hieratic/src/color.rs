//! Colours written as functions: `rgb(20, 40, 60)`, `luma(40%)`,
//! `cmyk(0%, 50%, 100%, 0%)`, `oklch(60% 0.15 250)` and so on. Word keeps
//! red, green and blue, so all of them become that.

use crate::values::Color;

/// A part of a colour from 0 to 1: a percentage, or a number out of `scale`.
fn part(s: &str, scale: f64) -> Option<f64> {
    let v = match s.strip_suffix('%') {
        Some(p) => p.parse::<f64>().ok()? / 100.0,
        None => s.parse::<f64>().ok()? / scale,
    };
    v.is_finite().then(|| v.clamp(0.0, 1.0))
}

fn hue(s: &str) -> Option<f64> {
    let v: f64 = s.strip_suffix("deg").unwrap_or(s).parse().ok()?;
    v.is_finite().then(|| v.rem_euclid(360.0))
}

fn rgb(r: f64, g: f64, b: f64) -> Color {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::Rgb(byte(r), byte(g), byte(b))
}

/// From the amount of light to the stored value.
fn stored(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

pub(crate) fn oklab(l: f64, a: f64, b: f64) -> Color {
    let l3 = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m3 = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s3 = (l - 0.089_484_177_5 * a - 1.291_485_548_0 * b).powi(3);
    rgb(
        stored(4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3),
        stored(-1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3),
        stored(-0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3),
    )
}

fn hsv(h: f64, s: f64, v: f64) -> Color {
    let c = v * s;
    let at = h / 60.0;
    let x = c * (1.0 - (at % 2.0 - 1.0).abs());
    let (r, g, b) = match at as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let rest = v - c;
    rgb(r + rest, g + rest, b + rest)
}

/// Reads a colour such as `rgb(1, 2, 3)`, in small letters with `_` for `-`.
pub(crate) fn function(s: &str) -> Result<Color, &'static str> {
    const WRONG: &str = "its numbers are wrong; write for example rgb(20, 40, 60), luma(40%), cmyk(0%, 50%, 100%, 0%), oklch(60% 0.15 250) or hsl(210, 50%, 40%)";
    let (name, args) = s
        .strip_suffix(')')
        .and_then(|s| s.split_once('('))
        .ok_or(WRONG)?;
    // Negative numbers were written with "-".
    let args = args.replace('_', "-");
    let args: Vec<&str> = args
        .split([',', ' ', '/'])
        .filter(|a| !a.is_empty())
        .take(6)
        .collect();
    let name = name.trim();
    let all = match name {
        "rgb" | "rgba" | "linear_rgb" | "oklab" | "oklch" | "hsl" | "hsla" | "hsv" => 3,
        "luma" | "gray" | "grey" => 1,
        "cmyk" => 4,
        _ => {
            return Err("the functions are rgb, luma, cmyk, oklab, oklch, hsl, hsv and linear-rgb");
        }
    };
    if name != "cmyk" && args.len() == all + 1 {
        return if part(args[all], 1.0) == Some(1.0) {
            function(&format!(
                "{name}({})",
                args[..all].join(" ").replace('-', "_")
            ))
        } else {
            Err(
                "colours in Word cover what is behind them; give a lighter colour, and \"opacity\" to shapes",
            )
        };
    }
    if args.len() != all {
        return Err(WRONG);
    }
    let color = (|| {
        let p = |i: usize, scale: f64| part(args[i], scale);
        let wide = |i: usize| {
            let v: f64 = args[i].parse().ok()?;
            (v.abs() <= 1.0).then_some(v)
        };
        Some(match name {
            "rgb" | "rgba" => rgb(p(0, 255.0)?, p(1, 255.0)?, p(2, 255.0)?),
            "linear_rgb" => rgb(stored(p(0, 1.0)?), stored(p(1, 1.0)?), stored(p(2, 1.0)?)),
            "cmyk" => {
                let light = 1.0 - p(3, 1.0)?;
                let ink = |i| Some((1.0 - p(i, 1.0)?) * light);
                rgb(ink(0)?, ink(1)?, ink(2)?)
            }
            "oklab" => oklab(p(0, 1.0)?, wide(1)?, wide(2)?),
            "oklch" => {
                let (chroma, turn) = (wide(1).filter(|c| *c >= 0.0)?, hue(args[2])?.to_radians());
                oklab(p(0, 1.0)?, chroma * turn.cos(), chroma * turn.sin())
            }
            "hsv" => hsv(hue(args[0])?, p(1, 1.0)?, p(2, 1.0)?),
            "hsl" | "hsla" => {
                let (s, l) = (p(1, 1.0)?, p(2, 1.0)?);
                let v = l + s * l.min(1.0 - l);
                let s = if v == 0.0 { 0.0 } else { 2.0 * (1.0 - l / v) };
                hsv(hue(args[0])?, s, v)
            }
            _ => {
                let v = p(0, 255.0)?;
                rgb(v, v, v)
            }
        })
    })();
    color.ok_or(WRONG)
}

/// The words of a text, where a colour such as `rgb(1, 2, 3)` is one.
pub(crate) fn words(s: &str) -> impl Iterator<Item = &str> {
    let mut rest = s;
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        if rest.is_empty() {
            return None;
        }
        let mut inside = false;
        let end = rest
            .find(|c: char| {
                inside = (inside || c == '(') && c != ')';
                c.is_whitespace() && !inside
            })
            .unwrap_or(rest.len());
        let (word, more) = rest.split_at(end);
        rest = more;
        Some(word)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functions_become_red_green_and_blue() {
        for (text, want) in [
            ("rgb(20, 40, 60)", 0x14_28_3C),
            ("rgb(100% 0% 50%)", 0xFF_00_80),
            ("luma(40%)", 0x66_66_66),
            ("cmyk(0%, 50%, 100%, 0%)", 0xFF_80_00),
            ("hsl(210, 50%, 40%)", 0x33_66_99),
            ("hsv(0deg, 100%, 50%)", 0x80_00_00),
            ("oklab(100%, 0, 0)", 0xFF_FF_FF),
            ("linear_rgb(1, 0, 0, 100%)", 0xFF_00_00),
        ] {
            assert_eq!(function(text), Ok(Color::hex(want)), "{text}");
        }
        // Green has a negative part here.
        let Ok(Color::Rgb(r, g, b)) = function("oklab(70%, _0.2, 0.1)") else {
            panic!()
        };
        assert!(g > r && g > b);
        for wrong in [
            "rgb(1, 2)",
            "rgb(a, b, c)",
            "foo(1)",
            "rgb(1,2,3,50%)",
            ")",
            "rgb(nan 1 1)",
        ] {
            assert!(function(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_function_is_one_word() {
        let all: Vec<&str> = words(" 1pt + rgb(1, 2, 3)  dashed (").collect();
        assert_eq!(all, ["1pt", "+", "rgb(1, 2, 3)", "dashed", "("]);
    }
}
