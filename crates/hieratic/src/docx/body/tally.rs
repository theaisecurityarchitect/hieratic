//! Counters, the marks that headers look for, and the fields that find them.

use super::{Body, Chapters, Number, Sequence, field, rpr, run_text};
use crate::docx::props::RunExtra;
use crate::model::{Block, Inl, TextProps};
use crate::tally::{Counter, Mark, OFF, ON, Role, Running, RunningPick};
use crate::xml::Xml;

/// How a sequence goes on.
pub(super) enum Step {
    On(u32),
    To(u32),
    Stay,
}

impl Step {
    pub fn count(&self, of: &mut Sequence) -> bool {
        match self {
            Self::On(n) => of.count = of.count.saturating_add(*n),
            Self::To(n) => of.count = *n,
            Self::Stay => return false,
        }
        true
    }
}

/// What is known about a counter before it is written.
#[derive(Debug, Clone)]
pub(super) struct Counted {
    /// The text before the numbers.
    before: String,
    /// The number of each level, and the text behind it.
    parts: Vec<(Number, String)>,
    /// All of it as it is shown.
    pub shown: String,
    /// The bookmark of the counter whose number is the last.
    pub last: Option<String>,
}

/// The sequence of a level of a counter.
fn sequence(c: &Counter, level: u8, lang: Option<&str>) -> String {
    let name = crate::model::sequence_name(&c.name, lang);
    match level {
        1 => name,
        _ => format!("{name}_{level}"),
    }
}

impl Chapters {
    /// Counts a counter.
    pub(super) fn tally(&mut self, c: &Counter, lang: Option<&str>) -> Option<Counted> {
        let pattern = c.pattern()?;
        let within = c.within.map_or(0, |w| w.0);
        let mut parts = Vec::new();
        for level in 1..=c.level {
            let i = usize::from(level) - 1;
            let step = match (level == c.level && !c.total, c.set, c.step) {
                (true, Some(n), _) => Step::To(n),
                (true, None, n) if n > 0 => Step::On(n),
                _ => Step::Stay,
            };
            let seq = sequence(c, level, lang);
            // The chapter stands before the first number.
            let mut number = self.step(&seq, pattern.counter(i), within, &step);
            number.chapter = number.chapter.filter(|_| level == 1);
            let after = if level == c.level {
                pattern.around().1
            } else {
                pattern.piece(i + 1).0
            };
            parts.push((number, after.to_owned()));
        }
        if c.counts() {
            for level in c.level + 1..=crate::tally::LEVELS {
                if let Some(deeper) = self.sequences.get_mut(&sequence(c, level, lang)) {
                    deeper.count = 0;
                }
            }
        }
        let before = pattern.around().0.to_owned();
        let mut shown = before.clone();
        for (number, after) in &parts {
            shown.push_str(&number.whole());
            shown.push_str(after);
        }
        Some(Counted {
            before,
            parts,
            shown,
            last: None,
        })
    }
}

/// The looks of a run that nobody sees: the letters are clear, and as small as
/// Word allows. (Text that is hidden is not found by the fields.)
const UNSEEN: &str = "<w:noProof/><w:w w:val=\"1\"/><w:sz w:val=\"2\"/><w:szCs w:val=\"2\"/>\
<w14:textFill><w14:noFill/></w14:textFill>";

/// Writes a run that nobody sees.
fn unseen(x: &mut Xml, style: Option<&str>, text: &str) {
    x.open("w:r", &[]).open("w:rPr", &[]);
    if let Some(style) = style {
        x.val("w:rStyle", style);
    }
    x.raw(UNSEEN).close("w:rPr");
    x.leaf("w:t", &[("xml:space", "preserve")], text);
    x.close("w:r");
}

/// Writes a field that shows nothing. Other programs show its number all the
/// same, so its runs are not to be seen either.
pub(super) fn unseen_field(x: &mut Xml, code: &str) {
    for (tag, attr, text) in [
        ("w:fldChar", "begin", None),
        ("w:instrText", "", Some(format!(" {code} "))),
        ("w:fldChar", "end", None),
    ] {
        x.open("w:r", &[]).open("w:rPr", &[]);
        x.raw(UNSEEN).close("w:rPr");
        match text {
            Some(text) => {
                x.leaf(tag, &[("xml:space", "preserve")], &text);
            }
            None => {
                x.empty(tag, &[("w:fldCharType", attr)]);
            }
        }
        x.close("w:r");
    }
}

impl Body<'_> {
    /// Writes a counter.
    pub(super) fn counter(&mut self, x: &mut Xml, c: &Counter, base: &TextProps, extra: RunExtra) {
        let Some(counted) = self.counters.get(&std::ptr::from_ref(c)).cloned() else {
            return;
        };
        let props = base.merged(&c.props);
        let theme = &self.doc.theme;
        if c.total {
            match &counted.last {
                Some(mark) => {
                    let code = format!("REF {mark} \\h");
                    field(x, &code, &counted.shown, true, &props, extra, theme);
                }
                None => run_text(x, &counted.shown, &props, extra, theme),
            }
            return;
        }
        let mark = c.label.as_ref().and_then(|l| self.bookmarks.get(&l.0));
        let last = self.last_counters.get(&std::ptr::from_ref(c));
        let marks: Vec<String> = mark.into_iter().chain(last).cloned().collect();
        let ids: Vec<u32> = marks.iter().map(|m| self.bookmark_start(x, m)).collect();
        if c.hidden {
            self.hidden_count(x, &counted);
        } else {
            run_text(x, &counted.before, &props, extra, theme);
            for (number, after) in &counted.parts {
                self.counted(x, number, true, &props, extra);
                run_text(x, after, &props, extra, theme);
            }
        }
        for id in ids.into_iter().rev() {
            Self::bookmark_end(x, id);
        }
    }

    /// Counts on without showing anything.
    fn hidden_count(&self, x: &mut Xml, counted: &Counted) {
        let Some((number, _)) = counted.parts.last().filter(|(n, _)| !n.repeats) else {
            return;
        };
        let silent = Number {
            switch: None,
            chapter: None,
            shown: String::new(),
            ..number.clone()
        };
        let none = TextProps::default();
        self.counted(x, &silent, true, &none, RunExtra::default());
    }

    /// Writes a text that headers look for.
    pub(super) fn remembered(&mut self, x: &mut Xml, m: &Mark) {
        let mut inside = Vec::new();
        crate::tally::counters(&m.text.0, &mut inside);
        for c in inside.into_iter().filter(|c| c.counts()) {
            if let Some(counted) = self.counters.get(&std::ptr::from_ref(c)).cloned() {
                self.hidden_count(x, &counted);
            }
        }
        let text = m.text.plain_with(&|aside, out| {
            if let crate::model::Aside::Counter(c) = aside
                && let Some(counted) = self.counters.get(&std::ptr::from_ref(c))
            {
                out.push_str(&counted.shown);
            }
        });
        let text: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let before = self.marked_texts.insert(m.name.clone(), text.clone());
        let style = |role: Role| self.styles.id(&role.style(&m.name)).to_owned();
        let (here, past, on) = (style(Role::Text), style(Role::Before), style(Role::On));
        unseen(x, Some(&on), if before.is_some() { ON } else { OFF });
        // Word finds nothing in an empty run.
        unseen(x, Some(&past), before.as_deref().unwrap_or(" "));
        unseen(x, Some(&here), &text);
        unseen(x, Some(&past), &text);
        unseen(x, Some(&on), ON);
        // Runs of one style that follow each other are one text to Word.
        unseen(x, None, "\u{200b}");
    }

    /// Writes the field that finds the text of a mark.
    pub(super) fn running(&mut self, x: &mut Xml, r: &Running, base: &TextProps, extra: RunExtra) {
        let props = base.merged(&r.props);
        let find = |role: Role, last: bool| {
            let last = if last { " \\l" } else { "" };
            format!("STYLEREF \"{}\"{last}", role.style(&r.name))
        };
        let (value, on) = match r.pick {
            RunningPick::First => (find(Role::Text, false), find(Role::On, true)),
            RunningPick::Last => (find(Role::Text, true), find(Role::On, true)),
            RunningPick::Before => (find(Role::Before, false), find(Role::On, false)),
        };
        let first = first_mark(&self.doc.content.0, &r.name);
        let shown = match r.pick {
            RunningPick::Before => "",
            _ => first.as_ref().map_or("", |(_, text)| text.as_str()),
        };
        let prefix = r.prefix.as_deref().unwrap_or_default();
        let theme = &self.doc.theme;
        // Before the first mark Word would show the first one that comes.
        let at_start = first.as_ref().is_some_and(|(start, _)| *start);
        if prefix.is_empty() && (at_start || r.pick == RunningPick::Before) {
            let shown = if shown.is_empty() { " " } else { shown };
            field(x, &value, shown, false, &props, extra, theme);
            return;
        }
        let sign = |x: &mut Xml, kind: &str| {
            x.open("w:r", &[]);
            rpr(x, &props, extra, theme);
            x.empty("w:fldChar", &[("w:fldCharType", kind)]);
            x.close("w:r");
        };
        let code = |x: &mut Xml, text: &str| {
            x.open("w:r", &[]);
            rpr(x, &props, extra, theme);
            x.leaf("w:instrText", &[("xml:space", "preserve")], text);
            x.close("w:r");
        };
        sign(x, "begin");
        code(x, " IF ");
        field(x, &on, "", false, &props, extra, theme);
        code(x, &format!(" = \"{ON}\" \"{prefix}"));
        field(x, &value, "", false, &props, extra, theme);
        code(x, "\" \"\" ");
        // Word works it out before it shows the page, if it has a result at
        // all. Programs that know no conditions show the text that is found
        // and then this result, so it is a space.
        sign(x, "separate");
        run_text(x, "\u{a0}", &props, extra, theme);
        sign(x, "end");
    }
}

/// The first mark of a name: whether it begins the document, and its text.
fn first_mark(blocks: &[Block], name: &str) -> Option<(bool, String)> {
    let of = |items: &[Inl]| {
        let mut first = true;
        for item in items {
            match item {
                Inl::Mark(m) if m.name == name => return Some((first, m.text.plain())),
                Inl::Mark(_) => {}
                _ => first = false,
            }
        }
        None
    };
    let mut found = None;
    let mut count = 0usize;
    super::walk(blocks, &mut |block| {
        count += 1;
        if found.is_some() {
            return;
        }
        let items = match block {
            Block::Par(p) => &p.text.0,
            Block::Figure(g) => match &g.caption {
                Some(c) => &c.0,
                None => return,
            },
            _ => return,
        };
        found = of(items).map(|(first, text)| (first && count == 1, text));
    });
    found
}
