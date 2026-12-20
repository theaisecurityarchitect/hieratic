//! Fields of a mail merge: written into new documents, and filled in
//! existing files.

mod common;

use common::{Package, problems, render};
use hieratic::{Files, Limits, Options};

const LETTER: &str = r#"{"hieratic": 1, "content": [
    ["Dear ", {"type": "field", "name": "merge", "column": "Title", "before": "Dr. ", "after": " "},
     {"type": "field", "name": "merge", "column": "Last Name", "bold": true}, "!"]]}"#;

fn fill(file: &[u8], data: &str) -> Result<Package, String> {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(
        r#"{{"hieratic": 1, "lang": "de", "edit": "f.docx", "data": {data}, "changes": [{{"fill": true}}]}}"#
    );
    let made = hieratic::render(json.as_bytes(), &options).map_err(|e| {
        let all: Vec<String> = e.problems().iter().map(ToString::to_string).collect();
        all.join("\n")
    })?;
    let p = Package::open(&made);
    p.assert_sound();
    Ok(p)
}

fn made(json: &str) -> Vec<u8> {
    hieratic::render(json.as_bytes(), &Options::default()).unwrap()
}

/// A file with one paragraph of raw runs.
fn raw(runs: &str) -> Vec<u8> {
    common::in_part(
        &made(r#"{"hieratic": 1, "content": ["HERE"]}"#),
        "word/document.xml",
        |text| {
            let at = text.find("HERE").unwrap();
            let from = text[..at].rfind("<w:r>").unwrap();
            let to = at + text[at..].find("</w:r>").unwrap() + 6;
            format!("{}{runs}{}", &text[..from], &text[to..])
        },
    )
}

#[test]
fn fields_are_written_as_word_reads_them() {
    let p = render(LETTER);
    let codes: Vec<String> = p
        .document()
        .descendants("w:instrText")
        .iter()
        .map(|t| t.text().trim().to_owned())
        .collect();
    assert_eq!(
        codes,
        [
            r#"MERGEFIELD "Title" \b "Dr. " \f " ""#,
            r#"MERGEFIELD "Last Name""#
        ]
    );
    for (field, says) in [
        (r#""name": "merge""#, "which column"),
        (
            r#""name": "title", "column": "x""#,
            "only the field \"merge\"",
        ),
        (
            r#""name": "merge", "column": "a\" \\* Upper""#,
            "without quotes",
        ),
        (r#""name": "merge", "column": " ""#, "1 to 200"),
    ] {
        let found = problems(&format!(
            r#"{{"hieratic": 1, "content": [[{{"type": "field", {field}}}]]}}"#
        ));
        assert!(found.len() == 1 && found[0].contains(says), "{found:?}");
    }
}

#[test]
fn fields_of_a_file_are_filled() {
    let file = made(LETTER);
    let shown = hieratic::inspect(&file, &Limits::default()).unwrap();
    assert_eq!(
        shown["merge_fields"],
        serde_json::json!(["Title", "Last Name"])
    );
    let p = fill(&file, r#"{"title": "Miles", "Last_Name": "A & B"}"#).unwrap();
    assert_eq!(p.paragraphs(), ["Dear Dr. Miles A & B!"]);
    assert!(p.document().descendants("w:fldChar").is_empty());
    assert_eq!(p.document().descendants("w:b").len(), 1);
    let p = fill(&file, r#"{"title": "", "Last_Name": "X"}"#).unwrap();
    assert_eq!(p.paragraphs(), ["Dear X!"]);
    let e = fill(&file, r#"{"title": "x"}"#).err().unwrap();
    assert!(
        e.contains("no value for the mail merge field \"Last Name\""),
        "{e}"
    );
    let e = fill(&file, r#"{"other": "x"}"#).err().unwrap();
    assert!(
        e.contains("\"Title\"") && e.contains("\"Last Name\""),
        "{e}"
    );
}

#[test]
fn placeholders_leave_fields_for_word_where_the_data_does_not_know_them() {
    let file = made(&LETTER.replace("\"!\"", "\"{{ sign }}\""));
    let p = fill(&file, r#"{"sign": "?"}"#).unwrap();
    assert_eq!(p.document().descendants("w:instrText").len(), 2);
}

#[test]
fn fields_in_every_form_are_found() {
    let simple = raw(
        r#"<w:fldSimple w:instr=" MERGEFIELD  name \* MERGEFORMAT "><w:r><w:rPr><w:i/></w:rPr><w:t>«name»</w:t></w:r></w:fldSimple>"#,
    );
    // All in one run, with the code in pieces.
    let single = raw(
        r#"<w:r><w:fldChar w:fldCharType="begin"/><w:instrText> MERGE</w:instrText><w:instrText>FIELD name </w:instrText><w:fldChar w:fldCharType="separate"/><w:t>x</w:t><w:fldChar w:fldCharType="end"/></w:r>"#,
    );
    for (file, slanted) in [(simple, 1), (single, 0)] {
        let p = fill(&file, r#"{"name": "Ada"}"#).unwrap();
        assert_eq!(p.paragraphs(), ["Ada"]);
        assert_eq!(p.document().descendants("w:i").len(), slanted);
    }
}

/// The runs of a field written as `IF {MERGEFIELD a} = "x" "y" "z"`. What
/// stands outside of fields is text.
fn runs(code: &str) -> String {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let text = |s: &str, depth: usize| {
        let s = s
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let name = if depth > 0 { "instrText" } else { "t" };
        format!(r#"<w:r><w:{name} xml:space="preserve">{s}</w:{name}></w:r>"#)
    };
    let mut out = String::new();
    let mut piece = String::new();
    let mut depth = 0;
    for c in code.chars() {
        if !matches!(c, '{' | '}') {
            piece.push(c);
            continue;
        }
        if !piece.is_empty() {
            out.push_str(&text(&std::mem::take(&mut piece), depth));
        }
        if c == '{' {
            depth += 1;
            out.push_str(&mark("begin"));
        } else {
            depth -= 1;
            out.push_str(&mark("separate"));
            out.push_str("<w:r><w:t>OLD</w:t></w:r>");
            out.push_str(&mark("end"));
        }
    }
    if !piece.is_empty() {
        out.push_str(&text(&piece, depth));
    }
    out
}

fn filled(code: &str, data: &str) -> Result<String, String> {
    let file = raw(&runs(&format!("{{{code}}}")));
    let p = fill(&file, data)?;
    Ok(p.paragraphs().join("|"))
}

#[test]
fn fields_show_what_word_shows() {
    let data = r#"{"n": 1234.567, "small": 5, "text": "1.234,50 €", "day": "2026-03-05",
        "name": "müller", "empty": "", "ten": 10, "Frau": "Frau", "many words": "Hof 5",
        "minus": -3, "none": null}"#;
    for (code, shown) in [
        (r##" MERGEFIELD n \# "#.##0,00 €" "##, "1.234,57 €"),
        (r##" MERGEFIELD text \# 0,0 "##, "1234,5"),
        (r##" MERGEFIELD text\#"0" "##, "1235"),
        (
            r#" MERGEFIELD day \@ "dddd, d. MMMM yyyy" \* MERGEFORMAT "#,
            "Donnerstag, 5. März 2026",
        ),
        (r#" MERGEFIELD name \* Upper "#, "MÜLLER"),
        (r#" MERGEFIELD name \*FirstCap \b "Frau " "#, "Frau müller"),
        (r#" MERGEFIELD empty \# "0,00" "#, ""),
        (r#" MERGEFIELD none \@ "d.M.yyyy" "#, ""),
        (r#" MERGEFIELD small \* Roman "#, "V"),
        (r#" MERGEFIELD small \* CardText "#, "Fünf"),
        (r#" MERGEFIELD "many_words" "#, "Hof 5"),
        // What Word says to these was asked of Word.
        (
            r#" IF {MERGEFIELD Frau} = "Frau" "geehrte" "geehrter" "#,
            "geehrte",
        ),
        (r#" IF {MERGEFIELD name} = "Müller" "y" "n" "#, "n"),
        (r#" IF {MERGEFIELD name} = "mül*" "y" "n" "#, "y"),
        (
            r#" IF {MERGEFIELD name} <> "" "{MERGEFIELD name}, " "" "#,
            "müller, ",
        ),
        (r#" IF {MERGEFIELD empty} <> "" "y" "n" "#, "n"),
        (r#" IF {MERGEFIELD empty} = "" "y" "n" "#, "y"),
        (r#" IF {MERGEFIELD ten} > 9 "y" "n" "#, "y"),
        (r#" IF {MERGEFIELD ten} > "9" "y" "n" "#, "y"),
        (r#" IF "{MERGEFIELD ten}" > "9" "y" "n" "#, "n"),
        (r#" IF {MERGEFIELD ten}>=10 "y""n" "#, "y"),
        (r#" IF {MERGEFIELD text} > 1000 "y" "n" "#, "y"),
        (r#" IF {MERGEFIELD text} = 1234,5 y n "#, "y"),
        (r#" IF {MERGEFIELD day} > "2026-02-09" "y" "n" "#, "y"),
        (r#" IF {MERGEFIELD many_words} = "Weg 5" "y" "n" "#, "n"),
        (r#" IF {MERGEFIELD minus} < 0 "y" "n" "#, "y"),
        (r#" IF {MERGEFIELD ten} = 1 "only" "#, ""),
        (r#" IF {MERGEFIELD ten} = 10 “ja” „nein“ "#, "ja"),
        (r#" IF {MERGEFIELD ten} = 10 "ja" "nein" \* Upper "#, "JA"),
        (
            r#" IF {MERGEFIELD ten} > 5 "{IF {MERGEFIELD ten} > 9 "viele" "einige"}" "wenige" "#,
            "viele",
        ),
        (
            r#" IF {IF {MERGEFIELD ten} = 10 "a" "b"} = "a" "y" "n" "#,
            "y",
        ),
        (r##" = {MERGEFIELD n} * 2 \# "0,00" "##, "2469,13"),
        (r##" = {MERGEFIELD text} * 1,19 "##, "1.469,06 €"),
        (
            r##" = SUM({MERGEFIELD ten};{MERGEFIELD small}) / 4 "##,
            "3,75",
        ),
        (r#" IF {= {MERGEFIELD ten} * 2} = 20 "y" "n" "#, "y"),
        (r#" QUOTE "am {MERGEFIELD day \@ "d.M."}" "#, "am 5.3."),
        (r#" COMPARE {MERGEFIELD ten} = 10 "#, "1"),
        (r#" IF {MERGEFIELD ten} = 10 "{MERGEREC}" "#, "1"),
    ] {
        let done = filled(code, data);
        assert_eq!(done.as_deref(), Ok(shown), "{code}");
    }
    for (code, says) in [
        (r#" MERGEFIELD ten \* Big "#, "\\* Big"),
        (r#" MERGEFIELD ten \q "#, "switch \"\\q\""),
        (" MERGEFIELD {MERGEFIELD ten} ", "names no column"),
        (r#" IF {MERGEFIELD ten} 5 "y" "n" "#, "compares nothing"),
        (r#" IF {MERGEFIELD gone} = 5 "y" "n" "#, "\"gone\""),
        (" = {MERGEFIELD name} * 2 ", "is no number"),
        (" = {MERGEFIELD ten} / 0 ", "divided by zero"),
        (" MERGEFIELD minus \\* Roman ", "below zero"),
        (r#" IF {MERGEFIELD ten} = 10 "{NEXT}" "#, "no list is given"),
    ] {
        let e = filled(code, data).err().unwrap_or_else(|| panic!("{code}"));
        assert!(e.contains(says), "{code}: {e}");
    }
}

#[test]
fn addresses_and_greetings_are_written() {
    let block = r#" ADDRESSBLOCK \f "<<_TITLE0_ >><<_FIRST0_>><< _LAST0_>><w:cr/><<_COMPANY_
>><<_STREET1_
>><<_POSTAL_ >><<_CITY_>><<
_COUNTRY_>>" \l 1031 \c 2 \e "Deutschland" \d "#;
    let runs = |code: &str| {
        runs(&format!("{{{code}}}"))
            .replace("&lt;w:cr/&gt;", "\n")
            .replace(
                '\n',
                "</w:instrText></w:r><w:r><w:br/></w:r><w:r><w:instrText xml:space=\"preserve\">",
            )
    };
    let full = r#"{"Anrede": "Frau", "Vorname": "Ada", "Nachname": "Byron", "Firma": "Takt & Ton",
        "Straße": "Weg 5", "PLZ": "01067", "Ort": "Dresden", "Land": "Deutschland"}"#;
    let shown = |code: &str, data: &str| {
        let p = fill(&raw(&runs(code)), data)?;
        let mut lines = vec![String::new()];
        for e in p
            .document()
            .descendants("w:r")
            .iter()
            .flat_map(|r| r.elements())
        {
            match e.name.as_str() {
                "w:br" => lines.push(String::new()),
                "w:t" => lines.last_mut().unwrap().push_str(&e.text()),
                _ => {}
            }
        }
        Ok::<_, String>(lines)
    };
    assert_eq!(
        shown(block, full).unwrap(),
        ["Frau Ada Byron", "Takt & Ton", "Weg 5", "01067 Dresden"]
    );
    // Lines without anything are left out, and another country is named.
    let less = r#"{"last_name": "Byron", "city": "Wien", "country": "Österreich", "company": ""}"#;
    assert_eq!(shown(block, less).unwrap(), ["Byron", "Wien", "Österreich"]);
    let greeting = r#" GREETINGLINE \f "<<_BEFORE_ Guten Tag >><<_TITLE0_ >><<_LAST0_>><<_AFTER_ ,>>" \l 1031 \e "Guten Tag," "#;
    assert_eq!(shown(greeting, full).unwrap(), ["Guten Tag Frau Byron,"]);
    let nobody = r#"{"Nachname": "", "Anrede": null}"#;
    assert_eq!(shown(greeting, nobody).unwrap(), ["Guten Tag,"]);
    let e = shown(greeting, r#"{"x": 1}"#).unwrap_err();
    assert!(
        e.contains("GREETINGLINE") && e.contains("\"Last Name\""),
        "{e}"
    );
    let listed = hieratic::inspect(&raw(&runs(greeting)), &Limits::default()).unwrap();
    assert_eq!(
        listed["merge_fields"],
        serde_json::json!(["Courtesy Title", "Last Name"])
    );
}

/// A file whose body is this.
fn with_body(body: &str) -> Vec<u8> {
    common::in_part(
        &made(r#"{"hieratic": 1, "content": ["HERE"]}"#),
        "word/document.xml",
        |text| {
            let at = text.find("HERE").unwrap();
            let from = text[..at]
                .rfind("<w:p>")
                .or(text[..at].rfind("<w:p "))
                .unwrap();
            let to = at + text[at..].find("</w:p>").unwrap() + 6;
            format!("{}{body}{}", &text[..from], &text[to..])
        },
    )
}

#[test]
fn an_if_may_hold_paragraphs_tables_and_looks() {
    let cell = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"2000\"/></w:tblGrid><w:tr><w:tc><w:tcPr/><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
    let start = runs("{ IF {MERGEFIELD n} > 1 \"many");
    let body = format!(
        "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:t>A </w:t></w:r>{start}</w:p>{cell}<w:p><w:r><w:rPr><w:b/></w:rPr><w:instrText>bold x</w:instrText></w:r><w:r><w:instrText>\" \"one\" </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>OLD</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r><w:r><w:t> Z</w:t></w:r></w:p><w:p/>"
    );
    let file = with_body(&body);
    let p = fill(&file, r#"{"n": 2}"#).unwrap();
    assert_eq!(p.paragraphs(), ["A many", "cell", "bold x Z", ""]);
    assert_eq!(p.document().descendants("w:tbl").len(), 1);
    assert_eq!(p.document().descendants("w:b").len(), 1);
    assert_eq!(p.document().descendants("w:jc").len(), 1);
    let p = fill(&file, r#"{"n": 1}"#).unwrap();
    assert_eq!(p.paragraphs(), ["A one Z", ""]);
    assert!(p.document().descendants("w:tbl").is_empty());
}

#[test]
fn values_go_into_the_code_of_fields_that_stay() {
    let link = raw(&runs(r#"{ HYPERLINK "{MERGEFIELD url}" }"#));
    let code = |p: &Package| -> String {
        let document = p.document();
        let all = document.descendants("w:instrText");
        all.iter().map(|t| t.text()).collect()
    };
    let p = fill(&link, r#"{"url": "https://example.com/a?b=\"c"}"#).unwrap();
    assert_eq!(
        code(&p).trim(),
        "HYPERLINK \"https://example.com/a?b=%22c\""
    );
    for bad in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "\\\\\\\\host\\\\x",
    ] {
        let e = fill(&link, &format!(r#"{{"url": "{bad}"}}"#))
            .err()
            .unwrap();
        assert!(e.contains("link"), "{e}");
    }
    // Left for Word, the link goes nowhere that can be checked.
    let mixed = raw(&runs(r#"{ HYPERLINK "{MERGEFIELD url}" }"#).replace("OLD", "{{ name }}"));
    assert!(fill(&mixed, r#"{"name": "x"}"#).is_err());
    let p = fill(
        &raw(&runs(r#"{ MERGEBARCODE "Web" QR \q 3 }"#)),
        r#"{"web": "x\"y"}"#,
    )
    .unwrap();
    assert_eq!(code(&p).trim(), r#"DISPLAYBARCODE "x\"y" QR \q 3"#);
    // What only Word knows stays a field, with the value in it.
    let p = fill(
        &raw(&runs(r#"{ IF {PAGE} = {MERGEFIELD n} "last" "more" }"#)),
        r#"{"n": 3}"#,
    )
    .unwrap();
    let code = code(&p);
    assert!(
        code.contains("PAGE") && code.contains(" = 3 \"last\""),
        "{code}"
    );
}

#[test]
fn lines_with_nothing_but_empty_fields_go() {
    let p = |code: &str| format!("<w:p>{}</w:p>", runs(&format!("{{{code}}}")));
    let body = format!(
        "{}{}{}<w:p><w:r><w:t>x</w:t></w:r></w:p>",
        p(" MERGEFIELD a "),
        p(" MERGEFIELD b "),
        p(" MERGEFIELD c ")
    );
    let data = r#"{"a": "A", "b": "", "c": "C"}"#;
    let done = fill(&with_body(&body), data).unwrap();

    assert_eq!(done.paragraphs(), ["A", "C", "x"]);
    let file = common::in_part(&with_body(&body), "word/settings.xml", |text| {
        let at = text.find('>').unwrap();
        let at = at + 1 + text[at + 1..].find('>').unwrap() + 1;
        format!(
            "{}<w:mailMerge><w:doNotSuppressBlankLines/></w:mailMerge>{}",
            &text[..at],
            &text[at..]
        )
    });
    let done = fill(&file, data).unwrap();
    assert_eq!(done.paragraphs(), ["A", "", "C", "x"]);
}

fn written_for(file: &[u8], data: &str) -> Result<Package, String> {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(
        r#"{{"hieratic": 1, "lang": "de", "edit": "f.docx", "data": {data},
            "changes": [{{"fill": true, "records": "people"}}]}}"#
    );
    let made = hieratic::render(json.as_bytes(), &options).map_err(|e| {
        let all: Vec<String> = e.problems().iter().map(ToString::to_string).collect();
        all.join("\n")
    })?;
    let p = Package::open(&made);
    p.assert_sound();
    Ok(p)
}

#[test]
fn every_record_gets_a_letter_of_its_own() {
    let file = made(
        r#"{"hieratic": 1, "page": {"header": [[{"type": "field", "name": "merge", "column": "Last Name"}]],
        "footer": [["Page ", {"type": "page_number"}, " of ", {"type": "page_count"}]]},
        "content": [
            ["Dear ", {"type": "field", "name": "merge", "column": "Last Name"}, "{{ mark }}",
             {"type": "footnote", "content": "{{ City }}"}],
            "Offer {{ number }}", {"type": "paragraph", "label": "end", "text": "Yours"}]}"#,
    );
    let data = r#"{"mark": "!", "number": 7, "people": [
        {"Last Name": "Byron", "City": "London"}, {"Last Name": "Euler", "City": "Basel"},
        {"City": "Ulm"}]}"#;
    let p = written_for(&file, data).unwrap();
    assert_eq!(
        p.paragraphs(),
        [
            "Dear Byron!",
            "Offer 7",
            "Yours",
            "Dear Euler!",
            "Offer 7",
            "Yours",
            "Dear !",
            "Offer 7",
            "Yours"
        ]
    );
    let sections = p.document().descendants("w:sectPr").len();
    assert_eq!(sections, 3);
    let document = p.document();
    let starts = document.descendants("w:pgNumType");
    assert!(starts.len() == 3 && starts.iter().all(|n| n.attr("w:start") == Some("1")));
    let headers: Vec<String> = p
        .parts
        .iter()
        .filter(|(n, _)| n.starts_with("word/header"))
        .map(|(n, _)| {
            p.xml(n)
                .descendants("w:t")
                .iter()
                .map(|t| t.text())
                .collect()
        })
        .collect();
    let mut headers = headers;
    headers.sort();
    assert_eq!(headers, ["", "Byron", "Euler"]);
    let notes = p.xml("word/footnotes.xml");
    let notes: String = notes.descendants("w:t").iter().map(|t| t.text()).collect();
    assert!(
        ["London", "Basel", "Ulm"].iter().all(|c| notes.contains(c)),
        "{notes}"
    );
    let footers = p
        .parts
        .keys()
        .filter(|n| n.starts_with("word/footer") && n.ends_with(".xml"));
    for name in footers {
        let code = p.xml(name);
        let code: String = code
            .descendants("w:instrText")
            .iter()
            .map(|t| t.text())
            .collect();
        assert!(!code.contains("NUMPAGES"), "{code}");
    }
    for (data, says) in [
        (r#"{"people": []}"#, "is empty"),
        (r#"{"people": ["x"]}"#, "a record is an object"),
        (r#"{"mark": 1}"#, "people"),
    ] {
        let e = written_for(&file, data).err().unwrap();
        assert!(e.contains(says) && e.contains("/changes/0/records"), "{e}");
    }
}

#[test]
fn labels_go_on_to_the_next_record() {
    let cell = |code: &str| format!("<w:tc><w:tcPr/><w:p>{}</w:p></w:tc>", runs(code));
    let body = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl><w:p/>",
        cell("{MERGEFIELD Name}{MERGEREC}"),
        cell("{NEXT}{MERGEFIELD Name}{IF {MERGEFIELD Name} <> \"\" \"{MERGEREC}\"}")
    );
    let data = r#"{"people": [{"name": "A"}, {"name": "B"}, {"name": "C"}]}"#;
    let p = written_for(&with_body(&body), data).unwrap();
    assert_eq!(p.paragraphs(), ["A1", "B2", "", "C3", "", ""]);
    assert_eq!(p.document().descendants("w:tbl").len(), 2);
    // Some are left out, and those that are written are counted.
    let body = format!(
        "<w:p>{}</w:p>",
        runs("{SKIPIF {MERGEFIELD n} < 2}{MERGEFIELD name} {MERGEREC}/{MERGESEQ}")
    );
    let data =
        r#"{"people": [{"name": "A", "n": 2}, {"name": "B", "n": 1}, {"name": "C", "n": 3}]}"#;
    let p = written_for(&with_body(&body), data).unwrap();
    assert_eq!(p.paragraphs(), ["A 1/1", "C 3/2"]);
}
