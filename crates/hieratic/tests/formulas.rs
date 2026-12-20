//! Formulas: what is read from the notation is written as formulas of Word,
//! in the order its schema asks for, with nothing left empty.

mod common;

use common::{Package, problems, render, render_content, text_of};
use hieratic::xml::Element;

fn formula(tex: &str) -> Element {
    let tex = serde_json::to_string(tex).expect("text");
    let file = render_content(&format!(r#"[{{"type": "equation", "tex": {tex}}}]"#));
    let found = file.document().descendants("m:oMath")[0].clone();
    for name in [
        "m:e", "m:num", "m:den", "m:lim", "m:fName", "m:sub", "m:sup", "m:deg",
    ] {
        for part in found.descendants(name) {
            // Word shows a dotted box for what is empty, unless it is hidden.
            let hidden = matches!(name, "m:sub" | "m:sup" | "m:deg");
            assert!(
                hidden || part.elements().next().is_some(),
                "{tex}: an empty {name}"
            );
        }
    }
    found
}

/// A formula as names and letters: `f(num(1)den(2))`.
fn shape(tex: &str) -> String {
    fn walk(e: &Element, out: &mut String) {
        for c in e.elements() {
            let name = c.name.trim_start_matches("m:");
            if name == "r" {
                for t in c.elements().filter(|t| t.name == "m:t") {
                    out.push_str(&t.text());
                }
            } else if !name.ends_with("Pr") {
                out.push_str(name);
                out.push('(');
                walk(c, out);
                out.push(')');
            }
        }
    }
    let mut out = String::new();
    walk(&formula(tex), &mut out);
    out
}

fn value(e: &Element, name: &str) -> String {
    e.descendants(name)
        .first()
        .and_then(|e| e.attr("m:val"))
        .unwrap_or("-")
        .to_owned()
}

#[test]
fn the_parts_of_a_formula_are_parts_in_word() {
    for (tex, wanted) in [
        (r"\frac{1}{2}", "f(num(1)den(2))"),
        (r"x^2", "sSup(e(x)sup(2))"),
        (r"x_i^2", "sSubSup(e(x)sub(i)sup(2))"),
        (r"\sqrt{x}", "rad(deg()e(x))"),
        (r"\sqrt[3]{x}", "rad(deg(3)e(x))"),
        (r"\hat x", "acc(e(x))"),
        (r"\overline{AB}", "bar(e(AB))"),
        (r"\binom nk", "d(e(f(num(n)den(k))))"),
        (r"\left(x\middle|y\right)", "d(e(x)e(y))"),
        (r"\bigl(x\bigr)", "d(e(x))"),
        (r"\underbrace{x}_{n}", "limLow(e(groupChr(e(x)))lim(n))"),
        (r"\overset{!}{=}", "box(e(limUpp(e(=)lim(!))))"),
        (r"\boxed{x}", "borderBox(e(x))"),
        (r"\phantom{x}", "phant(e(x))"),
        (r"a &= b \\ &= c", "eqArr(e(a&=b)e(&=c))"),
        (
            r"\begin{pmatrix}a&b\\c&d\end{pmatrix}",
            "d(e(m(mr(e(a)e(b))mr(e(c)e(d)))))",
        ),
        ("5", "5"),
        (r"^2", "sSup(e(\u{200b})sup(2))"),
    ] {
        assert_eq!(shape(tex), wanted, "{tex}");
    }
}

/// A sum of Word holds what is added up, and a function what it is a
/// function of.
#[test]
fn sums_and_functions_hold_what_they_apply_to() {
    for (tex, wanted) in [
        (
            r"\sum_{i=1}^n x_i + 1",
            "nary(sub(i=1)sup(n)e(sSub(e(x)sub(i))))+1",
        ),
        (r"\int f\,dx = 1", "nary(sub()sup()e(f\u{2009}dx))=1"),
        (
            r"\sum_i\sum_j a b",
            "nary(sub(i)sup()e(nary(sub(j)sup()e(ab))))",
        ),
        (r"\sin 2x + 1", "func(fName(sin)e(2x))+1"),
        (r"\sin(x+y)z", "func(fName(sin)e((x+y)))z"),
        (r"\sin x\cos y", "func(fName(sin)e(x))func(fName(cos)e(y))"),
        (r"\log_2 8", "func(fName(sSub(e(log)sub(2)))e(8))"),
        (
            r"\lim_{n\to\infty} a = b",
            "func(fName(limLow(e(lim)lim(n→∞)))e(a))=b",
        ),
        // Nothing follows.
        (r"\sin", "sin"),
        (r"\sum_i", "nary(sub(i)sup()e(\u{200b}))"),
        (r"a = \sum", "a=nary(sub()sup()e(\u{200b}))"),
        (r"\sum -x", "nary(sub()sup()e(−x))"),
        (r"\sum (a+b) c", "nary(sub()sup()e((a+b)c))"),
        (r"\sum (a", "nary(sub()sup()e(\u{200b}))(a"),
    ] {
        assert_eq!(shape(tex), wanted, "{tex}");
    }
}

#[test]
fn limits_stand_where_the_line_has_room() {
    assert_eq!(value(&formula(r"\sum_i x"), "m:limLoc"), "undOvr");
    assert_eq!(value(&formula(r"\int_a x"), "m:limLoc"), "subSup");
    assert_eq!(value(&formula(r"\int\limits_a x"), "m:limLoc"), "undOvr");
    assert_eq!(value(&formula(r"\frac{\sum_i x}{2}"), "m:limLoc"), "subSup");
    let file = render_content(r#"[["a ", {"type": "math", "tex": "\\sum_i x"}]]"#);
    assert_eq!(value(&file.document(), "m:limLoc"), "subSup");
}

#[test]
fn letters_keep_their_alphabet_and_their_colour() {
    let runs = |tex: &str| -> Vec<(String, String, String)> {
        formula(tex)
            .descendants("m:r")
            .iter()
            .map(|r| (r.text(), value(r, "m:scr"), value(r, "m:sty")))
            .collect()
    };
    let run = |t: &str, a: &str, b: &str| (t.to_owned(), a.to_owned(), b.to_owned());
    // What looks alike is one run.
    assert_eq!(runs("2x+1=y"), [run("2x+1=y", "-", "-")]);
    assert_eq!(
        runs(r"\mathbf{A}b"),
        [run("A", "-", "b"), run("b", "-", "-")]
    );
    assert_eq!(runs(r"\boldsymbol{a}"), [run("a", "-", "bi")]);
    assert_eq!(runs(r"\mathrm{d}"), [run("d", "-", "p")]);
    assert_eq!(runs(r"\Gamma"), [run("Γ", "-", "p")]);
    assert_eq!(runs(r"\mathbb{R}"), [run("R", "double-struck", "p")]);
    assert_eq!(runs(r"\mathcal{L}"), [run("L", "script", "p")]);
    assert_eq!(runs(r"\mathfrak{g}"), [run("g", "fraktur", "p")]);

    // Words are words: in the font of the text, with signs meant literally.
    let words = formula(r"x &= \text{A \& B}");
    let last = words
        .descendants("m:r")
        .last()
        .copied()
        .cloned()
        .expect("run");
    assert_eq!(last.descendants("m:nor").len(), 1);
    assert_eq!(last.descendants("m:lit").len(), 1);
    assert_eq!(last.descendants("w:rFonts").len(), 0);

    let red = formula(r"a+\textcolor{#ff0000}{\frac{b}{c}}");
    let colours: Vec<String> = red
        .descendants("w:color")
        .iter()
        .filter_map(|c| c.attr("w:val").map(str::to_uppercase))
        .collect();
    // The two letters and the line between them.
    assert_eq!(colours, ["FF0000", "FF0000", "FF0000"]);
}

#[test]
fn equations_are_numbered_and_referred_to() {
    let file = render(
        r#"{"hieratic": 1, "lang": "de", "content": [
            {"type": "equation", "tex": "a", "label": "one"},
            {"type": "equation", "tex": "b"},
            {"type": "equation", "tex": "c", "numbering": "[a]"},
            {"type": "equation", "tex": "d", "label": "none", "numbering": "none"},
            ["Nach ", {"type": "ref", "to": "one"}, " und ", {"type": "ref", "to": "one", "form": "number"}]
        ]}"#,
    );
    let document = file.document();
    let codes: Vec<String> = document
        .descendants("w:instrText")
        .iter()
        .map(|e| e.text().trim().to_owned())
        .collect();
    assert_eq!(codes[0], r"SEQ Gleichung \* ARABIC");
    assert_eq!(codes[1], r"SEQ Gleichung \* alphabetic");
    assert!(codes[2].starts_with("REF one"), "{codes:?}");
    let tables = document.descendants("w:tbl");
    assert_eq!(tables.len(), 2);
    assert!(text_of(tables[0]).ends_with("(1)"));
    assert!(text_of(tables[1]).ends_with("[b]"));
    let text = text_of(document.descendants("w:p").last().copied().expect("text"));
    assert_eq!(text, "Nach Gleichung\u{a0}1 und 1");
    // Without a number an equation is a paragraph.
    assert_eq!(document.descendants("m:oMathPara").len(), 4);
}

#[test]
fn an_equation_fits_wherever_blocks_stand() {
    // The package checks itself: a cell ends with a paragraph, and two
    // tables do not touch.
    let one = r#"{"type": "equation", "tex": "a", "numbering": "(1)"}"#;
    let file = render_content(&format!(
        r#"[{one}, {one}, {{"type": "table", "rows": [["x", {one}]]}}, {one},
            {{"type": "list", "items": [["a", {one}], {one}]}},
            {{"type": "quote", "content": [{one}]}},
            {{"type": "figure", "caption": "F", "content": [{one}]}}, {one}]"#
    ));
    let body = file.document().descendants("w:body")[0].clone();
    let names: Vec<&str> = body.elements().map(|e| e.name.as_str()).collect();
    assert!(
        !names.windows(2).any(|w| w == ["w:tbl", "w:tbl"]),
        "{names:?}"
    );
    for cell in body.descendants("w:tc") {
        assert_eq!(cell.elements().last().map(|e| e.name.as_str()), Some("w:p"));
    }
}

/// Word sets a formula that is alone in its paragraph large and in the
/// middle. A formula of a text is no such formula.
#[test]
fn a_formula_alone_in_a_paragraph_stays_text() {
    let file = render_content(
        r#"[[{"type": "math", "tex": "x"}], ["a", {"type": "math", "tex": "x"}], ""]"#,
    );
    let document = file.document();
    let runs = |i: usize| document.descendants("w:p")[i].descendants("w:t").len();
    assert_eq!((runs(0), runs(1)), (1, 1));
    assert!(text_of(document.descendants("w:p")[0]).contains('\u{200b}'));
    assert_eq!(text_of(document.descendants("w:p")[2]), "");
}

#[test]
fn headings_say_formulas_in_plain_signs() {
    let file = render_content(
        r#"[{"type": "toc"}, {"type": "heading", "text": ["On ", {"type": "math", "tex": "\\frac{a}{b}"}]}]"#,
    );
    assert!(
        text_of(&file.document()).starts_with("On a/b"),
        "{}",
        text_of(&file.document())
    );
}

#[test]
fn what_cannot_be_is_said_where_it_stands() {
    for (element, piece) in [
        (r#"{"type": "equation"}"#, "tex"),
        (r#"{"type": "equation", "tex": ["5"]}"#, "/content/0/tex"),
        (
            r#"{"type": "equation", "tex": "\\frak{a}{b} \\fraq{1}{2}"}"#,
            "did you mean \\frac",
        ),
        (
            r#"{"type": "equation", "tex": "\\left( x"}"#,
            "\\left has no \\right",
        ),
        (
            r#"{"type": "equation", "tex": "\\textcolor{reddish}{x}"}"#,
            "is not a colour",
        ),
        (
            r#"{"type": "equation", "tex": "a \\\\ \\hline b"}"#,
            "belongs into an array",
        ),
        (
            r#"{"type": "equation", "tex": "x", "numbering": "1.1"}"#,
            "one counting sign",
        ),
        (
            r#"{"type": "equation", "tex": "x", "numbering": "-"}"#,
            "counting sign",
        ),
        (
            r#"{"type": "equation", "tex": "x", "supplement": " "}"#,
            "is empty",
        ),
        (
            r#"[{"type": "equation", "tex": "x"}]"#,
            "cannot stand inside a line",
        ),
    ] {
        let found = problems(&format!(r#"{{"hieratic": 1, "content": [{element}]}}"#));
        assert!(
            found.len() == 1 && found[0].contains(piece),
            "{element}: {found:?}"
        );
    }
    let found = problems(
        r#"{"hieratic": 1, "page": {"header": [{"type": "equation", "tex": "x", "numbering": "(1)"}]}, "content": ["a"]}"#,
    );
    assert!(
        found.len() == 1 && found[0].contains("has no number"),
        "{found:?}"
    );
}

/// A short text cannot make a formula without end, nor one so deep that a
/// program gives up.
#[test]
fn formulas_stay_within_bounds() {
    let nest = |a: &str, b: &str, n: usize| format!("{}x{}", a.repeat(n), b.repeat(n));
    let before = std::time::Instant::now();
    for tex in [
        nest(r"\frac{", "}{2}", 19),
        nest(r"\left(\frac{1}{", r"}\right)", 12),
        nest(r"\begin{array}{c|c}a&", r"\end{array}", 19),
        nest(r"\bigl(", r"\bigr)", 300),
        nest(r"\sum ", "", 5000),
        nest(r"\sin ", "", 5000),
        nest(r"\bigl(", "", 10_000),
        nest(r"\sum (", "", 10_000),
        nest("{x^2}", "", 10_000),
        nest(r"\bar ", "", 19),
        nest(
            r"\begin{array}{l|r}1&2\\[1em]\hline a&",
            r"\\[9pt]\hline 3&4\end{array}",
            15,
        ),
        format!(
            r"\begin{{array}}{{l|c}}{}\end{{array}}",
            r"\hline a&b\\[2pt]".repeat(200)
        ),
    ] {
        let found = formula(&tex);
        // Brackets that double in height from one to the next.
        fn deepest(e: &Element, at: usize) -> usize {
            let here = at + usize::from(e.name == "m:d");
            e.elements().map(|c| deepest(c, here)).max().unwrap_or(here)
        }
        let brackets = deepest(&found, 0);
        assert!(brackets <= 19, "{brackets} in {tex:.40}");
    }
    for tex in [
        nest(r"\sqrt{", "}", 200),
        format!(
            r"\begin{{array}}{{l}}{}\end{{array}}",
            r"\hline a\\".repeat(201)
        ),
        nest("{", "}", 5000),
        "x".repeat(200_000),
    ] {
        let json =
            serde_json::json!({"hieratic": 1, "content": [{"type": "equation", "tex": tex}]});
        assert_eq!(problems(&json.to_string()).len(), 1);
    }
    assert!(before.elapsed().as_secs() < 60, "{:?}", before.elapsed());
}

#[test]
fn lines_between_rows_are_boxes_with_one_side() {
    let tex = r"\begin{array}{lr}a&b\\\hline 1&1234\\2&3\\\hline\end{array}";
    let found = formula(tex);
    let boxes = found.descendants("m:borderBox");
    assert_eq!(boxes.len(), 2);
    for b in boxes {
        assert!(b.descendants("m:hideTop").len() == 1 && b.descendants("m:hideBot").is_empty());
    }
    // Above the line something unseen is as wide as the widest cell below.
    let unseen = found.descendants("m:phant");
    let words: Vec<String> = unseen.iter().map(|p| signs(p)).collect();
    assert!(words.iter().any(|w| w.contains("1234")), "{words:?}");
    // One that is only around the rows needs none of that.
    let found = formula(r"\begin{matrix}\hline a&b\\c&d\\\hline\end{matrix}");
    assert_eq!(found.descendants("m:borderBox").len(), 1);
    assert!(found.descendants("m:phant").is_empty());
}

#[test]
fn room_below_a_row_is_kept() {
    // Ten points, in heights of an x.
    let size = r#"<w:sz w:val="43"/>"#;
    for tex in [
        r"a&=b\\[10pt]&=c",
        r"\begin{pmatrix}a\\[10pt]b\end{pmatrix}",
    ] {
        let tex = serde_json::to_string(tex).expect("text");
        let x = render_content(&format!(r#"[{{"type": "equation", "tex": {tex}}}]"#))
            .raw("word/document.xml");
        assert_eq!(x.matches(size).count(), 1, "{x}");
    }
    assert!(formula(r"a\\[-2pt]b").descendants("m:phant").is_empty());
}

/// The signs of a part of a formula.
fn signs(e: &Element) -> String {
    e.descendants("m:t").iter().map(|t| t.text()).collect()
}

#[test]
fn a_file_with_formulas_can_be_changed() {
    let json = r#"{"hieratic": 1, "content": ["old", {"type": "equation", "tex": "\\frac{a}{b}", "label": "x"}, ["y ", {"type": "math", "tex": "z^2"}]]}"#;
    let file = hieratic::render(json.as_bytes(), &hieratic::Options::default()).expect("render");
    let mut files = hieratic::Files::new();
    files.insert("f.docx", file);
    let options = hieratic::Options {
        files,
        ..hieratic::Options::default()
    };
    let json = r#"{"hieratic": 1, "edit": "f.docx", "changes": [{"replace": {"old": "new"}}, {"block": 3, "text": "t"}]}"#;
    let found = hieratic::render(json.as_bytes(), &options).expect_err("a formula is in the way");
    assert!(found.problems()[0].to_string().contains("holds a formula"));
    let json = json.replace(r#", {"block": 3, "text": "t"}"#, "");
    let changed = Package::open(&hieratic::render(json.as_bytes(), &options).expect("change"));
    assert_eq!(text_of(changed.document().descendants("w:p")[0]), "new");
    assert_eq!(changed.document().descendants("m:oMath").len(), 2);
}

#[test]
fn parts_make_the_same_formula_as_the_notation() {
    let same = |tex: &str, parts: &str| {
        let tex = serde_json::to_string(tex).expect("text");
        let a = render_content(&format!(r#"[{{"type": "equation", "tex": {tex}}}]"#));
        let b = render_content(&format!(r#"[{{"type": "equation", "formula": {parts}}}]"#));
        assert_eq!(a.raw("word/document.xml"), b.raw("word/document.xml"));
    };
    same(
        r"\frac{a+b}{2} = \sqrt[3]{x}",
        r#"[{"type": "fraction", "above": "a + b", "below": 2}, "=", {"type": "root", "of": "x", "index": 3}]"#,
    );
    same(
        r"\begin{pmatrix}1 & 2\\3 & 4\end{pmatrix}",
        r#"{"type": "matrix", "rows": [[1, 2], [3, "4"]]}"#,
    );
    same(
        r"\sum_{i=1}^{n} x_i",
        r#"[{"type": "scripts", "of": "∑", "below": "i=1", "above": "n"}, {"type": "scripts", "of": "x", "below": "i"}]"#,
    );
    same(
        r"\mathbb{R} \overbrace{ab} \cancel{x} \boxed{y}",
        r#"[{"type": "styled", "of": "R", "letters": "double"}, {"type": "accent", "of": "ab", "mark": "overbrace"}, {"type": "cancel", "of": "x"}, {"type": "boxed", "of": "y"}]"#,
    );
}

#[test]
fn a_mistake_in_a_part_is_named() {
    let wrong = |formula: &str, what: &str| {
        let doc = format!(
            r#"{{"hieratic": 1, "content": [{{"type": "equation", "formula": {formula}}}]}}"#
        );
        let found = problems(&doc);
        assert!(
            found.iter().any(|p| p.to_string().contains(what)),
            "{formula}: {found:?}"
        );
    };
    wrong(r#""\\frac{a}{b}""#, "has no meaning in a part");
    wrong(r#"{"type": "fractoin", "above": 1}"#, "fraction");
    wrong(r#"{"above": 1}"#, "needs a \"type\"");
    wrong(r#"{"type": "scripts", "of": "x"}"#, "\"above\", \"below\"");
    wrong(
        r#"{"type": "fenced", "of": "x", "open": "x"}"#,
        "no bracket",
    );
    wrong(r#"{"type": "tex", "tex": "\\frac{a"}"#, "/formula/tex");
    wrong(
        r#"[1, {"type": "lines", "rows": [{"cells": ["a"], "label": "q"}]}]"#,
        "outermost",
    );
    let both = problems(
        r#"{"hieratic": 1, "content": [{"type": "equation", "tex": "a", "formula": "b"}]}"#,
    );
    assert!(both[0].to_string().contains("not by both"));
}

#[test]
fn every_line_of_an_equation_may_have_a_number() {
    let file = render_content(
        r#"["See ", [{"type": "ref", "to": "b"}, " and ", {"type": "ref", "to": "t"}],
            {"type": "equation", "number_lines": true, "tex":
             "a &= b \\label{a} \\\\ &= c \\notag \\\\ d &= e \\label{b} \\\\ f &= g \\tag{X} \\label{t}"}]"#,
    );
    let doc = file.document();
    let rows = doc.descendants("w:tr");
    assert_eq!(rows.len(), 4);
    let ends: Vec<String> = rows
        .iter()
        .map(|r| text_of(r.descendants("w:tc").last().expect("a cell")))
        .collect();
    assert_eq!(ends, ["(1)", "", "(2)", "(X)"]);
    let text = text_of(&doc);
    assert!(text.contains("Equation\u{a0}2"), "{text}");
    assert!(text.contains("Equation\u{a0}X"), "{text}");
    // All but the last line keep with the next.
    let kept: Vec<bool> = rows
        .iter()
        .map(|r| !r.descendants("w:keepNext").is_empty())
        .collect();
    assert_eq!(kept, [true, true, true, false]);

    let found = problems(
        r#"{"hieratic": 1, "content": [{"type": "equation", "tex": "a \\label{x} \\\\ b"}]}"#,
    );
    assert!(found[0].to_string().contains("number_lines"), "{found:?}");
    let found = problems(
        r#"{"hieratic": 1, "content": [{"type": "equation", "number_lines": true, "tex": "a \\label{x} \\\\ b \\label{x}"}]}"#,
    );
    assert!(found[0].to_string().contains("x"), "{found:?}");
}

#[test]
fn the_lines_of_an_equation_may_go_on_on_the_next_page() {
    let file = render_content(
        r#"[{"type": "equation", "breakable": true, "numbering": "(1)", "tex": "a &= b \\\\ &= c"},
            {"type": "equation", "breakable": true, "tex": "a = b"}]"#,
    );
    let doc = file.document();
    let rows = doc.descendants("w:tr");
    assert_eq!(rows.len(), 2, "one line is no table");
    assert!(doc.descendants("w:keepNext").is_empty());
    assert!(text_of(rows[1]).ends_with("(1)"));
}
