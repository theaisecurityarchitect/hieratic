//! Writes citations, the list of works, and the works themselves in the
//! form Word keeps them in, so that more can be cited there.

use super::{BlockCx, Body};
use crate::bib::csl::Display;
use crate::bib::render::Run;
use crate::bib::{Person, Work};
use crate::docx::Rels;
use crate::docx::props::RunExtra;
use crate::literature::{BibliographyBlock, CiteShow, Cited};
use crate::model::{Block, Inl, ParProps, Script, TextProps, link_address};
use crate::values::LineSpacing;
use crate::xml::Xml;

/// The namespace of the works.
const B: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";

/// The bookmark at the entry of a work.
fn entry_mark(work: usize) -> String {
    format!("_Bib{:06}", work + 1)
}

/// Gives the part of an address that stands in front of its link to the link,
/// as in "https://doi.org/" and the number after it.
fn whole_links(runs: &[Run]) -> Vec<Run> {
    let mut out: Vec<Run> = runs.to_vec();
    for i in 1..out.len() {
        let (before, rest) = out.split_at_mut(i);
        let (Some(last), Some(run)) = (before.last_mut(), rest.first_mut()) else {
            continue;
        };
        if last.look.link.is_none()
            && last.display == run.display
            && let Some(front) = run
                .look
                .link
                .as_deref()
                .and_then(|l| l.strip_suffix(run.text.as_str()))
            && !front.is_empty()
            && let Some(kept) = last.text.strip_suffix(front)
        {
            run.text.insert_str(0, front);
            last.text = kept.to_owned();
        }
    }
    out.retain(|r| !r.text.is_empty());
    out
}

/// Whether a text is still what a formula says.
fn same_words(words: &str, text: &str) -> bool {
    words.chars().filter(|c| !c.is_control()).eq(text.chars())
}

impl Body<'_> {
    /// Whether a citation is written as the mark of a note.
    pub(super) fn is_note(&self, item: &Inl) -> bool {
        matches!(item, Inl::Cite(c) if !c.inner
            && c.cite.show == CiteShow::Normal
            && self.doc.derived.literature.as_ref()
                .is_some_and(|l| l.notes.contains_key(&c.serial)))
    }

    /// Writes a citation.
    pub(super) fn cite(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        c: &Cited,
        base: &TextProps,
        style: Option<&str>,
        next: Option<&Inl>,
    ) {
        let doc = self.doc;
        let Some(literature) = &doc.derived.literature else {
            return;
        };
        let Some((runs, names)) = literature.cites.get(c.serial) else {
            return;
        };
        let props = base.merged(&c.cite.props);
        if c.cite.show == CiteShow::None {
            return;
        }
        if let Some(note) = literature.notes.get(&c.serial).filter(|_| !c.inner) {
            if let Some(names) = names {
                self.runs(x, rels, names, &props, style);
            }
            self.note(x, note, "footnote", &props);
            return;
        }
        // A note in a style for notes ends with a full stop; in the middle
        // of a note the text has its own.
        let mut shorter = None;
        if literature.in_notes
            && let Some(next) = next
            && goes_on(next)
            && let Some(cut) = runs.last().and_then(|r| r.text.strip_suffix('.'))
        {
            let mut runs = runs.clone();
            if let Some(last) = runs.last_mut() {
                last.text = cut.to_owned();
            }
            shorter = Some(runs);
        }
        self.runs(x, rels, shorter.as_ref().unwrap_or(runs), &props, style);
    }

    /// Writes what the citation style made, with links to the entries of the
    /// list and to the web.
    fn runs(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        runs: &[Run],
        base: &TextProps,
        style: Option<&str>,
    ) {
        let theme = &self.doc.theme;
        let mut part: Option<(u32, Display)> = None;
        let runs = whole_links(runs);
        for (i, run) in runs.iter().enumerate() {
            if run.display != part {
                let apart = |d: Option<(u32, Display)>| {
                    matches!(d, Some((_, Display::Block | Display::Indent)))
                };
                if i > 0 && (apart(part) || apart(run.display)) {
                    x.open("w:r", &[]).empty("w:br", &[]).close("w:r");
                } else if i > 0 && matches!(run.display, Some((_, Display::RightInline))) {
                    super::run_text(x, " ", base, RunExtra::default(), theme);
                }
                if matches!(run.display, Some((_, Display::Indent))) {
                    super::run_text(x, "\u{2003}\u{2003}", base, RunExtra::default(), theme);
                }
                part = run.display;
            }
            let look = &run.look;
            let mut props = base.clone();
            if look.is_italic() {
                props.italic = Some(!base.italic.unwrap_or(false));
            }
            props.bold = look.bold.or(props.bold);
            props.smallcaps = look.small_caps.or(props.smallcaps);
            if look.underline == Some(true) {
                props.underline = Some(crate::finer::Underline::plain(true));
            }
            match look.raise {
                Some(r) if r > 0 => props.script = Some(Script::Super),
                Some(r) if r < 0 => props.script = Some(Script::Sub),
                _ => {}
            }
            // An address from outside is checked like one of the document.
            let web = look.link.as_deref().and_then(|l| link_address(l).ok());
            let to = match (&web, run.work) {
                _ if self.in_link => None,
                (Some(url), _) => Some(("r:id", rels.add(crate::docx::rel::HYPERLINK, url, true))),
                (None, Some(work)) if self.lists_works => Some(("w:anchor", entry_mark(work))),
                _ => None,
            };
            if let Some((key, to)) = &to {
                x.open("w:hyperlink", &[(key, to), ("w:history", "1")]);
            }
            let extra = RunExtra {
                style: if web.is_some() && to.is_some() {
                    Some("Hyperlink")
                } else {
                    style
                },
                no_proof: web.is_some(),
                ..RunExtra::default()
            };
            let formula = look.math.as_ref().and_then(|tex| {
                // Changed by the style it is no formula any more.
                crate::math::parse(tex)
                    .ok()
                    .filter(|f| same_words(&f.words, &run.text))
            });
            match formula {
                Some(f) => {
                    super::Formulas::new(x, &props, None, false, theme).write(&f.body);
                }
                None => super::run_text(x, &run.text, &props, extra, theme),
            }
            if to.is_some() {
                x.close("w:hyperlink");
            }
        }
    }

    /// Writes the list of works.
    pub(super) fn bibliography(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        b: &BibliographyBlock,
        cx: &BlockCx,
    ) {
        let doc = self.doc;
        let Some(literature) = &doc.derived.literature else {
            return;
        };
        if let Some(Block::Heading(h)) = &b.title {
            self.heading(x, rels, h, cx, None);
        }
        let props = cx.text.merged(&b.spec.props);
        // The column of the numbers is as wide as the widest of them.
        let digits = literature
            .entries
            .iter()
            .map(|e| {
                e.first
                    .iter()
                    .map(|r| r.text.chars().count())
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        let hang = if digits > 0 {
            (digits as f64 * 5.8 + 7.0).clamp(20.0, 120.0)
        } else if literature.hanging {
            24.0
        } else {
            0.0
        };
        let par = ParProps {
            indent: cx.style.is_none().then_some(crate::values::Length::ZERO),
            hanging_indent: (hang > 0.0)
                .then(|| crate::values::Size(crate::values::Length::pt(hang))),
            below: b.spec.spacing.or_else(|| {
                let template = doc.template().and_then(|t| t.styles.as_ref());
                let size = props.size.map(|s| s.0.0);
                let size = size.or_else(|| self.styles.letters("Bibliography", template).0);
                let line = size.unwrap_or(11.0) * 1.2;
                literature
                    .entry_spacing
                    .map(|lines| crate::values::Size(crate::values::Length::pt(lines * line)))
            }),
            line_spacing: literature.line_spacing.map(LineSpacing::Multiple),
            ..ParProps::default()
        };
        for entry in &literature.entries {
            if self.tick(x) {
                return;
            }
            self.open_par(x, Some("Bibliography"), &props, &par, cx, None, None);
            let id = self.bookmark_start(x, &entry_mark(entry.work));
            // An entry is not a link to itself.
            let links = std::mem::replace(&mut self.lists_works, false);
            if !entry.first.is_empty() {
                self.runs(x, rels, &entry.first, &props, None);
                x.open("w:r", &[]).empty("w:tab", &[]).close("w:r");
            }
            self.runs(x, rels, &entry.runs, &props, None);
            self.lists_works = links;
            Self::bookmark_end(x, id);
            x.close("w:p");
        }
    }
}

/// What a citation shows in the line it stands in, as plain text.
pub(super) fn words(doc: &crate::model::Document, c: &Cited, out: &mut String) {
    let Some(literature) = &doc.derived.literature else {
        return;
    };
    let Some((runs, names)) = literature.cites.get(c.serial) else {
        return;
    };
    let shown = if c.cite.show == CiteShow::None {
        return;
    } else if literature.notes.contains_key(&c.serial) {
        names.as_deref().unwrap_or_default()
    } else {
        runs
    };
    for run in shown {
        out.push_str(&run.text);
    }
}

/// The works as Word keeps them: the part, and the one that names it.
pub fn sources(works: &[Work]) -> (String, String) {
    let mut x = Xml::new();
    x.open(
        "b:Sources",
        &[
            ("xmlns:b", B),
            ("xmlns", B),
            ("SelectedStyle", "\\APASixthEditionOfficeOnline.xsl"),
            ("StyleName", "APA"),
            ("Version", "6"),
        ],
    );
    for (i, work) in works.iter().enumerate() {
        source(&mut x, work, i + 1);
    }
    x.close("b:Sources");
    let mut props = Xml::new();
    props.open(
        "ds:datastoreItem",
        &[
            ("ds:itemID", "{8A5D0C5E-3B7F-4C1B-9E57-6F0A2D4B7C11}"),
            (
                "xmlns:ds",
                "http://schemas.openxmlformats.org/officeDocument/2006/customXml",
            ),
        ],
    );
    props.open("ds:schemaRefs", &[]);
    props.empty("ds:schemaRef", &[("ds:uri", B)]);
    props.close("ds:schemaRefs").close("ds:datastoreItem");
    (x.finish(), props.finish())
}

fn source(x: &mut Xml, work: &Work, order: usize) {
    let kind = match work.kind {
        "book" | "classic" | "collection" => "Book",
        "chapter" | "entry" | "entry-dictionary" | "entry-encyclopedia" => "BookSection",
        "article-journal" | "article" | "review" => "JournalArticle",
        "article-magazine" | "article-newspaper" => "ArticleInAPeriodical",
        "paper-conference" => "ConferenceProceedings",
        "report" | "thesis" | "standard" => "Report",
        "webpage" | "post" | "post-weblog" => "InternetSite",
        "patent" => "Patent",
        "motion_picture" | "broadcast" => "Film",
        "interview" => "Interview",
        "legal_case" => "Case",
        _ => "Misc",
    };
    let leaf = |x: &mut Xml, name: &str, text: Option<String>| {
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            x.leaf(&format!("b:{name}"), &[], &t);
        }
    };
    let text = |name: &str| work.text(name).map(crate::bib::text::bare);
    x.open("b:Source", &[]);
    leaf(x, "Tag", Some(work.key.clone()));
    leaf(x, "SourceType", Some(kind.to_owned()));
    let people = |x: &mut Xml, role: &str, list: &[Person]| {
        if list.is_empty() {
            return;
        }
        x.open(&format!("b:{role}"), &[]);
        // A group has no given name.
        if let [one] = list
            && one.given.is_empty()
            && role != "Editor"
        {
            x.leaf("b:Corporate", &[], &crate::bib::text::bare(&one.family));
        } else {
            x.open("b:NameList", &[]);
            for p in list {
                x.open("b:Person", &[]);
                let last = [&p.dropping, &p.particle, &p.family, &p.suffix]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .map(|s| crate::bib::text::bare(s))
                    .collect::<Vec<_>>()
                    .join(" ");
                x.leaf("b:Last", &[], &last);
                if !p.given.is_empty() {
                    x.leaf("b:First", &[], &crate::bib::text::bare(&p.given));
                }
                x.close("b:Person");
            }
            x.close("b:NameList");
        }
        x.close(&format!("b:{role}"));
    };
    let names = |name: &str| work.names.get(name).map_or(&[][..], Vec::as_slice);
    if !names("author").is_empty() || !names("editor").is_empty() {
        x.open("b:Author", &[]);
        people(x, "Author", names("author"));
        people(x, "Editor", names("editor"));
        x.close("b:Author");
    }
    leaf(x, "Title", text("title"));
    if let Some(date) = work.dates.get("issued") {
        let day = date.from;
        leaf(
            x,
            "Year",
            // Word takes a year for a number after Christ.
            date.words
                .clone()
                .or_else(|| (day.year > 0).then(|| day.year.to_string())),
        );
        if date.words.is_none() && (1..=12).contains(&day.month) {
            leaf(x, "Month", Some(day.month.to_string()));
            if day.day > 0 {
                leaf(x, "Day", Some(day.day.to_string()));
            }
        }
    }
    if let Some(date) = work.dates.get("accessed").filter(|d| d.words.is_none()) {
        let year = date.from.year;
        leaf(x, "YearAccessed", (year > 0).then(|| year.to_string()));
        if (1..=12).contains(&date.from.month) {
            leaf(x, "MonthAccessed", Some(date.from.month.to_string()));
            if date.from.day > 0 {
                leaf(x, "DayAccessed", Some(date.from.day.to_string()));
            }
        }
    }
    let container = match kind {
        "JournalArticle" => "JournalName",
        "ArticleInAPeriodical" => "PeriodicalTitle",
        "ConferenceProceedings" => "ConferenceName",
        "InternetSite" => "InternetSiteTitle",
        _ => "BookTitle",
    };
    leaf(x, container, text("container-title"));
    for (name, variable) in [
        ("City", "publisher-place"),
        ("Publisher", "publisher"),
        ("Volume", "volume"),
        ("Issue", "issue"),
        ("Pages", "page"),
        ("Edition", "edition"),
        ("URL", "URL"),
        ("DOI", "DOI"),
    ] {
        let text = text(variable).filter(|t| {
            // An address is one a link could have.
            name != "URL" || link_address(t).is_ok()
        });
        leaf(x, name, text);
    }
    leaf(x, "StandardNumber", text("ISBN").or_else(|| text("ISSN")));
    leaf(x, "RefOrder", Some(order.to_string()));
    x.close("b:Source");
}

/// Whether a sentence goes on with this: with a small letter or a sign
/// that does not begin one.
fn goes_on(next: &Inl) -> bool {
    let text = crate::model::Inline(vec![next.clone()]).plain();
    text.trim_start()
        .chars()
        .next()
        .is_some_and(|c| c.is_lowercase() || ".,;:)]!?–—".contains(c))
}
