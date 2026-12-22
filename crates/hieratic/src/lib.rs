//! Write Word documents from JSON.
//!
//! A document is described as data, checked, and written as a DOCX file
//! with real Word features: styles, numbering, tables, sections, fields.
//!
//! ```
//! let json = br#"{"hieratic": 1, "content": [
//!     {"type": "heading", "text": "Hello"},
//!     "A paragraph of text."
//! ]}"#;
//! let docx = hieratic::render(json, &hieratic::Options::default()).unwrap();
//! assert!(docx.starts_with(b"PK"));
//! ```
//!
//! The input is treated as hostile. Nothing in it is executed, no file is
//! opened and no network connection is made (pictures are handed over by
//! the caller in [`Files`]); sizes, nesting and counts are
//! limited by [`Limits`]. See `docs/ROADMAP.md` for what is done and what is
//! planned.

// For the JSON Schema, which is written as one large value.
#![recursion_limit = "256"]

mod access;
mod adapt;
pub mod arrange;
mod barcode;
pub mod bib;
mod bitmap;
mod bound;
pub mod chart;
mod charting;
pub mod codes;
pub mod color;
mod control;
mod convert;
mod copies;
mod counts;
pub mod curve;
pub mod data;
pub mod decode;
pub mod diagram;
pub mod docx;
pub mod edit;
pub mod finer;
mod font;
mod formfield;
pub mod forms;
pub mod glue;
mod graft;
mod highlight;
mod imagery;
pub mod index;
pub mod inline_box;
pub mod literature;
mod lock;
mod marks;
pub mod math;
mod mend;
mod merge;
pub mod model;
pub mod moved;
mod newer;
mod notes;
pub mod numbering;
mod pages;
mod paint;
mod parts;
mod pdfpage;
pub mod picture;
mod pixels;
pub mod places;
mod quoting;
mod registers;
mod reshape;
pub mod revision;
mod room;
mod rough;
mod rows;
pub mod shape;
mod sites;
mod spread;
mod strict;
mod tally;
pub mod template;
pub mod track;
mod tree;
mod turns;
mod usual;
pub mod values;
mod warnings;
mod winding;
pub mod xml;
pub mod zip;

use std::fmt;

pub use decode::Problem;
pub use medu_template::{csv, format};
pub use model::Document;
pub use picture::Files;

/// Bounds on what one document may cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The most bytes of JSON.
    pub max_input_bytes: usize,
    /// The deepest nesting of elements.
    pub max_depth: usize,
    /// The most elements: paragraphs, runs, cells and so on.
    pub max_elements: usize,
    /// The most bytes of the finished file.
    pub max_output_bytes: usize,
    /// The longest that reading and writing one document may take, in
    /// milliseconds. Checked between elements, so a document is given up
    /// shortly after the time is over, not exactly then.
    pub max_millis: u64,
    /// The most bytes of one picture.
    pub max_picture_bytes: usize,
    /// The most pixels along one side of a picture.
    pub max_picture_side: u32,
    /// How often a document may place a picture. The same picture placed
    /// twice is stored once.
    pub max_pictures: usize,
    /// What filling in data may cost.
    pub data: data::DataLimits,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 32 << 20,
            max_depth: 32,
            max_elements: 500_000,
            max_output_bytes: 128 << 20,
            max_millis: 30_000,
            max_picture_bytes: 32 << 20,
            max_picture_side: 20_000,
            max_pictures: 5_000,
            data: data::DataLimits::default(),
        }
    }
}

/// How a document is rendered.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The limits.
    pub limits: Limits,
    /// The files the document may name, such as pictures. Hieratic opens
    /// no files by itself.
    pub files: Files,
    /// Values for the placeholders of the document, laid over its own
    /// `data` key by key.
    pub data: Option<serde_json::Value>,
}

/// Why a document could not be rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The input is larger than the limit allows.
    TooLarge {
        /// The limit in bytes.
        limit: usize,
    },
    /// The input is not JSON.
    Json {
        /// The line of the mistake, from 1.
        line: usize,
        /// The column of the mistake, from 1.
        column: usize,
        /// What is wrong.
        message: String,
    },
    /// The JSON does not describe a document. Every problem found is listed.
    Invalid(Vec<Problem>),
    /// The document cannot be written within the limits.
    Limit(String),
}

impl Error {
    /// The problems, one for each thing that is wrong.
    pub fn problems(&self) -> Vec<Problem> {
        match self {
            Self::Invalid(p) => p.clone(),
            other => vec![Problem {
                path: String::new(),
                message: other.to_string(),
                hint: None,
            }],
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { limit } => write!(f, "the input is larger than {limit} bytes"),
            Self::Json {
                line,
                column,
                message,
            } => write!(
                f,
                "the JSON cannot be read: line {line}, column {column}: {message}"
            ),
            Self::Invalid(problems) => {
                write!(f, "the document has {} problem(s)", problems.len())?;
                for p in problems {
                    write!(f, "\n  {p}")?;
                }
                Ok(())
            }
            Self::Limit(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for Error {}

/// Reads and checks a document that names no files.
pub fn parse(json: &[u8], limits: &Limits) -> Result<Document, Error> {
    parse_until(json, limits, &Files::new(), None, deadline(limits))
}

/// Reads and checks a document; `files` are the pictures it may name.
pub fn parse_with_files(json: &[u8], limits: &Limits, files: &Files) -> Result<Document, Error> {
    parse_until(json, limits, files, None, deadline(limits))
}

/// Reads and checks a document with the files and the data of `options`.
pub fn parse_with_options(json: &[u8], options: &Options) -> Result<Document, Error> {
    parse_until(
        json,
        &options.limits,
        &options.files,
        options.data.as_ref(),
        deadline(&options.limits),
    )
}

/// Reads JSON as strictly as a document is read: no name twice in one
/// object, nothing behind the value.
pub fn read_json(json: &[u8], limits: &Limits) -> Result<serde_json::Value, Error> {
    if json.len() > limits.max_input_bytes {
        return Err(Error::TooLarge {
            limit: limits.max_input_bytes,
        });
    }
    // Some programs put a byte order mark in front of UTF-8.
    let json = json.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(json);
    strict::from_slice(json).map_err(|e| Error::Json {
        line: e.line(),
        column: e.column(),
        message: {
            // serde_json appends the position; it is reported separately.
            let m = e.to_string();
            decode::readable(m.split(" at line ").next().unwrap_or(&m))
        },
    })
}

/// Reads a document and fills in its data, without checking the result:
/// placeholders, repetition, conditions and components are resolved, and
/// `data`, `let` and `components` are gone. A document that uses none of
/// this comes back as it is. The paths in the problems of a filled
/// document refer to what this returns.
pub fn expand(
    json: &[u8],
    data: Option<&serde_json::Value>,
    limits: &Limits,
) -> Result<serde_json::Value, Error> {
    Ok(filled(read_json(json, limits)?, data, limits, deadline(limits))?.0)
}

/// What is wrong, in words that cannot steer a terminal: some quote what the
/// document or a file says.
fn invalid(mut problems: Vec<Problem>) -> Error {
    for p in &mut problems {
        for text in [Some(&mut p.path), Some(&mut p.message), p.hint.as_mut()] {
            if let Some(text) = text
                && text.contains(decode::steers)
            {
                *text = decode::readable(text);
            }
        }
    }
    Error::Invalid(problems)
}

/// The document with its data filled in, and the data.
fn filled(
    value: serde_json::Value,
    data: Option<&serde_json::Value>,
    limits: &Limits,
    deadline: Option<std::time::Instant>,
) -> Result<(serde_json::Value, Option<serde_json::Value>), Error> {
    if value.is_object() && (data::uses_data(&value) || data.is_some()) {
        let (doc, data) = data::expand(&value, data, limits.data, deadline).map_err(invalid)?;
        return Ok((doc, Some(data)));
    }
    Ok((value, None))
}

fn parse_until(
    json: &[u8],
    limits: &Limits,
    files: &Files,
    data: Option<&serde_json::Value>,
    deadline: Option<std::time::Instant>,
) -> Result<Document, Error> {
    let (value, data) = filled(read_json(json, limits)?, data, limits, deadline)?;
    let mut cx = decode::Cx::new(limits.max_depth, limits.max_elements);
    cx.data = data.map(std::sync::Arc::new);
    cx.data_limits = limits.data;
    cx.set_deadline(deadline);
    cx.pictures.files = files.clone();
    cx.pictures.max_bytes = limits.max_picture_bytes;
    cx.pictures.max_side = limits.max_picture_side;
    cx.pictures.max_count = limits.max_pictures;
    cx.max_output = limits.max_output_bytes;
    let doc = Document::from_value(&value, &mut cx);
    if cx.timed_out() {
        return Err(Error::Limit(format!(
            "reading the document takes longer than {} ms",
            limits.max_millis
        )));
    }
    let mut told = std::mem::take(&mut cx.pictures.mended);
    told.append(&mut cx.told);
    let problems = cx.finish();
    match doc {
        Some(mut doc) if problems.is_empty() => {
            doc.derived.warnings = warnings::of(&doc, &value);
            doc.derived.warnings.extend(told);
            Ok(doc)
        }
        _ => Err(invalid(problems)),
    }
}

fn deadline(limits: &Limits) -> Option<std::time::Instant> {
    std::time::Instant::now().checked_add(std::time::Duration::from_millis(limits.max_millis))
}

/// Checks a document and lists everything that is wrong with it. An empty
/// list means that [`render`] will accept the document.
pub fn check(json: &[u8], limits: &Limits) -> Vec<Problem> {
    check_with_files(json, limits, &Files::new())
}

/// Lists what is wrong with a document, with the files and the data of
/// `options`.
pub fn check_with_options(json: &[u8], options: &Options) -> Vec<Problem> {
    match parse_with_options(json, options) {
        Ok(_) => Vec::new(),
        Err(e) => e.problems(),
    }
}

/// Checks a document like [`check_with_options`]. If nothing is wrong, it
/// gives what the document says without any effect, such as a heading with
/// a number where headings are not numbered.
pub fn examine(json: &[u8], options: &Options) -> Result<Vec<Problem>, Error> {
    Ok(parse_with_options(json, options)?.derived.warnings)
}

/// Checks a document that may name the pictures in `files`.
pub fn check_with_files(json: &[u8], limits: &Limits, files: &Files) -> Vec<Problem> {
    match parse_with_files(json, limits, files) {
        Ok(_) => Vec::new(),
        Err(e) => e.problems(),
    }
}

/// Renders a document written in JSON as the bytes of a DOCX file. The same
/// input gives the same bytes.
pub fn render(json: &[u8], options: &Options) -> Result<Vec<u8>, Error> {
    Ok(render_and_warn(json, options)?.0)
}

/// Renders a document like [`render`], and gives the warnings of
/// [`examine`] with it.
pub fn render_and_warn(json: &[u8], options: &Options) -> Result<(Vec<u8>, Vec<Problem>), Error> {
    // Reading and writing share one time limit.
    let deadline = deadline(&options.limits);
    let doc = parse_until(
        json,
        &options.limits,
        &options.files,
        options.data.as_ref(),
        deadline,
    )?;
    let bytes = write_until(&doc, options, deadline)?;
    Ok((bytes, doc.derived.warnings))
}

/// Renders a checked document as the bytes of a DOCX file.
pub fn render_document(doc: &Document, options: &Options) -> Result<Vec<u8>, Error> {
    write_until(doc, options, deadline(&options.limits))
}

fn write_until(
    doc: &Document,
    options: &Options,
    deadline: Option<std::time::Instant>,
) -> Result<Vec<u8>, Error> {
    // A file that was changed is ready: it was changed when it was
    // checked.
    let bytes = match doc.edited() {
        Some(bytes) => bytes.to_vec(),
        None => {
            docx::write(doc, deadline, options.limits.max_output_bytes).map_err(Error::Limit)?
        }
    };
    if bytes.len() > options.limits.max_output_bytes {
        return Err(Error::Limit(format!(
            "the file would be larger than {} bytes",
            options.limits.max_output_bytes
        )));
    }
    Ok(bytes)
}

/// Says what an existing Word file holds that changes can name: its
/// paragraphs and tables by number, the rows of its tables, its
/// bookmarks, content controls and placeholders. A program reads this
/// before it writes `changes`.
///
/// The file is checked as it is before it is changed, so a file that
/// would be refused is refused here.
pub fn inspect(file: &[u8], limits: &Limits) -> Result<serde_json::Value, Error> {
    looked_at(edit::inspect(file, &looking(limits)))
}

/// Says what in a Word file keeps people from reading it who use a screen
/// reader or do not see well: a list with an entry for each place, empty if
/// nothing was found. It reports what a program can see; whether a
/// description says the right thing only a person can tell.
pub fn accessibility(file: &[u8], limits: &Limits) -> Result<serde_json::Value, Error> {
    looked_at(edit::accessibility(file, &looking(limits)))
}

fn looking(limits: &Limits) -> edit::EditLimits {
    edit::EditLimits {
        max_nodes: 2_000_000,
        max_bytes: limits.max_output_bytes,
        max_replacements: 0,
        deadline: deadline(limits),
    }
}

fn looked_at(
    found: Result<serde_json::Value, Vec<edit::Trouble>>,
) -> Result<serde_json::Value, Error> {
    found.map_err(|troubles| {
        invalid(
            troubles
                .into_iter()
                .map(|t| Problem {
                    path: t.path,
                    message: t.message,
                    hint: t.hint,
                })
                .collect(),
        )
    })
}

/// The JSON Schema of the document format.
pub fn schema() -> serde_json::Value {
    Document::json_schema()
}

/// The parts of the format that have a schema and an example of their own,
/// each with what it is: every element, and things such as "page".
pub fn parts() -> Vec<(String, String)> {
    parts::names()
}

/// The JSON Schema of one part, short enough to be read at once.
pub fn schema_of(part: &str) -> Option<serde_json::Value> {
    parts::schema_of(part)
}

/// A small document that shows a part of the format.
pub fn example_of(part: &str) -> Option<&'static str> {
    parts::example_of(part)
}

/// What to say when there is no part of this name, for programs that hand
/// [`schema_of`] and [`example_of`] on: the part that was probably meant, and
/// all there are.
pub fn unknown_part(name: &str) -> String {
    parts::unknown(name)
}
