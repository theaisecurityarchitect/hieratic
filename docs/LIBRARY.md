# Hieratic as a library

Everything the program `hieratic` does can be done by a Rust program
through the crate `hieratic`, without the command line. Input and output are
bytes; the library never opens a file by a path.

```toml
[dependencies]
hieratic = { git = "https://github.com/theaisecurityarchitect/hieratic.git", rev = "<commit>", default-features = false }
```

## Rendering

```rust
let mut options = hieratic::Options::default();
// Pictures, templates, Word files to change, bibliographies: by the name
// the document uses for them.
options.files.insert("logo.png", png_bytes);
options.files.insert("letterhead.docx", template_bytes);
// Values for the placeholders, laid over the `data` of the document.
options.data = Some(serde_json::json!({"customer": "Harbour Bakery Ltd"}));
let docx: Vec<u8> = hieratic::render(json_bytes, &options)?;
```

- `render(json, &options) -> Result<Vec<u8>, Error>` writes a DOCX file. The
  same input gives the same bytes.
- `render_and_warn` gives the warnings of `examine` along with the file.
- A table in CSV becomes data with `hieratic::csv::read(bytes, CsvOptions)`;
  put the rows under a name in `options.data`.
- To change an existing Word file or to use one as a template, hand it over
  in `options.files` and name it in the document (`"template"` or
  `"changes"`, see FORMAT.md). `inspect(file, &limits)` says what in a file
  can be named, as JSON; `accessibility(file, &limits)` lists what keeps
  people with a screen reader from reading it.

## Checking

- `check_with_options(json, &options) -> Vec<Problem>`: an empty list means
  `render` takes the document.
- `examine(json, &options) -> Result<Vec<Problem>, Error>` also gives
  warnings: things the document says that have no effect, signs of Markdown
  in its texts, and lists of pages whose numbers Word has yet to fill in.
- `Problem { path, message, hint }`: `path` is a JSON Pointer such as
  `/content/3/columns`, empty for the whole document; `hint` says how to put
  it right, where that can be told.
- `Error` is `TooLarge`, `Json { line, column, message }`,
  `Invalid(Vec<Problem>)` or `Limit(String)`; `Error::problems()` turns
  each into a list of problems. The command line writes the same fields as
  JSON with `--json`.
- `expand(json, data, &limits)` shows the document after the data is filled
  in, without checking it; the paths of problems in a filled document refer
  to it.

## Schema and examples

- `parts() -> Vec<(String, String)>`: every part that has a schema and an
  example of its own, with a line on what it is (`paragraph`, `table`,
  `page`, ...).
- `schema_of(part) -> Option<Value>`: the JSON Schema of one part, short
  enough to read at once. `schema()` is the whole schema.
- `example_of(part) -> Option<&'static str>`: a small document that shows
  the part.
- `unknown_part(name) -> String`: what to say when there is no part of that
  name: the one that was probably meant, and all there are.

## Limits

`Options::limits` is a `Limits`; the defaults are:

| Field | Default |
|---|---|
| `max_input_bytes` (JSON) | 32 MiB |
| `max_depth` | 32 |
| `max_elements` | 500 000 |
| `max_output_bytes` | 128 MiB |
| `max_millis` (time for one document) | 30 000 |
| `max_picture_bytes` | 32 MiB |
| `max_picture_side` (pixels) | 20 000 |
| `max_pictures` | 5 000 |
| `data` (filling in data) | see `data::DataLimits` |

The time is checked between elements, so a document is given up shortly
after it is over. Memory has no limit of its own: it follows from the sizes
above, and a host that needs a hard bound sets one for the process. More
limits that cannot be changed are listed at the end of FORMAT.md.

## What the library touches

- **Files:** none. Everything comes in as bytes and goes out as bytes.
- **Network:** none. Addresses in documents are written as links and never
  fetched.
- **Environment variables:** none.
- **Clock:** only to keep to `max_millis`; the clock never reaches the file.
- **Threads:** Hieratic starts none. With the feature `pdf-pages`, Medu runs
  the drawing of a page of a PDF file on one thread of its own with a large
  stack and waits for it, so the call stays synchronous.
- No `unsafe` code in Hieratic.

## Features

- `pdf-pages` (on by default): pages of PDF files can be placed as pictures.
  It brings Medu with the PDF reader hayro and the drawing library krilla,
  and with them most of the size of the program. A host that does not need
  it turns default features off; a PDF file given as a picture is then
  refused with a message that says so.

Diagrams (Iteru), charts and the shared layer of Office files (Kheru) are
always part of it.
