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

pub mod decode;
pub mod docx;
pub mod fill;
pub mod model;
pub mod numbering;
pub mod picture;
mod strict;
pub mod template;
pub mod values;
pub mod xml;
pub mod zip;

use std::fmt;

pub use decode::Problem;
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
    parse_until(json, limits, &Files::new(), deadline(limits))
}

/// Reads and checks a document; `files` are the pictures it may name.
pub fn parse_with_files(json: &[u8], limits: &Limits, files: &Files) -> Result<Document, Error> {
    parse_until(json, limits, files, deadline(limits))
}

fn parse_until(
    json: &[u8],
    limits: &Limits,
    files: &Files,
    deadline: Option<std::time::Instant>,
) -> Result<Document, Error> {
    if json.len() > limits.max_input_bytes {
        return Err(Error::TooLarge {
            limit: limits.max_input_bytes,
        });
    }
    // Some programs put a byte order mark in front of UTF-8.
    let json = json.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(json);
    let value = strict::from_slice(json).map_err(|e| Error::Json {
        line: e.line(),
        column: e.column(),
        message: {
            // serde_json appends the position; it is reported separately.
            let m = e.to_string();
            m.split(" at line ").next().unwrap_or(&m).to_owned()
        },
    })?;
    let mut cx = decode::Cx::new(limits.max_depth, limits.max_elements);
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
    let problems = cx.finish();
    match doc {
        Some(doc) if problems.is_empty() => Ok(doc),
        _ => Err(Error::Invalid(problems)),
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
    // Reading and writing share one time limit.
    let deadline = deadline(&options.limits);
    let doc = parse_until(json, &options.limits, &options.files, deadline)?;
    write_until(&doc, options, deadline)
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
    // A file that was filled is ready: it was filled when it was checked.
    let bytes = match doc.filled() {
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

/// The JSON Schema of the document format.
pub fn schema() -> serde_json::Value {
    Document::json_schema()
}
