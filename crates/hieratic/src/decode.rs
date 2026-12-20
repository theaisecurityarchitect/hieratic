//! Reads checked JSON into the document model and describes the model as a
//! JSON Schema.
//!
//! Model types are declared once with [`object!`] or [`keyword!`]. One
//! declaration gives the Rust type, its decoder and its schema, so the three
//! always agree. Decoding does not stop at the first mistake: it collects
//! every problem, each with the path of the value, the reason and, where one
//! can be guessed, a suggestion.
//!
//! The shape of this module follows its sibling in Medu, so that documents
//! for both programs are checked and described in the same way.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use serde_json::{Map, Value, json};

/// One thing that is wrong with a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Where the value is, as a JSON Pointer such as `/content/3/columns`.
    /// Empty for the document itself.
    pub path: String,
    /// What is wrong.
    pub message: String,
    /// How to put it right, if that can be told.
    pub hint: Option<String>,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = if self.path.is_empty() {
            "(document)"
        } else {
            &self.path
        };
        write!(f, "{path}: {}", self.message)?;
        if let Some(hint) = &self.hint {
            write!(f, " ({hint})")?;
        }
        Ok(())
    }
}

/// The most problems reported for one document.
pub const MAX_PROBLEMS: usize = 100;

enum Seg {
    Key(String),
    Index(usize),
}

/// The room between the usual margins of a page where nothing is said of it:
/// 160 by 247 millimetres, in points.
const PAGE: (f64, f64) = (160.0 * 72.0 / 25.4, 247.0 * 72.0 / 25.4);

/// Where the size of letters comes from. One that is written counts for more
/// than that of a style, and what is made larger has to know both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SizeFrom {
    /// An element says it.
    Said,
    /// The style of what is around: plain paragraphs have it by themselves.
    Style,
    /// Plain text was made larger.
    Grown,
    /// Text in a style was made larger: plain paragraphs have to say it.
    GrownStyle,
}

/// The state of one decoding run: where we are, what went wrong so far and
/// how much of each budget is used.
pub struct Cx {
    path: Vec<Seg>,
    problems: Vec<Problem>,
    dropped: usize,
    max_depth: usize,
    depth: usize,
    max_elements: usize,
    elements: usize,
    elements_reported: bool,
    deadline: Option<std::time::Instant>,
    /// The size of the text around what is read, in points.
    pub em: f64,
    /// The looks an element around gives to what is in it.
    pub(crate) handed: std::sync::Arc<Map<String, Value>>,
    /// Those of them that the next element takes itself.
    pub(crate) given: Map<String, Value>,
    /// What styles say about words that Word knows only at the words.
    pub(crate) word_looks: BTreeMap<String, Map<String, Value>>,
    /// The width and height between the margins of the page, in points.
    pub room: (f64, f64),
    /// What the shares of the points of an outline are taken of, in points.
    pub outline: (f64, f64),
    /// The same for a page as a whole, whatever its columns.
    pub(crate) sheet: (f64, f64),
    /// What the pages here say about their sizes.
    pub(crate) paper: Map<String, Value>,
    /// The columns of the table whose cells are read.
    pub(crate) grid: crate::room::Grid,
    /// The looks of the text in the line that is read.
    pub(crate) line_looks: std::sync::Arc<Map<String, Value>>,
    /// The size of that line where it is not that of the text around.
    pub(crate) line_em: Option<f64>,
    /// Whether the size of the text around moved content was set by what is
    /// around.
    pub(crate) has_size: bool,
    /// Where the size that is handed on comes from.
    pub(crate) size_from: SizeFrom,
    /// The same for the size in `passed`.
    pub(crate) passed_from: SizeFrom,
    /// The same for the size of the line.
    pub(crate) line_from: SizeFrom,
    /// The size that headings have from the box they are in.
    pub(crate) head_size: Option<f64>,
    /// Right in a box made for moved content in a quotation or a header: the
    /// size of lists there, which do not take that of the style around.
    pub(crate) box_plain: Option<f64>,
    /// Whether it is read only to say what is wrong, and leaves room alone.
    pub(crate) hidden: bool,
    /// How much larger the words in drawings become, whose form is made
    /// larger by a group around them.
    pub(crate) grown: f64,
    /// The looks that elements of Word hand on to the text in them.
    pub(crate) passed: std::sync::Arc<Map<String, Value>>,
    /// The sizes of letters that styles set, in points.
    pub(crate) style_sizes: std::sync::Arc<BTreeMap<String, f64>>,
    /// The same as they are in footnotes and endnotes, once there was one.
    pub(crate) note_sizes: [Option<std::sync::Arc<BTreeMap<String, f64>>>; 2],
    /// Whether moved content becomes part of a drawing around it.
    pub(crate) as_drawing: bool,
    /// The margin below the text, in points.
    pub below_text: f64,
    timed_out: bool,
    /// How many sections were read.
    pub sections: usize,
    /// How many tables of contents were read.
    pub tocs: usize,
    /// Whether a footnote or an endnote is being read.
    pub in_note: bool,
    /// Whether the cell of a table is being read.
    pub in_cell: bool,
    /// What is known about quotation marks.
    pub quoting: crate::quoting::Quoting,
    /// Whether the text of a shape is being read.
    pub in_shape: bool,
    /// Whether the line that is read belongs to a drawing.
    pub drawn: bool,
    /// Whether new content for an existing file is being read.
    pub in_change: bool,
    /// Whether that content goes into a header or a footer.
    pub in_margin: bool,
    /// How many groups of drawings are open.
    pub in_group: usize,
    /// The JSON Pointer of each section.
    pub section_places: Vec<String>,
    /// The JSON Pointers of the sections and controls that hold content of
    /// the document itself, and whether they are controls.
    pub holders: BTreeMap<String, bool>,
    /// The names of the styles the document defines, each with the word for
    /// its kind. Known before the content is read, so that a wrong name can
    /// be reported where it is used.
    pub style_names: BTreeMap<String, &'static str>,
    /// Labels defined so far, with the path of their element.
    pub labels: BTreeMap<String, String>,
    /// References to labels, checked when the whole document is read: the
    /// path of the reference and the label it names.
    pub refs: Vec<(String, String)>,
    /// Those of them that may be an address without its beginning.
    pub bare_targets: std::collections::BTreeSet<String>,
    /// The pictures the document may name, and their limits.
    pub pictures: Pictures,
    /// The fonts the document brings along: where, and the family.
    pub brought_fonts: Vec<(String, Vec<String>)>,
    /// Warnings: what was said without stopping.
    pub told: Vec<Problem>,
    /// The fonts that are named anywhere, in lower case.
    pub named_fonts: std::collections::BTreeSet<String>,
    /// Whether a figure is being read.
    pub in_figure: bool,
    /// Whether single headings say that they are numbered, so that those
    /// that say nothing are not.
    pub headings_count: bool,
    /// Whether the text a comment is about is being read.
    pub in_comment: bool,
    /// How many comments and answers were read.
    pub comments: usize,
    /// The sequences the figures of the document are counted in.
    pub figure_kinds: std::collections::BTreeSet<String>,
    /// The labels whose number alone is referred to.
    pub number_refs: std::collections::BTreeSet<String>,
    /// The lists of figures: where each stands and the kind it names.
    pub figure_lists: Vec<(String, String)>,
    /// Where the title of the document is shown.
    pub titles: Vec<String>,
    /// Where an index stands.
    pub index_places: Vec<String>,
    /// Whether a term is marked for the index.
    pub indexed: bool,
    /// The levels of headings whose last one before a page a header shows.
    pub(crate) headings_before: std::collections::BTreeSet<u8>,
    /// The names of the texts that headers look for.
    pub(crate) mark_names: std::collections::BTreeSet<String>,
    /// Where headers look for such a text, and its name.
    pub(crate) running: Vec<(String, String)>,
    /// Marks that stood between blocks and wait for the next paragraph.
    pub(crate) marks: Vec<crate::model::Inl>,
    /// The works that are cited: where, and by which key.
    pub cited: Vec<(String, String)>,
    /// The citations, in the order they were read.
    pub cites: Vec<crate::literature::Cite>,
    /// The citations in the text of shapes.
    pub cite_shapes: Vec<String>,
    /// Footnotes and citations, in the order they were read.
    pub note_events: Vec<crate::literature::Event>,
    /// Where the bibliography stands.
    pub bibliography: Option<String>,
    /// The fields that show a property: where each stands and the
    /// property it names.
    pub property_fields: Vec<(String, String)>,
    /// How many works the lists of a file that is changed have.
    pub works_before: usize,
    /// The template the document is written into.
    pub template: Option<std::sync::Arc<crate::template::Template>>,
    /// Whether a template was named that could not be read. Its styles
    /// are not known then, and names of styles are not checked.
    pub template_failed: bool,
    /// The data of the request, with what "let" calculated, for the
    /// placeholders of a file that is changed.
    pub data: Option<std::sync::Arc<Value>>,
    /// What filling in data may cost.
    pub data_limits: crate::data::DataLimits,
    /// The most bytes a file written may have.
    pub max_output: usize,
    /// Whether content marked as a tracked change is being read: marked as
    /// deleted (true) or as inserted.
    pub in_tracked: Option<bool>,
    /// The controls that are bound to data.
    pub binds: crate::control::Binds,
    /// The diagrams that are drawn when the theme is known.
    pub diagrams: Vec<crate::diagram::Waiting>,
}

/// A picture that was found: its bytes and what was read from them.
pub type Found = (std::sync::Arc<[u8]>, crate::picture::Info);

/// What the reading of a document knows about pictures.
#[derive(Debug, Default)]
pub struct Pictures {
    /// The files handed over by the caller.
    pub files: crate::picture::Files,
    /// The most bytes of one picture.
    pub max_bytes: usize,
    /// The most pixels along one side of a picture.
    pub max_side: u32,
    /// How often a document may place a picture.
    pub max_count: usize,
    /// How many pictures were placed so far.
    pub count: usize,
    /// Files that were looked at already: what is in them, or why they
    /// cannot be used. A file named a thousand times is read once.
    pub known: BTreeMap<String, Result<Found, String>>,
    /// How many dots of pictures that are written anew may still be read.
    pub dots: u64,
    /// The moment at which the reading of the document gives up.
    pub until: Option<std::time::Instant>,
    /// What was taken out of pictures, as warnings.
    pub mended: Vec<Problem>,
    /// The bitmaps of the SVG pictures, for older programs.
    pub(crate) bitmaps: crate::bitmap::Bitmaps,
    /// The pictures whose dots stay square.
    pub(crate) pixels: crate::pixels::Pixels,
}

impl Cx {
    /// A fresh context with the given nesting and element budgets.
    pub fn new(max_depth: usize, max_elements: usize) -> Self {
        Self {
            path: Vec::new(),
            problems: Vec::new(),
            dropped: 0,
            max_depth,
            depth: 0,
            max_elements,
            elements: 0,
            elements_reported: false,
            deadline: None,
            em: 11.0,
            handed: std::sync::Arc::default(),
            given: Map::new(),
            word_looks: BTreeMap::new(),
            room: PAGE,
            outline: PAGE,
            sheet: PAGE,
            paper: Map::new(),
            grid: Default::default(),
            line_looks: Default::default(),
            line_em: None,
            grown: 1.0,
            has_size: false,
            size_from: SizeFrom::Style,
            passed_from: SizeFrom::Said,
            line_from: SizeFrom::Said,
            head_size: None,
            box_plain: None,
            hidden: false,
            passed: Default::default(),
            style_sizes: Default::default(),
            note_sizes: Default::default(),
            as_drawing: false,
            below_text: 70.9,
            timed_out: false,
            sections: 0,
            tocs: 0,
            in_note: false,
            in_cell: false,
            quoting: crate::quoting::Quoting::default(),
            in_shape: false,
            drawn: false,
            in_change: false,
            in_margin: false,
            in_group: 0,
            section_places: Vec::new(),
            holders: BTreeMap::new(),
            style_names: BTreeMap::new(),
            labels: BTreeMap::new(),
            refs: Vec::new(),
            bare_targets: std::collections::BTreeSet::new(),
            in_figure: false,
            headings_count: false,
            figure_kinds: std::collections::BTreeSet::new(),
            number_refs: std::collections::BTreeSet::new(),
            in_comment: false,
            in_tracked: None,
            comments: 0,
            figure_lists: Vec::new(),
            titles: Vec::new(),
            index_places: Vec::new(),
            indexed: false,
            headings_before: std::collections::BTreeSet::new(),
            mark_names: std::collections::BTreeSet::new(),
            running: Vec::new(),
            marks: Vec::new(),
            cited: Vec::new(),
            cites: Vec::new(),
            cite_shapes: Vec::new(),
            note_events: Vec::new(),
            works_before: 0,
            bibliography: None,
            property_fields: Vec::new(),
            template: None,
            template_failed: false,
            data: None,
            data_limits: crate::data::DataLimits::default(),
            max_output: 128 << 20,
            binds: crate::control::Binds::default(),
            diagrams: Vec::new(),
            brought_fonts: Vec::new(),
            told: Vec::new(),
            named_fonts: std::collections::BTreeSet::new(),
            pictures: Pictures {
                max_bytes: 32 << 20,
                max_side: 20_000,
                max_count: 5_000,
                dots: crate::convert::ALL_DOTS,
                ..Pictures::default()
            },
        }
    }

    /// Reads something only to learn about it: what goes wrong and what it
    /// names leaves no trace, but it counts as work.
    pub(crate) fn trial<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> T {
        self.apart(read).0
    }

    /// Reads what will not stand in the document only to say what is wrong
    /// with it.
    pub(crate) fn rehearse<T>(&mut self, read: impl FnOnce(&mut Self) -> T) {
        let path = self.path.len();
        let (_, mut t) = self.apart(read);
        t.path.truncate(path);
        for p in t.problems {
            if self.problems.len() >= MAX_PROBLEMS {
                self.drop_problem();
            } else {
                self.problems.push(p);
            }
        }
        self.dropped += t.dropped;
    }

    /// The style of the header or footer whose content begins here.
    pub(crate) fn enters_edge(&self) -> Option<&'static str> {
        let [.., Seg::Key(page), Seg::Key(key)] = &self.path[..] else {
            return None;
        };
        if page != "page" {
            return None;
        }
        match key.replace('-', "_").as_str() {
            "header" | "first_header" | "even_header" => Some("header"),
            "footer" | "first_footer" | "even_footer" => Some("footer"),
            _ => None,
        }
    }

    /// Reads something with a state of its own, which is given back. The
    /// limits are those of the whole document.
    fn apart<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> (T, Self) {
        let mut t = Self::new(self.max_depth, self.max_elements);
        (t.depth, t.elements) = (self.depth, self.elements);
        (t.deadline, t.timed_out) = (self.deadline, self.timed_out);
        t.path = std::mem::take(&mut self.path);
        t.pictures = std::mem::take(&mut self.pictures);
        t.word_looks = std::mem::take(&mut self.word_looks);
        t.style_names = std::mem::take(&mut self.style_names);
        (t.em, t.line_em, t.grown) = (self.em, self.line_em, self.grown);
        (t.room, t.sheet, t.outline) = (self.room, self.sheet, self.outline);
        t.below_text = self.below_text;
        t.paper = self.paper.clone();
        t.grid = self.grid.clone();
        t.handed = self.handed.clone();
        (t.size_from, t.passed_from) = (self.size_from, self.passed_from);
        (t.line_from, t.head_size) = (self.line_from, self.head_size);
        t.box_plain = self.box_plain;
        t.line_looks = self.line_looks.clone();
        t.passed = self.passed.clone();
        t.style_sizes = self.style_sizes.clone();
        t.quoting = self.quoting.clone();
        t.template = self.template.clone();
        t.template_failed = self.template_failed;
        (t.in_group, t.as_drawing) = (self.in_group, self.as_drawing);
        (t.in_note, t.in_cell, t.in_shape) = (self.in_note, self.in_cell, self.in_shape);
        (t.in_change, t.in_margin) = (self.in_change, self.in_margin);
        (t.in_figure, t.in_comment) = (self.in_figure, self.in_comment);
        (t.in_tracked, t.drawn) = (self.in_tracked, self.drawn);
        t.hidden = self.hidden;
        t.holders = self.holders.clone();
        let count = t.pictures.count;
        let out = read(&mut t);
        t.pictures.count = count;
        self.pictures = std::mem::take(&mut t.pictures);
        self.word_looks = std::mem::take(&mut t.word_looks);
        self.style_names = std::mem::take(&mut t.style_names);
        self.path = std::mem::take(&mut t.path);
        // When the limits are reached, what comes next says so.
        self.elements = t.elements;
        self.timed_out |= t.timed_out;
        (out, t)
    }

    /// Gives what was said since `from` another place: what stood below
    /// `old`, seen from here, stands below `new`.
    pub(crate) fn moved_to(&mut self, from: (usize, usize), old: &str, new: &str) {
        let here = self.pointer();
        let old = format!("{here}{old}");
        let problems = self.problems.iter_mut().skip(from.0);
        for p in problems.chain(self.told.iter_mut().skip(from.1)) {
            if let Some(rest) = p.path.strip_prefix(&old)
                && (rest.is_empty() || rest.starts_with('/'))
            {
                p.path = format!("{here}{new}{rest}");
            }
        }
    }

    /// The path to the current value as a JSON Pointer.
    pub fn pointer(&self) -> String {
        let mut out = String::new();
        for seg in &self.path {
            out.push('/');
            match seg {
                Seg::Key(k) => {
                    for c in k.chars().take(80) {
                        match c {
                            '~' => out.push_str("~0"),
                            '/' => out.push_str("~1"),
                            c if steers(c) => out.push('?'),
                            c => out.push(c),
                        }
                    }
                }
                Seg::Index(i) => {
                    let _ = write!(out, "{i}");
                }
            }
        }
        out
    }

    /// Whether the list of problems is full. Further problems are only
    /// counted, so there is no point in working out hints for them.
    pub fn full(&self) -> bool {
        self.problems.len() >= MAX_PROBLEMS
    }

    /// A hint that names the closest of `options`, unless the list of
    /// problems is full already.
    pub fn suggest(&self, word: &str, options: &[&str]) -> Option<String> {
        if self.full() {
            None
        } else {
            suggest(word, options)
        }
    }

    /// Notes a problem that is not shown, and looks at the clock now and
    /// then: a flood of problems must not outlast the time limit.
    fn drop_problem(&mut self) {
        self.dropped += 1;
        if self.dropped.is_multiple_of(256) {
            self.check_time();
        }
    }

    /// Whether the time is up. Remembered once it is.
    pub fn check_time(&mut self) -> bool {
        if !self.timed_out
            && let Some(deadline) = self.deadline
            && std::time::Instant::now() >= deadline
        {
            self.timed_out = true;
        }
        self.timed_out
    }

    /// Runs `f` as if the value at this path were being read.
    pub fn at<T>(&mut self, pointer: &str, f: impl FnOnce(&mut Self) -> T) -> T {
        let path = pointer
            .split('/')
            .skip(1)
            .map(|s| Seg::Key(s.replace("~1", "/").replace("~0", "~")))
            .collect();
        let before = std::mem::replace(&mut self.path, path);
        let out = f(self);
        self.path = before;
        out
    }

    /// Says something about the current path that does not keep the document
    /// from being written.
    pub fn warn(&mut self, message: impl Into<String>, hint: Option<String>) {
        if self.told.len() < 50 {
            self.told.push(Problem {
                path: self.pointer(),
                message: message.into(),
                hint,
            });
        }
    }

    /// Records a problem at the current path.
    pub fn error(&mut self, message: impl Into<String>, hint: Option<String>) {
        if self.problems.len() >= MAX_PROBLEMS {
            self.drop_problem();
            return;
        }
        self.problems.push(Problem {
            path: self.pointer(),
            message: message.into(),
            hint,
        });
    }

    /// Records a problem with a fixed hint.
    pub fn error_hint(&mut self, message: impl Into<String>, hint: &str) {
        self.error(message, Some(hint.to_owned()));
    }

    /// Records that a value has the wrong JSON type.
    pub fn expected(&mut self, what: &str, got: &Value) {
        self.error(format!("expected {what}, found {}", describe(got)), None);
    }

    /// Runs `f` one object key deeper.
    pub fn key<T>(&mut self, key: &str, f: impl FnOnce(&mut Self) -> T) -> T {
        self.path.push(Seg::Key(key.to_owned()));
        let out = f(self);
        self.path.pop();
        out
    }

    /// Runs `f` one array index deeper.
    pub fn index<T>(&mut self, index: usize, f: impl FnOnce(&mut Self) -> T) -> T {
        self.path.push(Seg::Index(index));
        let out = f(self);
        self.path.pop();
        out
    }

    /// Runs `f` one element level deeper and refuses documents that are
    /// nested deeper than the limit.
    pub fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth >= self.max_depth {
            self.error(
                format!("elements are nested deeper than {} levels", self.max_depth),
                Some("flatten the document".into()),
            );
            return None;
        }
        self.depth += 1;
        let out = f(self);
        self.depth -= 1;
        out
    }

    /// Sets the moment at which reading gives up.
    pub fn set_deadline(&mut self, deadline: Option<std::time::Instant>) {
        self.deadline = deadline;
        self.pictures.until = deadline;
    }

    /// The moment at which reading gives up.
    pub fn deadline(&self) -> Option<std::time::Instant> {
        self.deadline
    }

    /// Whether reading gave up because it took too long.
    pub fn timed_out(&self) -> bool {
        self.timed_out
    }

    /// Counts one element against the budget. Returns `false` once the
    /// budget is used up; the problem is reported once.
    pub fn count_element(&mut self) -> bool {
        self.count_elements(1)
    }

    /// Counts `n` elements against the budget, for things that grow in the
    /// file without growing in the input, such as the empty cells that fill
    /// up a table.
    pub fn count_elements(&mut self, n: usize) -> bool {
        self.elements = self.elements.saturating_add(n);
        if self.timed_out {
            return false;
        }
        if self.elements % 256 < n.max(1)
            && let Some(deadline) = self.deadline
            && std::time::Instant::now() >= deadline
        {
            self.timed_out = true;
            self.error(
                "reading the document takes too long",
                Some("split the document".into()),
            );
            return false;
        }
        if self.elements > self.max_elements {
            if !self.elements_reported {
                self.elements_reported = true;
                self.error(
                    format!("the document has more than {} elements", self.max_elements),
                    Some("split the document".into()),
                );
            }
            return false;
        }
        true
    }

    /// Records a problem at another path than the current one.
    pub fn error_at(&mut self, path: String, message: impl Into<String>, hint: Option<String>) {
        if self.problems.len() >= MAX_PROBLEMS {
            self.drop_problem();
            return;
        }
        self.problems.push(Problem {
            path,
            message: message.into(),
            hint,
        });
    }

    /// Defines a label. A label that is already taken is a problem.
    pub fn define_label(&mut self, label: &str) {
        if !valid_name(label) {
            self.error_hint(
                format!("\"{}\" cannot be a label", shorten(label)),
                "use up to 40 letters, digits, \"-\", \"_\", \".\" or \":\", starting with a letter",
            );
            return;
        }
        let here = self.pointer();
        if let Some(first) = self.labels.get(label) {
            let first = first.clone();
            self.error(
                format!("the label \"{label}\" is already used at {first}"),
                Some("give every label its own name".into()),
            );
            return;
        }
        self.labels.insert(label.to_owned(), here);
    }

    /// Notes a reference to a label, to be checked at the end.
    pub fn refer(&mut self, label: &str) {
        // Every reference is an element, and those are limited.
        self.refs.push((self.pointer(), label.to_owned()));
    }

    /// Notes the target of a link that is written without "#": a label, or an
    /// address that lacks its beginning.
    pub fn refer_or_address(&mut self, label: &str) {
        self.refs.push((self.pointer(), label.to_owned()));
        if label.contains('.') {
            self.bare_targets.insert(self.pointer());
        }
    }

    /// Reports every reference to a label that does not exist.
    pub fn check_refs(&mut self) {
        let refs = std::mem::take(&mut self.refs);
        // Hints compare with a bounded number of labels, and only for
        // problems that are shown: the work does not grow with the product
        // of references and labels.
        let labels = std::mem::take(&mut self.labels);
        let names: Vec<&str> = labels.keys().take(2000).map(String::as_str).collect();
        for (path, label) in refs {
            if labels.contains_key(&label) {
                continue;
            }
            let hint = if self.bare_targets.contains(&path) {
                Some("the address of a page starts with https:".into())
            } else {
                self.suggest(&label, &names)
            };
            self.error_at(
                path,
                format!("there is no element with the label \"{}\"", shorten(&label)),
                hint,
            );
        }
        drop(names);
        self.labels = labels;
    }

    /// How many problems were found so far.
    pub fn problem_count(&self) -> usize {
        self.problems.len() + self.dropped
    }

    /// Whether nothing went wrong so far.
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty()
    }

    /// Ends the run and hands out the problems.
    pub fn finish(mut self) -> Vec<Problem> {
        if self.dropped > 0 {
            self.problems.push(Problem {
                path: String::new(),
                message: format!("{} more problems are not shown", self.dropped),
                hint: None,
            });
        }
        self.problems
    }
}

/// Whether `s` can name a label or a bookmark: a letter first, then up to 39
/// letters, digits or `-`, `_`, `.`, `:`.
pub fn valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_alphabetic()
        && s.chars().count() <= 40
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

/// A short description of a JSON value for error messages.
pub fn describe(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => format!("the boolean {b}"),
        Value::Number(n) => format!("the number {n}"),
        Value::String(s) => format!("the string \"{}\"", shorten(s)),
        Value::Array(_) => "an array".into(),
        Value::Object(_) => "an object".into(),
    }
}

/// Whether a sign could steer a terminal, begin a new line, turn the
/// direction of the text around or hide in it. Messages show none of them.
pub fn steers(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{61C}'
                | '\u{200B}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

/// The text with a space for each sign that messages do not show.
pub fn readable(s: &str) -> String {
    s.chars().map(|c| if steers(c) { ' ' } else { c }).collect()
}

/// At most 40 printable characters of `s`, for quoting in a message.
pub fn shorten(s: &str) -> String {
    let mut out: String = s
        .chars()
        .take(40)
        .map(|c| if steers(c) { ' ' } else { c })
        .collect();
    if s.chars().nth(40).is_some() {
        out.push('…');
    }
    out
}

/// The closest of `options` to `word`, if it is close enough to be a likely
/// misspelling.
pub fn closest<'s>(word: &str, options: impl IntoIterator<Item = &'s str>) -> Option<&'s str> {
    let word_l = word.to_ascii_lowercase();
    let mut best: Option<(usize, &str)> = None;
    for opt in options {
        let d = distance(&word_l, &opt.to_ascii_lowercase());
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, opt));
        }
    }
    let (d, opt) = best?;
    let limit = (word.chars().count().max(opt.chars().count()) / 3).max(1);
    (d <= limit).then_some(opt)
}

/// Edit distance with transpositions. Inputs are cut to 64 characters, so
/// the work is bounded whatever the document says.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().take(64).collect();
    let b: Vec<char> = b.chars().take(64).collect();
    let mut prev2: Vec<usize> = vec![0; b.len() + 1];
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(prev2[j - 2] + 1);
            }
            cur[j] = d;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// A hint that lists what would have been accepted, best guess first. Long
/// lists are cut so that a message stays readable.
pub fn suggest(word: &str, options: &[&str]) -> Option<String> {
    if options.is_empty() {
        return None;
    }
    let list = if options.len() > 40 {
        format!("{}, …", options[..40].join(", "))
    } else {
        options.join(", ")
    };
    Some(match closest(word, options.iter().copied()) {
        Some(c) => format!("did you mean \"{c}\"? allowed: {list}"),
        None => format!("allowed: {list}"),
    })
}

/// Collects the named schemas of a schema document.
#[derive(Default)]
pub struct Defs {
    defs: BTreeMap<String, Value>,
}

impl Defs {
    /// Says more about a property of a named schema, or with an empty name
    /// about the object itself.
    pub fn refine(&mut self, name: &str, property: &str, more: Value) {
        let Some(mut at) = self.defs.get_mut(name) else {
            return;
        };
        if !property.is_empty() {
            at = &mut at["properties"][property];
        }
        if let (Value::Object(at), Value::Object(more)) = (at, more) {
            at.extend(more);
        }
    }

    /// Registers a named schema once and returns a reference to it. The name
    /// is reserved before `build` runs, so recursive types end.
    pub fn named(&mut self, name: &str, build: impl FnOnce(&mut Self) -> Value) -> Value {
        if !self.defs.contains_key(name) {
            self.defs.insert(name.to_owned(), Value::Null);
            let schema = build(self);
            self.defs.insert(name.to_owned(), schema);
        }
        json!({ "$ref": format!("#/$defs/{name}") })
    }

    /// The collected schemas.
    pub fn into_map(self) -> Map<String, Value> {
        let mut all = self.defs.into_iter().collect();
        crate::adapt::fill_handed(&mut all);
        all
    }
}

/// A type that can be read from JSON and described as a schema.
pub trait Decode: Sized {
    /// Reads the value. On failure the problem is recorded in `cx`.
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self>;
    /// The JSON Schema of the accepted values.
    fn schema(defs: &mut Defs) -> Value;
    /// The JSON Schema of the accepted values as an entry of an array,
    /// where `null` may stand for nothing.
    fn item_schema(defs: &mut Defs) -> Value {
        Self::schema(defs)
    }
}

/// A type declared with [`object!`]: a JSON object with known keys.
pub trait Object: Default {
    /// The name used in messages and in the schema.
    const NAME: &'static str;
    /// Adds the accepted keys to `out`.
    fn field_names(out: &mut Vec<&'static str>);
    /// Sets one field. Returns `false` if the key is not known.
    fn set_field(&mut self, key: &str, v: &Value, cx: &mut Cx) -> bool;
    /// Adds the schema of each field to `props`.
    fn field_schemas(defs: &mut Defs, props: &mut Map<String, Value>);
    /// The keys that must be present.
    fn required() -> &'static [&'static str] {
        &[]
    }
}

/// Decodes an [`Object`] from a JSON value.
pub fn decode_object<T: Object>(v: &Value, cx: &mut Cx) -> Option<T> {
    let Value::Object(map) = v else {
        cx.expected(&format!("an object ({})", T::NAME), v);
        return None;
    };
    Some(decode_map(map, cx, &["type"]))
}

/// The size of the text in an element, if it says one.
fn own_size<T: Object>(map: &Map<String, Value>, around: f64) -> f64 {
    let Some(size) = map.get("size") else {
        return around;
    };
    let mut names = Vec::new();
    T::field_names(&mut names);
    if !names.contains(&"tracking") {
        return around;
    }
    let size = match size {
        Value::String(s) => match s.trim().strip_suffix("em") {
            Some(n) => n.trim().parse::<f64>().ok().map(|n| n * around),
            None => crate::values::Length::parse(s).ok().map(|l| l.0),
        },
        v => v.as_f64(),
    };
    size.filter(|s| *s > 0.0 && *s <= 1638.0).unwrap_or(around)
}

/// Decodes an [`Object`] from the entries of a JSON object. Keys in `skip`
/// belong to the caller. Unknown and missing keys are reported. A key may be
/// written with `-` in place of `_`.
pub fn decode_map<T: Object>(map: &Map<String, Value>, cx: &mut Cx, skip: &[&str]) -> T {
    let mut out = T::default();
    let around = cx.em;
    let given = if cx.given.is_empty() {
        Map::new()
    } else {
        std::mem::take(&mut cx.given)
    };
    let inner = if given.contains_key("size") {
        own_size::<T>(&given, around)
    } else {
        own_size::<T>(map, around)
    };
    let mut other_words = false;
    for (key, fv) in map {
        // A size counts in that of the text around, all else in the size.
        cx.em = if key == "size" { around } else { inner };
        if skip.contains(&key.as_str()) {
            continue;
        }
        let norm;
        let k: &str = if key.contains('-') {
            norm = key.replace('-', "_");
            &norm
        } else {
            key
        };
        if key.contains('-') && map.contains_key(k) {
            cx.key(key, |cx| {
                cx.error(
                    format!(
                        "\"{}\" is given twice, also as \"{}\"",
                        shorten(key),
                        shorten(k)
                    ),
                    Some("remove one of them".into()),
                );
            });
            continue;
        }
        let known = cx.key(key, |cx| out.set_field(k, fv, cx));
        if !known {
            let mut names = Vec::new();
            T::field_names(&mut names);
            if match k {
                "leading" => names.contains(&"line_spacing"),
                "par_spacing" => names.contains(&"line_spacing") && names.contains(&"below"),
                "region" => names.contains(&"lang"),
                _ => false,
            } {
                other_words = true;
                continue;
            }
            match crate::adapt::passes(T::NAME, k) {
                Some(None) => continue,
                Some(Some(why)) => {
                    cx.key(key, |cx| cx.warn(format!("has no effect: {why}"), None));
                    continue;
                }
                None => {}
            }
            if (names.contains(&"tracking") || crate::adapt::holds(T::NAME))
                && let Some(why) = crate::finer::unknown_to_word(k)
            {
                cx.key(key, |cx| cx.warn(format!("has no effect: {why}"), None));
                continue;
            }
            let hint = if cx.full() { None } else { suggest(k, &names) };
            cx.key(key, |cx| {
                cx.error(
                    format!("unknown property \"{}\" in {}", shorten(key), T::NAME),
                    hint,
                );
            });
        }
    }
    if other_words {
        let mut names = Vec::new();
        T::field_names(&mut names);
        let target = |k: &str| names.contains(&if k == "par_spacing" { "below" } else { k });
        for (key, v) in crate::adapt::translated(map, &target, cx) {
            let key = if key == "par_spacing" { "below" } else { key };
            // What is said in the words of Word goes first.
            if key == "lang" || !map.contains_key(key) {
                out.set_field(key, &v, cx);
            }
        }
    }
    if !given.is_empty() {
        crate::adapt::settle(&mut out, given, cx);
    }
    let looks = crate::adapt::of_style(T::NAME, map, cx);
    if !looks.is_empty() {
        crate::adapt::settle(&mut out, looks, cx);
    }
    cx.em = around;
    for req in T::required() {
        if !map.contains_key(*req) && !map.contains_key(&req.replace('_', "-")) {
            cx.error(format!("{} needs the property \"{req}\"", T::NAME), None);
        }
    }
    out
}

/// The schema of an [`Object`].
pub fn object_schema<T: Object>(defs: &mut Defs, doc: &str) -> Value {
    defs.named(T::NAME, |defs| {
        let mut props = Map::new();
        T::field_schemas(defs, &mut props);
        let mut schema = Map::new();
        schema.insert("type".into(), "object".into());
        if !doc.trim().is_empty() {
            schema.insert("description".into(), doc.trim().into());
        }
        schema.insert("properties".into(), Value::Object(props));
        let req = T::required();
        if !req.is_empty() {
            schema.insert("required".into(), req.to_vec().into());
        }
        Value::Object(schema)
    })
}

/// Adds a description to a schema. A reference is wrapped so that the
/// description is not lost; a type written out in place takes the
/// description of the property.
pub fn described(schema: Value, doc: &str) -> Value {
    let doc = doc.trim();
    if doc.is_empty() {
        return schema;
    }
    match schema {
        // What is said about the property is closer to the point than
        // what is said about its type in general.
        Value::Object(mut m) if !m.contains_key("$ref") => {
            m.insert("description".into(), doc.into());
            Value::Object(m)
        }
        other => json!({ "description": doc, "allOf": [other] }),
    }
}

/// Declares a model type that is a JSON object.
///
/// ```ignore
/// object! {
///     /// What the type is.
///     pub struct Name {
///         /// What the field is.
///         pub field: Type,
///         pub other: Type = default_expression,
///     }
///     flatten(text: TextProps)
///     required(field)
/// }
/// ```
#[macro_export]
macro_rules! object {
    (
        $(#[doc = $sdoc:literal])*
        pub struct $name:ident {
            $(
                $(#[doc = $fdoc:literal])*
                pub $field:ident : $ty:ty $(= $def:expr)? ,
            )*
        }
        $(flatten($($flat:ident : $flatty:ty),* $(,)?))?
        $(required($($req:ident),* $(,)?))?
    ) => {
        $(#[doc = $sdoc])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name {
            $(
                $(#[doc = $fdoc])*
                pub $field: $ty,
            )*
            $($(
                /// Properties shared with other elements.
                pub $flat: $flatty,
            )*)?
        }

        impl Default for $name {
            fn default() -> Self {
                Self {
                    $( $field: $crate::object!(@def $ty $(, $def)?), )*
                    $($( $flat: <$flatty as Default>::default(), )*)?
                }
            }
        }

        impl $crate::decode::Object for $name {
            const NAME: &'static str = stringify!($name);

            #[allow(unused_variables)]
            fn field_names(out: &mut Vec<&'static str>) {
                $( out.push(stringify!($field)); )*
                $($( <$flatty as $crate::decode::Object>::field_names(out); )*)?
            }

            #[allow(unused_variables)]
            fn set_field(
                &mut self,
                key: &str,
                v: &serde_json::Value,
                cx: &mut $crate::decode::Cx,
            ) -> bool {
                $(
                    if key == stringify!($field) {
                        if let Some(x) = <$ty as $crate::decode::Decode>::decode(v, cx) {
                            self.$field = x;
                        }
                        return true;
                    }
                )*
                $($(
                    if <$flatty as $crate::decode::Object>::set_field(&mut self.$flat, key, v, cx) {
                        return true;
                    }
                )*)?
                false
            }

            #[allow(unused_variables)]
            fn field_schemas(
                defs: &mut $crate::decode::Defs,
                props: &mut serde_json::Map<String, serde_json::Value>,
            ) {
                $(
                    props.insert(
                        stringify!($field).into(),
                        $crate::decode::described(
                            <$ty as $crate::decode::Decode>::schema(defs),
                            concat!($($fdoc, "\n",)* ""),
                        ),
                    );
                )*
                $($( <$flatty as $crate::decode::Object>::field_schemas(defs, props); )*)?
            }

            fn required() -> &'static [&'static str] {
                &[$($(stringify!($req)),*)?]
            }
        }

        impl $crate::decode::Decode for $name {
            fn decode(v: &serde_json::Value, cx: &mut $crate::decode::Cx) -> Option<Self> {
                $crate::decode::decode_object(v, cx)
            }

            fn schema(defs: &mut $crate::decode::Defs) -> serde_json::Value {
                $crate::decode::object_schema::<Self>(defs, concat!($($sdoc, "\n",)* ""))
            }
        }
    };
    (@def $ty:ty) => { <$ty as Default>::default() };
    (@def $ty:ty, $def:expr) => { $def };
}

/// Declares a model type that is one of a few words.
///
/// ```ignore
/// keyword! {
///     /// What the type is.
///     pub enum Name {
///         /// What the word means.
///         First = "first" | "1st",
///         Second = "second",
///     }
/// }
/// ```
///
/// The first variant is the default. Words after `|` are other spellings.
#[macro_export]
macro_rules! keyword {
    (
        $(#[doc = $sdoc:literal])*
        pub enum $name:ident {
            $(
                $(#[doc = $vdoc:literal])*
                $variant:ident = $word:literal $(| $alias:literal)* ,
            )+
        }
    ) => {
        $(#[doc = $sdoc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $(
                $(#[doc = $vdoc])*
                $variant,
            )+
        }

        impl Default for $name {
            fn default() -> Self {
                $crate::keyword!(@first $($name::$variant),+)
            }
        }

        impl $name {
            /// The words accepted, without other spellings.
            pub const WORDS: &'static [&'static str] = &[$($word),+];

            /// The word for this value.
            pub fn word(self) -> &'static str {
                match self { $(Self::$variant => $word,)+ }
            }

            /// The value for a word, if it is one.
            pub fn from_word(s: &str) -> Option<Self> {
                let s = s.trim().to_ascii_lowercase().replace('-', "_");
                $(
                    if s == $word $(|| s == $alias)* {
                        return Some(Self::$variant);
                    }
                )+
                None
            }
        }

        impl $crate::decode::Decode for $name {
            fn decode(v: &serde_json::Value, cx: &mut $crate::decode::Cx) -> Option<Self> {
                let serde_json::Value::String(s) = v else {
                    cx.expected(&format!("one of: {}", Self::WORDS.join(", ")), v);
                    return None;
                };
                let found = Self::from_word(s);
                if found.is_none() {
                    cx.error(
                        format!(
                            "\"{}\" is not allowed here",
                            $crate::decode::shorten(s)
                        ),
                        $crate::decode::suggest(s, Self::WORDS),
                    );
                }
                found
            }

            fn schema(_: &mut $crate::decode::Defs) -> serde_json::Value {
                serde_json::json!({
                    "description": concat!($($sdoc, "\n",)* "").trim(),
                    "enum": [$($word),+]
                })
            }
        }
    };
    (@first $first:expr $(, $rest:expr)*) => { $first };
}

impl Decode for bool {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Bool(b) => Some(*b),
            _ => {
                cx.expected("true or false", v);
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "boolean" })
    }
}

impl Decode for String {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => {
                cx.expected("a string", v);
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "string" })
    }
}

impl Decode for f64 {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v.as_f64() {
            Some(f) if f.is_finite() => Some(f),
            _ => {
                cx.expected("a number", v);
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "number" })
    }
}

macro_rules! decode_int {
    ($($ty:ty),*) => {$(
        impl Decode for $ty {
            fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
                let n = v.as_i64().and_then(|n| <$ty>::try_from(n).ok());
                if n.is_none() {
                    cx.expected(
                        &format!("a whole number from {} to {}", <$ty>::MIN, <$ty>::MAX),
                        v,
                    );
                }
                n
            }

            fn schema(_: &mut Defs) -> Value {
                json!({ "type": "integer", "minimum": <$ty>::MIN, "maximum": <$ty>::MAX })
            }
        }
    )*};
}

decode_int!(u8, u16, u32, i32, i64);

impl<T: Decode> Decode for Option<T> {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Null => Some(None),
            _ => T::decode(v, cx).map(Some),
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        T::schema(defs)
    }

    fn item_schema(defs: &mut Defs) -> Value {
        json!({ "anyOf": [T::schema(defs), { "type": "null" }] })
    }
}

impl<T: Decode> Decode for Box<T> {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        T::decode(v, cx).map(Self::new)
    }

    fn schema(defs: &mut Defs) -> Value {
        T::schema(defs)
    }

    fn item_schema(defs: &mut Defs) -> Value {
        T::item_schema(defs)
    }
}

impl<T: Decode> Decode for Vec<T> {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Array(items) = v else {
            cx.expected("an array", v);
            return None;
        };
        let mut out = Vec::with_capacity(items.len().min(1024));
        for (i, item) in items.iter().enumerate() {
            if let Some(x) = cx.index(i, |cx| T::decode(item, cx)) {
                out.push(x);
            }
        }
        Some(out)
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "type": "array", "items": T::item_schema(defs) })
    }
}

impl<T: Decode> Decode for BTreeMap<String, T> {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Object(map) = v else {
            cx.expected("an object", v);
            return None;
        };
        let mut out = BTreeMap::new();
        for (k, item) in map {
            if let Some(x) = cx.key(k, |cx| T::decode(item, cx)) {
                out.insert(k.clone(), x);
            }
        }
        Some(out)
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "type": "object", "additionalProperties": T::schema(defs) })
    }
}

/// One value or an array of values.
#[derive(Debug, Clone, PartialEq)]
pub struct OneOrMany<T>(pub Vec<T>);

impl<T> Default for OneOrMany<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Decode> Decode for OneOrMany<T> {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Null => Some(Self(Vec::new())),
            Value::Array(_) => Vec::<T>::decode(v, cx).map(Self),
            _ => T::decode(v, cx).map(|x| Self(vec![x])),
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        let one = T::schema(defs);
        json!({ "anyOf": [one, { "type": "array", "items": one }] })
    }
}
