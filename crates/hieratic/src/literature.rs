//! Literature in a document: where works come from, citations, and the list.
//! The elements are those of Medu; [`crate::bib`] writes them in a style.

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use serde_json::{Map, Value, json};

use crate::bib::cite::{Citation, Entry, Item, Show, write_behind};
use crate::bib::csl::Style;
use crate::bib::render::Run;
use crate::bib::{STYLES, Work, csl, import, terms::Language};
use crate::decode::{Cx, Decode, Defs, shorten, suggest};
use crate::model::{Block, Content, Heading, Inl, Inline, Label, Note, Par, TextProps};
use crate::values::Size;
use crate::{keyword, object};

/// The most works one citation names.
const MAX_CITED: usize = 1000;

/// Where works that can be cited come from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// A file handed over, by name.
    File(String),
    /// Text in the notation of BibTeX.
    Text(String),
    /// A work described in the document.
    Work(Box<Work>),
}

/// The sources of a document.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sources {
    /// The sources in their order.
    pub all: Vec<Source>,
    /// Whether there is one, written without a list around it.
    pub single: bool,
}

impl Sources {
    fn read(&mut self, v: &Value, cx: &mut Cx) {
        match v {
            // A file handed over under such a name is meant before text.
            Value::String(s)
                if s.trim_start().starts_with(['@', '%']) && cx.pictures.files.get(s).is_none() =>
            {
                self.all.push(Source::Text(s.clone()));
            }
            Value::String(s) => self.all.push(Source::File(s.clone())),
            Value::Object(_) => {
                if cx.count_element()
                    && let Some(work) = Work::decode(v, cx)
                {
                    self.all.push(Source::Work(Box::new(work)));
                }
            }
            _ => cx.expected("the name of a file, a work or text in BibTeX", v),
        }
    }
}

impl Decode for Sources {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let mut out = Self::default();
        match v {
            Value::Array(items) if items.len() > import::MAX_WORKS => {
                cx.error(
                    format!("a document has at most {} works", import::MAX_WORKS),
                    None,
                );
                return None;
            }
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    cx.index(i, |cx| out.read(item, cx));
                }
            }
            v => {
                out.single = true;
                out.read(v, cx);
            }
        }
        Some(out)
    }

    fn schema(defs: &mut Defs) -> Value {
        let work = Work::schema(defs);
        let one = json!({ "anyOf": [
            { "type": "string", "description": "The name of a BibTeX or CSL-JSON file handed over, or text in BibTeX." },
            work
        ] });
        json!({ "anyOf": [one, { "type": "array", "items": one }] })
    }
}

object! {
    /// The list of the works that are cited, and where the works come from. A document has one.
    pub struct Bibliography {
        /// The works: names of BibTeX (.bib) or CSL-JSON files handed over, works as objects, or text in BibTeX.
        pub sources: Sources,
        /// How works are cited and listed: "numeric", "author-date", "alphanumeric", "notes", or the name of a CSL file handed over.
        pub citation_style: String = "numeric".to_owned(),
        /// The title above the list; by default "Bibliography" in the language of the document. An empty text leaves it out.
        pub title: Option<Inline>,
        /// The level of this title as a heading.
        pub level: u8 = 1,
        /// Whether works are listed that are not cited.
        pub all: bool,
        /// The space between entries.
        pub spacing: Option<Size>,
        /// A name by which the list can be referred to.
        pub label: Option<Label>,
    }
    flatten(props: TextProps)
    required(sources)
}

/// The list of works, and what was worked out for the document.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BibliographyBlock {
    /// What the document says.
    pub spec: Bibliography,
    /// The title as a heading, if there is one.
    pub title: Option<Block>,
}

keyword! {
    /// What a citation shows.
    pub enum CiteShow {
        /// What the style says.
        Normal = "normal",
        /// For use in a sentence: "Knuth (1984)".
        Prose = "prose",
        /// Only the names.
        Author = "author",
        /// Only the year.
        Year = "year",
        /// The entry of the list.
        Full = "full",
        /// Nothing; the work is only listed.
        None = "none",
    }
}

keyword! {
    /// What a place in a work is counted by.
    pub enum LocatorKind {
        /// Page.
        Page = "page",
        /// Chapter.
        Chapter = "chapter",
        /// Section.
        Section = "section",
        /// Paragraph.
        Paragraph = "paragraph",
        /// Part.
        Part = "part",
        /// Volume.
        Volume = "volume",
        /// Figure.
        Figure = "figure",
        /// Table.
        Table = "table",
        /// Line.
        Line = "line",
        /// Verse.
        Verse = "verse",
        /// Note.
        Note = "note",
        /// Book.
        Book = "book",
        /// Column.
        Column = "column",
        /// Folio.
        Folio = "folio",
        /// Issue.
        Issue = "issue",
        /// Opus.
        Opus = "opus",
        /// Appendix.
        Appendix = "appendix",
        /// Article.
        Article = "article",
        /// Supplement.
        Supplement = "supplement",
        /// Sub Verbo.
        SubVerbo = "sub_verbo" | "sub-verbo",
        /// Timestamp.
        Timestamp = "timestamp",
        /// Equation.
        Equation = "equation",
        /// Act.
        Act = "act",
        /// Scene.
        Scene = "scene",
        /// Rule.
        Rule = "rule",
        /// Canon.
        Canon = "canon",
        /// Title.
        Title = "title",
        /// Elocation.
        Elocation = "elocation",
    }
}

object! {
    /// A work in a citation.
    pub struct CiteItem {
        /// The key of the work.
        pub key: String,
        /// The place in the work, such as "12" or "12-14".
        pub locator: Option<String>,
        /// What the place is counted by: "page" by default, or "chapter", "section", "figure" and so on.
        pub locator_kind: LocatorKind,
        /// Text before it, such as "see".
        pub prefix: Option<String>,
        /// Text after it.
        pub suffix: Option<String>,
    }
    required(key)
}

/// The works of a citation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CiteItems(pub Vec<CiteItem>);

impl Decode for CiteItems {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let one = |v: &Value, cx: &mut Cx| {
            if !cx.count_element() {
                return None;
            }
            let item = match v {
                Value::String(s) => CiteItem {
                    key: s.clone(),
                    ..CiteItem::default()
                },
                Value::Object(_) => CiteItem::decode(v, cx)?,
                _ => {
                    cx.expected("the key of a work", v);
                    return None;
                }
            };
            let path = cx.pointer();
            cx.cited.push((path, item.key.trim().to_owned()));
            Some(CiteItem {
                key: item.key.trim().to_owned(),
                ..item
            })
        };
        let items: Vec<CiteItem> = match v {
            Value::Array(items) if items.len() > MAX_CITED => {
                cx.error(format!("a citation names at most {MAX_CITED} works"), None);
                return None;
            }
            Value::Array(items) => items
                .iter()
                .enumerate()
                .filter_map(|(i, v)| cx.index(i, |cx| one(v, cx)))
                .collect(),
            v => one(v, cx).into_iter().collect(),
        };
        Some(Self(items))
    }

    fn schema(defs: &mut Defs) -> Value {
        let item = CiteItem::schema(defs);
        json!({ "anyOf": [
            { "type": "string" }, item,
            { "type": "array", "items": { "anyOf": [{ "type": "string" }, item] } }
        ] })
    }
}

object! {
    /// Cites one or more works of the bibliography.
    pub struct Cite {
        /// The key of the work, or a list of keys. Instead of a key also an object with "key", "locator", "prefix" and "suffix".
        pub to: CiteItems,
        /// The place in the work, such as "12-14".
        pub locator: Option<String>,
        /// What the place is counted by: "page" by default, or "chapter", "section", "figure" and so on.
        pub locator_kind: LocatorKind,
        /// Text before the citation, such as "see".
        pub prefix: Option<String>,
        /// Text after the citation.
        pub suffix: Option<String>,
        /// What is shown: as the style says ("normal"), for use in a sentence ("prose": Knuth (1984)), only the "author" or the "year", the "full" entry, or "none" to only list the work.
        pub show: CiteShow,
    }
    flatten(props: TextProps)
    required(to)
}

/// A citation and its place among those of the document.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cited {
    /// What the document says.
    pub cite: Cite,
    /// Its place, from 0.
    pub serial: usize,
    /// Whether the text of the citation is meant, where the style would put
    /// it into a note: this is that note.
    pub inner: bool,
}

/// What happens in the text that counts for the numbers of notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A footnote begins, or an endnote if `true`.
    Note(bool),
    /// A citation, in the text or in the note that began last.
    Cite(usize, bool),
    /// A change of a file begins: what follows goes to its place.
    Change,
    /// So many footnotes and endnotes of the file stand in front.
    Notes([usize; 2]),
}

impl Cite {
    /// Whether a style for notes makes a note of it. Names, years and whole
    /// entries that are asked for are part of the sentence.
    fn makes_note(&self) -> bool {
        matches!(self.show, CiteShow::Normal | CiteShow::Prose)
    }

    /// Reads a citation.
    pub(crate) fn read(map: &Map<String, Value>, cx: &mut Cx) -> Option<Cited> {
        let before = cx.problem_count();
        let mut cite: Self = crate::decode::decode_map(map, cx, &["type"]);
        let extra = cite.locator.is_some() || cite.prefix.is_some() || cite.suffix.is_some();
        match &mut cite.to.0[..] {
            [one] if extra => {
                if cite.locator.is_some() {
                    one.locator.clone_from(&cite.locator);
                    one.locator_kind = cite.locator_kind;
                }
                one.prefix = cite.prefix.clone().or(one.prefix.take());
                one.suffix = cite.suffix.clone().or(one.suffix.take());
            }
            [_, _, ..] if extra => cx.error_hint(
                "\"locator\", \"prefix\" and \"suffix\" belong to one work",
                "write them into \"to\": [{\"key\": \"a\", \"locator\": \"12\"}, \"b\"]",
            ),
            [] if cx.problem_count() == before => {
                cx.key("to", |cx| cx.error("the citation names no work", None));
            }
            _ => {}
        }
        if !matches!(cite.show, CiteShow::Normal | CiteShow::Prose)
            && cite.to.0.iter().any(|i| i.locator.is_some())
        {
            cx.key("show", |cx| {
                cx.error_hint(
                    format!(
                        "a citation that shows \"{}\" does not show a place in the work",
                        cite.show.word()
                    ),
                    "remove \"locator\", or write the place into \"suffix\"",
                );
            });
        }
        for item in &cite.to.0 {
            for (key, text) in [
                ("locator", &item.locator),
                ("prefix", &item.prefix),
                ("suffix", &item.suffix),
            ] {
                if text
                    .as_deref()
                    .is_some_and(|t| t.chars().count() > 1000 || t.chars().any(char::is_control))
                {
                    cx.key(key, |cx| {
                        cx.error("this is one line of at most 1000 characters", None);
                    });
                }
            }
        }
        if cx.problem_count() > before {
            return None;
        }
        let serial = cx.cites.len();
        cx.cites.push(cite.clone());
        cx.cite_shapes
            .extend((cx.in_shape && cite.makes_note()).then(|| cx.pointer()));
        cx.note_events.push(Event::Cite(serial, cx.in_note));
        Some(Cited {
            cite,
            serial,
            inner: false,
        })
    }
}

/// Everything that was worked out about the literature of a document.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Literature {
    /// The citations by their place: the citation, and the names before it
    /// if a style for footnotes is used in a sentence.
    pub cites: Vec<(Vec<Run>, Option<Vec<Run>>)>,
    /// The notes of a style that puts citations into footnotes.
    pub notes: BTreeMap<usize, Note>,
    /// The list, in its order.
    pub entries: Vec<Entry>,
    /// Whether lines after the first are indented.
    pub hanging: bool,
    /// The space between the entries in lines, if the style says it.
    pub entry_spacing: Option<f64>,
    /// How far apart the lines of an entry stand, if the style says it.
    pub line_spacing: Option<f64>,
    /// The works.
    pub works: Vec<Work>,
    /// Whether the style puts citations into notes.
    pub in_notes: bool,
}

/// What the list is called, by language.
fn word_for_sources(lang: &str) -> &'static str {
    match lang.get(..2).unwrap_or("en").to_ascii_lowercase().as_str() {
        "de" => "Literaturverzeichnis",
        "fr" => "Bibliographie",
        "es" => "Bibliografía",
        "it" | "pt" | "pl" => "Bibliografia",
        "nl" | "da" => "Bibliografie",
        "sv" => "Litteraturförteckning",
        _ => "Bibliography",
    }
}

/// The citation style a document names.
fn style_of(name: &str, cx: &mut Cx) -> Option<Style> {
    let mut asked = None;
    let parsed = match STYLES.iter().find(|(n, _)| *n == name.replace('_', "-")) {
        Some((_, source)) => csl::parse(source),
        None => match cx.pictures.files.get(name) {
            Some(data) => match std::str::from_utf8(data) {
                Ok(text) => {
                    let text = text.trim_start_matches('\u{feff}');
                    match csl::parent(text) {
                        // A style that is the same as another one.
                        Some((parent, lang)) => match style_file(&parent, cx) {
                            Some(text) => {
                                asked = lang;
                                csl::parse(text.trim_start_matches('\u{feff}'))
                            }
                            None => csl::parse(text),
                        },
                        None => csl::parse(text),
                    }
                }
                Err(_) => Err("the file is not text in UTF-8".into()),
            },
            None => {
                let names: Vec<&str> = STYLES.iter().map(|(n, _)| *n).collect();
                cx.error(
                    format!("there is no citation style \"{}\"", shorten(name)),
                    suggest(name, &names).map(|h| {
                        format!("{h}; or hand over a file in the Citation Style Language")
                    }),
                );
                return None;
            }
        },
    };
    let mut style = parsed.map_err(|e| cx.error(e, None)).ok()?;
    if asked.is_some() {
        style.default_lang = asked;
    }
    Some(style)
}

/// The file of a style that was handed over as well, by the name the public
/// styles have.
fn style_file(name: &str, cx: &Cx) -> Option<String> {
    let files = &cx.pictures.files;
    let found = files.names().find(|file| {
        let file = file.rsplit(['/', '\\']).next().unwrap_or(file);
        file.strip_suffix(".csl").unwrap_or(file) == name
    })?;
    let data = files.get(found)?;
    std::str::from_utf8(data).ok().map(str::to_owned)
}

impl Bibliography {
    /// Reads the works, and writes the citations and the list. Problems are
    /// reported at `path`, where this stands.
    pub(crate) fn settle(
        block: &mut BibliographyBlock,
        path: &str,
        lang: Option<&str>,
        starts: [u32; 2],
        cx: &mut Cx,
    ) -> Option<Literature> {
        let before = cx.problem_count();
        let spec = &block.spec;
        let until = cx.deadline();
        let mut found = None;
        let name = spec.citation_style.clone();
        cx.at(&format!("{path}/citation_style"), |cx| {
            found = style_of(&name, cx);
        });
        let style = found?;
        let code = lang
            .map(str::to_owned)
            .or_else(|| style.default_lang.clone())
            .unwrap_or_else(|| "en".into());
        let (lang, region) = match code.split_once(['-', '_']) {
            Some((l, r)) => (
                l.to_owned(),
                Some(r.rsplit('-').next().unwrap_or(r).to_owned()),
            ),
            None => (code.clone(), None),
        };
        let mut works: Vec<Work> = Vec::new();
        let mut keys: HashMap<String, usize> = HashMap::new();
        cx.at(&format!("{path}/sources"), |cx| {
            read_works(
                &spec.sources,
                lang.starts_with("de"),
                &mut works,
                &mut keys,
                until,
                cx,
            );
        });
        if cx.problem_count() > before {
            return None;
        }
        // Every citation names a work that is there.
        for (path, key) in std::mem::take(&mut cx.cited) {
            if !keys.contains_key(&key) {
                // Hints are worked out only for problems that are shown.
                let hint = if cx.full() {
                    None
                } else {
                    let names = works.iter().take(2000).map(|w| w.key.as_str());
                    crate::decode::closest(&key, names)
                        .map(|n| format!("did you mean \"{n}\"?"))
                        .or_else(|| {
                            Some("add the work to the \"sources\" of the bibliography".into())
                        })
                };
                cx.error_at(
                    path,
                    format!("no source has the key \"{}\"", shorten(&key)),
                    hint,
                );
            }
        }
        if style.notes {
            for path in std::mem::take(&mut cx.cite_shapes) {
                cx.error_at(
                    path,
                    "this citation style writes notes, and a note cannot stand in the text of a shape",
                    Some("move the citation into the text of the document".into()),
                );
            }
        }
        if cx.problem_count() > before {
            return None;
        }
        // The numbers of the notes the citations stand in.
        let cites = std::mem::take(&mut cx.cites);
        let mut note_of = vec![None; cites.len()];
        let mut inside = vec![false; cites.len()];
        let mut at_end = vec![false; cites.len()];
        // The number of the last footnote, and of the last endnote.
        let mut counts = starts.map(|s| (s as usize).saturating_sub(1));
        let mut end = false;
        // Those of a file that is changed.
        let mut file = [0usize; 2];
        // The order of the citations in the text. They may have been read
        // in another one.
        let mut order = Vec::with_capacity(cites.len());
        for event in std::mem::take(&mut cx.note_events) {
            match event {
                Event::Note(is_end) => {
                    end = is_end;
                    counts[usize::from(end)] += 1;
                }
                Event::Change => {}
                Event::Notes(of_file) => {
                    for ((count, more), known) in counts.iter_mut().zip(of_file).zip(&mut file) {
                        *count += more.saturating_sub(*known);
                        *known = more;
                    }
                }
                Event::Cite(i, in_note) => {
                    let Some(cite) = cites.get(i) else { continue };
                    order.push(i);
                    inside[i] = in_note;
                    if in_note {
                        at_end[i] = end;
                        note_of[i] = Some(counts[usize::from(end)]);
                    } else if style.notes && cite.makes_note() {
                        counts[0] += 1;
                        note_of[i] = Some(counts[0]);
                    }
                }
            }
        }
        let mut list: Vec<Citation> = Vec::with_capacity(cites.len());
        let mut owners = Vec::with_capacity(cites.len());
        for i in order {
            let cite = &cites[i];
            let items: Vec<Item> = cite
                .to
                .0
                .iter()
                .filter_map(|to| {
                    Some(Item {
                        work: *keys.get(&to.key)?,
                        locator: to
                            .locator
                            .clone()
                            .map(|l| (to.locator_kind.word().replace('_', "-"), l)),
                        prefix: to.prefix.clone().unwrap_or_default(),
                        suffix: to.suffix.clone().unwrap_or_default(),
                    })
                })
                .collect();
            let show = match cite.show {
                CiteShow::Normal => Show::Normal,
                CiteShow::Prose => Show::Prose,
                CiteShow::Author => Show::Author,
                CiteShow::Year => Show::Year,
                CiteShow::Full => Show::Full,
                CiteShow::None => Show::Nothing,
            };
            let mut add = |show, names| {
                let mut items = items.clone();
                // What stands around the names belongs to the note.
                if names {
                    for item in &mut items {
                        item.prefix.clear();
                        item.suffix.clear();
                    }
                }
                list.push(Citation {
                    items,
                    note: note_of[i],
                    at_end: at_end[i],
                    show,
                });
                owners.push((i, names));
            };
            if style.notes && show == Show::Prose {
                add(Show::Normal, false);
                add(Show::Author, true);
            } else {
                add(show, false);
            }
        }
        let words = Language::new(&style, &lang, region.as_deref());
        let written = match write_behind(
            cx.works_before,
            &style,
            &words,
            &works,
            &list,
            spec.all,
            until,
        ) {
            Ok(written) => written,
            Err(e) => {
                cx.error_at(path.to_owned(), e, None);
                return None;
            }
        };
        let mut out = Literature {
            cites: vec![Default::default(); cites.len()],
            entries: written.entries,
            hanging: style.hanging,
            entry_spacing: style.entry_spacing,
            line_spacing: style.line_spacing,
            works,
            in_notes: style.notes,
            ..Literature::default()
        };
        for (runs, (i, names)) in written.citations.into_iter().zip(owners) {
            if names {
                out.cites[i].1 = Some(runs);
            } else {
                out.cites[i].0 = runs;
            }
        }
        if style.notes {
            for (i, cite) in cites.into_iter().enumerate() {
                if cite.makes_note() && !inside[i] {
                    out.notes.insert(
                        i,
                        Note {
                            content: Content(vec![Block::Par(Par {
                                text: Inline(vec![Inl::Cite(Box::new(Cited {
                                    cite,
                                    serial: i,
                                    inner: true,
                                }))]),
                                ..Par::default()
                            })]),
                            ..Note::default()
                        },
                    );
                }
            }
        }
        // The title is a heading like others, and a label leads to it.
        let title = spec
            .title
            .clone()
            .unwrap_or_else(|| Inline(vec![Inl::Text(word_for_sources(&lang).to_owned())]));
        block.title = (!title.plain().trim().is_empty()).then(|| {
            Block::Heading(Heading {
                text: title,
                level: spec.level,
                numbered: false,
                label: spec.label.clone(),
                ..Heading::default()
            })
        });
        if block.title.is_none() && spec.label.is_some() {
            cx.error_at(
                format!("{path}/label"),
                "a list of works without a title cannot be referred to",
                Some("give it a \"title\", or remove the \"label\"".into()),
            );
            return None;
        }
        Some(out)
    }
}

/// Reads the works of all sources.
fn read_works(
    sources: &Sources,
    german: bool,
    works: &mut Vec<Work>,
    keys: &mut HashMap<String, usize>,
    until: Option<Instant>,
    cx: &mut Cx,
) {
    let mut budget = import::Budget::new(until);
    // Reports a problem at one of the sources.
    let single = sources.single;
    let at = |cx: &mut Cx, i: usize, f: &mut dyn FnMut(&mut Cx)| {
        if single {
            f(cx);
        } else {
            cx.index(i, |cx| f(cx));
        }
    };
    for (i, source) in sources.all.iter().enumerate() {
        if until.is_some_and(|u| Instant::now() > u) {
            cx.error("reading the literature takes too long", None);
            return;
        }
        // What cannot be read in a file is left out, as programs that
        // manage literature do.
        let mut left_out = Vec::new();
        let found = match source {
            Source::Work(work) => Ok(vec![(**work).clone()]),
            Source::Text(text) => match import::bibtex(text, german, &mut left_out, &mut budget) {
                Ok(found) if found.is_empty() => Err(
                    "this text holds no entry of BibTeX, and no file of this name was handed over"
                        .into(),
                ),
                found => found,
            },
            Source::File(name) => match cx.pictures.files.get(name) {
                Some(data) => import::file(&data.clone(), german, &mut left_out, &mut budget),
                None => {
                    at(cx, i, &mut |cx| {
                        cx.error_hint(
                            format!("no file named \"{}\" was handed over", shorten(name)),
                            "hand it over under this name: --file on the command line, Files in the library",
                        );
                    });
                    continue;
                }
            },
        };
        for text in left_out {
            at(cx, i, &mut |cx| cx.warn(text.clone(), None));
        }
        match found {
            Ok(found) => {
                for work in found {
                    if keys.contains_key(&work.key) {
                        at(cx, i, &mut |cx| {
                            cx.error(
                                format!(
                                    "the key \"{}\" is there for more than one work",
                                    shorten(&work.key)
                                ),
                                Some("give each work a key of its own".into()),
                            );
                        });
                        continue;
                    }
                    keys.insert(work.key.clone(), works.len());
                    works.push(work);
                }
            }
            Err(e) => at(cx, i, &mut |cx| cx.error(e.clone(), None)),
        }
        if works.len() > import::MAX_WORKS {
            cx.error(
                format!("a document has at most {} works", import::MAX_WORKS),
                None,
            );
            return;
        }
    }
}
