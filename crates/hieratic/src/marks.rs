//! Signs of Markdown in a text. The format has elements for what they mean,
//! so they are printed as they stand, which nobody wants who wrote them.
//!
//! Only what is hardly ever meant as it stands is told: a footnote sign, a
//! product of numbers or a row headed "# of items" is none of it.

use serde_json::{Map, Value};

use crate::decode::Problem;

/// How a text stands where it is written.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// In a list of blocks, where a text is a paragraph.
    Blocks,
    /// At the start of a paragraph.
    Start,
    /// Further on in one, or in the cell of a table.
    Within,
    /// Nowhere: it is a name, a setting or a source.
    Unread,
}

/// Looks through a value of the document, up to `most` findings.
pub(crate) fn look(value: &Value, path: String, most: usize, out: &mut Vec<Problem>) {
    walk(value, &path, Place::Blocks, most, out);
}

/// Looks through the changes to a file.
pub(crate) fn look_at_changes(value: &Value, most: usize, out: &mut Vec<Problem>) {
    for (i, change) in value.as_array().into_iter().flatten().enumerate() {
        let path = format!("/changes/{i}");
        let Value::Object(map) = change else {
            continue;
        };
        for (old, new) in map
            .get("replace")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let path = format!("{path}/replace/{}", super::warnings::pointer(old));
            walk(new, &path, Place::Within, most, out);
        }
        if let Some(add) = map.get("add") {
            walk(add, &format!("{path}/add"), Place::Within, most, out);
        }
        object(map, &path, Place::Start, most, out);
    }
}

/// How deep the elements are nested was bounded when the JSON was read.
fn walk(value: &Value, path: &str, place: Place, most: usize, out: &mut Vec<Problem>) {
    if out.len() >= most {
        return;
    }
    match value {
        Value::String(text) if place != Place::Unread => {
            let found = signs(text, place != Place::Within);
            for (sign, hint) in found.into_iter().flatten() {
                if out.len() < most {
                    out.push(Problem {
                        path: path.to_owned(),
                        message: format!(
                            "\"{sign}\" is printed as it stands: texts are not read as Markdown"
                        ),
                        hint: Some(hint.into()),
                    });
                }
            }
        }
        Value::Array(list) => {
            for (i, one) in list.iter().enumerate() {
                let place = match place {
                    // A list in a list of blocks is one paragraph in pieces.
                    Place::Blocks if one.is_array() => Place::Start,
                    Place::Start if i > 0 => Place::Within,
                    place => place,
                };
                walk(one, &format!("{path}/{i}"), place, most, out);
            }
        }
        Value::Object(map) => object(map, path, place, most, out),
        _ => {}
    }
}

fn object(map: &Map<String, Value>, path: &str, place: Place, most: usize, out: &mut Vec<Problem>) {
    let tag = map.get("type").and_then(Value::as_str);
    let tag = tag.map(crate::model::block_tag);
    // Their texts are sources, or go into a picture.
    let source = matches!(
        tag.as_deref(),
        Some("code" | "math" | "equation" | "barcode" | "diagram" | "chart" | "field")
    );
    let line = match place {
        Place::Blocks => Place::Start,
        place => place,
    };
    for (key, value) in map {
        let inner = match key.replace('-', "_").as_str() {
            _ if source => Place::Unread,
            "content" | "items" | "options" | "description" => match place {
                Place::Within => Place::Within,
                _ => Place::Blocks,
            },
            "text" | "caption" | "term" | "attribution" | "comment" | "title" => line,
            "cells" | "rows" | "header" | "footer" | "first_header" | "first_footer"
            | "even_header" | "even_footer" | "background" | "foreground" => Place::Within,
            _ => Place::Unread,
        };
        if inner != Place::Unread || value.is_array() || value.is_object() {
            let path = format!("{path}/{}", super::warnings::pointer(key));
            walk(value, &path, inner, most, out);
        }
    }
}

type Sign = Option<(&'static str, &'static str)>;

/// The signs in a text, each once, with what to write in their place.
fn signs(text: &str, start: bool) -> [Sign; 5] {
    let line = |sign: &str| {
        start
            && text
                .strip_prefix(sign)
                .is_some_and(|rest| rest.starts_with(|c: char| !c.is_whitespace()))
    };
    let hashes = text.bytes().take_while(|b| *b == b'#').count();
    let first = if (1..=6).contains(&hashes) && line(&format!("{} ", "#".repeat(hashes))) {
        Some((
            "#",
            "write a heading as {\"type\": \"heading\", \"level\": 1, \"text\": \"…\"}, with the level it has",
        ))
    } else if line("- ") || line("* ") {
        Some((
            if text.starts_with('-') { "-" } else { "*" },
            "write a list as {\"type\": \"list\", \"items\": [\"…\", \"…\"]}",
        ))
    } else {
        None
    };
    let fence = text.contains("```");
    [
        first,
        pair(text, '*', 2).then_some((
            "**",
            "write a paragraph in pieces: [\"… \", {\"type\": \"strong\", \"text\": \"…\"}, \" …\"]",
        )),
        (fence || pair(text, '`', 1)).then_some((
            if fence { "```" } else { "`" },
            "write {\"type\": \"code\", \"text\": \"…\"}, as a block or as a piece of a paragraph",
        )),
        address(text),
        (text.contains("|---") || text.contains("| ---") || text.contains("|:-")).then_some((
            "|---",
            "write a table as {\"type\": \"table\", \"header\": [[\"…\"]], \"rows\": [[\"…\"]]}",
        )),
    ]
}

/// Whether two signs stand close around words, as those of Markdown do:
/// `**so**`, but not `2**3**4` and not `0.05**`. A sign is a run of at least
/// so many of a character.
fn pair(text: &str, sign: char, least: usize) -> bool {
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let mut open = false;
    let mut last = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != sign {
            last = Some(c);
            continue;
        }
        let mut run = 1;
        while chars.next_if_eq(&sign).is_some() {
            run += 1;
        }
        let next = chars.peek().copied();
        if run >= least {
            if open && !blank(last) && !word(next) {
                return true;
            }
            open |= !blank(next) && !word(last);
        }
        last = Some(sign);
    }
    false
}

/// A link or a picture: `[words](https://…)`, `![words](file.png)`.
fn address(text: &str) -> Sign {
    // Every part of the text is looked at once, however many brackets it has.
    let end = text.rfind(')')?;
    let mut from = 0;
    while let Some(at) = text[from..].find("](").map(|at| at + from) {
        if at > end {
            return None;
        }
        let open = text[from..at].rfind('[').map(|open| open + from);
        from = at + 2;
        let target = &text[from..];
        let Some(open) = open else { continue };
        if text[..open].ends_with('!') {
            return Some((
                "![…](…)",
                "write a picture as {\"type\": \"image\", \"src\": \"…\", \"alt\": \"…\"}",
            ));
        }
        if ["http://", "https://", "mailto:", "www.", "#"]
            .iter()
            .any(|p| target.starts_with(p))
        {
            return Some((
                "[…](…)",
                "write a link as a piece of a paragraph: {\"type\": \"link\", \"to\": \"https://…\", \"text\": \"…\"}",
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::signs;

    fn found(text: &str, start: bool) -> Vec<&'static str> {
        signs(text, start)
            .into_iter()
            .flatten()
            .map(|(sign, _)| sign)
            .collect()
    }

    #[test]
    fn signs_of_markdown_are_found() {
        for (text, wanted) in [
            ("# Title", &["#"][..]),
            ("###### Small", &["#"]),
            ("- **bold** point", &["-", "**"]),
            ("* point", &["*"]),
            ("**All of it.**", &["**"]),
            ("It is (**very**) so.", &["**"]),
            ("***Both***", &["**"]),
            ("Call `main()` first", &["`"]),
            ("```rust\nfn main() {}\n```", &["```"]),
            ("See [here](https://example.org).", &["[…](…)"]),
            ("![Logo](logo.png)", &["![…](…)"]),
            ("| a | b |\n|---|---|\n| 1 | 2 |", &["|---"]),
        ] {
            assert_eq!(found(text, true), wanted, "{text}");
        }
    }

    #[test]
    fn what_is_meant_as_it_stands_is_left_alone() {
        for text in [
            "#1 of the list",
            "####### Seven",
            "#",
            "# ",
            "-5 degrees",
            "- ",
            "– so it goes",
            "2**3**4",
            "p < 0.05**, q < 0.01**",
            "** p < 0.05",
            "a ** b ** c",
            "Kolleg*innen und Mitarbeiter*innen",
            "****",
            "a **** b",
            "rock `n roll",
            "f(x)[1](a)",
            "[1] (https://example.org)",
            "|x| - |y|",
        ] {
            assert_eq!(found(text, true), [""; 0], "{text}");
        }
        // Within a paragraph or in a cell a sign at the start says nothing.
        assert!(found("# of items", false).is_empty() && found("- none", false).is_empty());
    }

    #[test]
    fn long_texts_are_read_in_time() {
        let started = std::time::Instant::now();
        for text in ["**", "](", "[](", "`a", "a**", "![x]("] {
            let _ = found(&text.repeat(400_000), true);
            let _ = found(&format!("{})", text.repeat(400_000)), true);
        }
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
    }
}
