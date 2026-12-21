# Hieratic

Write Word documents from JSON.

Hieratic was the everyday handwriting of Egyptian scribes: the script of
letters, contracts and accounts.

An AI agent, or any other program, describes a document as JSON. Hieratic
checks it, says exactly what is wrong, and writes a DOCX file that looks
professional and that people can go on editing in Word: real styles, real
numbering, real tables of contents.

- **Rust only.** A library and a small command line program. No browser, no
  JavaScript, no external program.
- **Few dependencies.**
- **Safe with hostile input.** Nothing in the input is executed. No network, no
  files beyond those handed over, and limits everywhere.

## Use

```sh
cargo build
target/debug/hieratic render examples/letter.json -o letter.docx
target/debug/hieratic check  examples/letter.json
target/debug/hieratic render examples/datasheet.json -o datasheet.docx \
    --file examples/assets/logo.svg --file examples/assets/logo.png \
    --file examples/assets/server-room.jpg
target/debug/hieratic schema > hieratic.schema.json
target/debug/hieratic example                   # the parts of the format, each with its name
target/debug/hieratic example table             # a small document that shows one
target/debug/hieratic schema table              # the schema of that part alone
target/debug/hieratic inspect offer.docx        # what a Word file holds
target/debug/hieratic accessibility offer.docx  # what a screen reader misses in it
```

```json
{
  "hieratic": 1,
  "content": [
    {"type": "heading", "text": "Hello"},
    "A string is a paragraph.",
    {"type": "table", "header": [["Item", "Price"]], "rows": [["Tea", "£2.40"]]}
  ]
}
```

From Rust:

```rust
let json = br#"{"hieratic": 1, "content": ["Hello"]}"#;
let docx: Vec<u8> = hieratic::render(json, &hieratic::Options::default())?;
```

- [The format](docs/FORMAT.md): every element and property.
- [As a library](docs/LIBRARY.md): rendering, checking, the schema and the limits from Rust.
- [Threat model](docs/THREAT-MODEL.md): what Hieratic guards against, and what a host has to do.
- [Examples](examples): a business letter, a contract, a report, a study
  with footnotes, figures and cross-references, a data sheet with pictures,
  charts of every form, diagrams, formulas, shapes, and a page that shows the text and page
  features.
- [Design](docs/DESIGN.md) and [roadmap](docs/ROADMAP.md).

## State

Text, styles, lists, tables, sections, headers and footers, links, tables of
contents, footnotes and endnotes, fields, figures with captions,
cross-references, lists of figures, pictures, charts with their data,
formulas, shapes, text boxes, groups, and diagrams in the notation of Mermaid
that stay shapes, codes to scan, blacked out text and pages of PDF files work
and are checked in Word.
So do watermarks, comments, tracked changes, places to fill in, and writing
into a company template (a DOCX or DOTX whose styles, headers and footers are
taken over), data filled into a document (placeholders, calculating,
formats, repetition, conditions, components: the same language as in Medu),
and changing an existing Word file: filling the placeholders in its text,
exchanging texts, and changes at a place the file names or counts (a
bookmark, a content control, a row of a table, a paragraph), with `inspect`
to see what a file holds. `accessibility` reports what keeps people from
reading a Word file who do not see well. What works and what is still to come
is ticked in the [roadmap](docs/ROADMAP.md).

## What the program contains of others

Diagrams are measured with Liberation Sans 2.1.5 (Copyright (c) 2010 Google
Corporation, (c) 2012 Red Hat, Inc., with Reserved Font Name Liberation, under
the SIL Open Font License 1.1), which comes with Iteru and takes 0.8 MB of the
program. It is not put into the Word files. Whoever passes the program on adds
the licence of the font; [NOTICE](NOTICE) says where it is.
