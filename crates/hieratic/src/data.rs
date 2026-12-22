//! Data: values are filled into a document before the document is checked.
//!
//! The language of the placeholders is the one of Medu, the PDF sibling of
//! Hieratic, and lives in the crate `medu-template`, which all siblings share:
//! one set of data and one way of writing serves them all. Here is only what
//! Hieratic adds: how data stands in a formula, and the placeholders of files.

use std::time::Instant;

use serde_json::{Map, Value, json};

use crate::decode::Problem;

pub use medu_template::is_name as is_a_name;

/// Bounds on what filling in data may cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataLimits {
    /// The most values the filled document may consist of.
    pub max_nodes: usize,
    /// The most bytes of text the filled document may hold.
    pub max_bytes: usize,
    /// The most steps spent on looking up and calculating.
    pub max_work: usize,
}

impl Default for DataLimits {
    fn default() -> Self {
        let shared = medu_template::Limits::default();
        Self {
            max_nodes: shared.max_nodes,
            max_bytes: shared.max_bytes,
            max_work: shared.max_work,
        }
    }
}

impl DataLimits {
    fn shared(self, deadline: Option<Instant>) -> medu_template::Limits {
        medu_template::Limits {
            max_nodes: self.max_nodes,
            max_bytes: self.max_bytes,
            max_work: self.max_work,
            deadline,
            // The sources of a bibliography have kinds of their own, and so
            // have the parts of a diagram.
            typed: vec!["sources".into(), "source".into()],
            ..medu_template::Limits::default()
        }
    }
}

impl From<medu_template::Problem> for Problem {
    fn from(p: medu_template::Problem) -> Self {
        Self {
            path: p.path,
            message: p.message,
            hint: p.hint,
        }
    }
}

/// Whether a document asks for data to be filled in.
pub fn uses_data(doc: &Value) -> bool {
    medu_template::is_template(doc)
}

/// The formats of a language given as in `lang`: `de`, `de-DE`,
/// `sr-Latn-RS`.
pub fn locale_of_lang(lang: &str) -> crate::format::Locale {
    medu_template::locale_of(lang, None)
}

/// What stands before the decimal places in a language, and between the
/// entries of a list in a formula. Where the comma is taken for the one, the
/// semicolon is for the other; in Switzerland it is with a point as well.
pub(crate) fn signs_of_lang(lang: &str) -> (&'static str, &'static str) {
    let one = crate::format::Decimal::from_int(1);
    let comma = locale_of_lang(lang).number(one, 1).contains(',');
    let swiss = lang
        .split(['-', '_'])
        .skip(1)
        .any(|p| p.eq_ignore_ascii_case("CH") || p.eq_ignore_ascii_case("LI"));
    match comma {
        true => (",", ";"),
        false if swiss => (".", ";"),
        false => (".", ","),
    }
}

/// Fills the data into a document and resolves repetition, conditions and
/// components. `data` given by the caller is laid over the document's own
/// `data`, key by key. The result has no `data` and no `components` left;
/// the data, with what `let` calculated, comes back beside it.
pub fn expand(
    doc: &Value,
    data: Option<&Value>,
    limits: DataLimits,
    deadline: Option<Instant>,
) -> Result<(Value, Value), Vec<Problem>> {
    let rules = medu_template::Rules {
        // A text from the data is text in a formula as well; only where it is
        // the whole formula is it read as one.
        guard: Some(&|at| {
            Ok(match at.key {
                "tex" if at.own => crate::math::as_one(at.before, at.text),
                "tex" if !at.whole => crate::math::plain(at.before, at.text),
                _ => at.text.into(),
            })
        }),
        every: Some(&|at| at.key == "tex"),
        // Braces draw a shape in the notation of Mermaid. A text that is one
        // placeholder and nothing else is filled in all the same.
        raw: Some(&|at| at.key == "source" && at.kind == Some("diagram")),
        ..medu_template::Rules::default()
    };
    medu_template::expand_by(doc, data, &limits.shared(deadline), rules)
        .map(|(filled, filler)| (filled, filler.values().clone()))
        .map_err(|problems| problems.into_iter().map(Problem::from).collect())
}

/// What went wrong with one placeholder: the message and, where there is
/// one, what to do.
pub type Fault = (String, Option<String>);

/// Values for placeholders that stand in a file, not in the JSON: the
/// same paths, calculating and formats, asked for one at a time.
pub struct Scope {
    filler: medu_template::Filler,
    names: Vec<(String, Value)>,
}

impl Scope {
    /// Over `data`, with the formats of a language.
    ///
    /// # Errors
    ///
    /// What is wrong with the data.
    pub fn new(
        data: &Value,
        lang: &str,
        limits: DataLimits,
        deadline: Option<Instant>,
    ) -> Result<Self, Fault> {
        let words = Value::Object(Map::from_iter([("lang".to_owned(), json!(lang))]));
        let filler = medu_template::Filler::new(&words, Some(data), &limits.shared(deadline));
        Ok(Self {
            filler: filler.map_err(fault)?,
            names: Vec::new(),
        })
    }

    /// Asks the filler with the names that are in force.
    fn ask<T>(
        &mut self,
        ask: impl FnOnce(
            &mut medu_template::Filler,
            &[(&str, &Value)],
        ) -> Result<T, Vec<medu_template::Problem>>,
    ) -> Result<T, Fault> {
        let names: Vec<(&str, &Value)> = self
            .names
            .iter()
            .map(|(name, value)| (name.as_str(), value))
            .collect();
        ask(&mut self.filler, &names).map_err(fault)
    }

    /// The text a placeholder stands for.
    pub fn text(&mut self, source: &str) -> Result<String, Fault> {
        self.ask(|filler, names| filler.sentence(&format!("{{{{ {source} }}}}"), "", names))
    }

    /// The value a placeholder stands for, as it is in the data.
    pub fn value(&mut self, source: &str) -> Result<Value, Fault> {
        self.ask(|filler, names| filler.value(source, "", names))
    }

    /// Whether a test holds. A value that does not exist counts as false.
    pub fn test(&mut self, source: &str) -> Result<bool, Fault> {
        self.ask(|filler, names| filler.test(source, "", names))
    }

    /// The entries of the list a repetition goes through.
    pub fn entries(&mut self, source: &str) -> Result<Vec<Value>, Fault> {
        match self.ask(|filler, names| filler.value(source, "", names))? {
            Value::Array(items) => Ok(items),
            Value::Null => Ok(Vec::new()),
            Value::String(text) if text.is_empty() => Ok(Vec::new()),
            other => Err((
                format!(
                    "\"each\" goes through a list, found {}",
                    crate::decode::describe(&other)
                ),
                None,
            )),
        }
    }

    /// How many names are in force.
    pub fn depth(&self) -> usize {
        self.names.len()
    }

    /// The names in force, with their values.
    pub fn names(&self) -> &[(String, Value)] {
        &self.names
    }

    /// Gives a value a name until [`Self::leave`] takes it back.
    pub fn name(&mut self, name: &str, value: Value) {
        self.names.push((name.to_owned(), value));
    }

    /// Gives the names that were given first other values. The names stay
    /// the same ones.
    pub fn rename(&mut self, names: Vec<(String, Value)>) {
        for (old, new) in self.names.iter_mut().zip(names) {
            *old = new;
        }
    }

    /// Takes back the names given since there were `depth` of them.
    pub fn leave(&mut self, depth: usize) {
        self.names.truncate(depth);
    }
}

/// The first of some problems: a placeholder has one at a time.
fn fault(problems: Vec<medu_template::Problem>) -> Fault {
    problems.into_iter().next().map_or_else(
        || ("it cannot be filled".into(), None),
        |p| (p.message, p.hint),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(doc: &Value) -> Result<Value, Vec<Problem>> {
        expand(doc, None, DataLimits::default(), None).map(|(doc, _)| doc["content"].clone())
    }

    #[test]
    fn data_is_text_in_a_formula() {
        let doc = json!({
            "data": {"name": "a_b", "n": 12, "whole": "x^2"},
            "content": [
                {"type": "math", "tex": "x^{{n}} + {{name}}"},
                {"type": "math", "tex": "{{whole}}"},
                {"type": "paragraph", "text": "{{name}}"}
            ]
        });
        let out = content(&doc).expect("filled");
        assert_eq!(out[0]["tex"], "x^{12} + {\\text{a\\_b}}");
        assert_eq!(out[1]["tex"], "x^2");
        assert_eq!(out[2]["text"], "a_b");
        // What it gives can be read as a formula.
        for doc in [&out[0], &out[1]] {
            let tex = doc["tex"].as_str().unwrap_or_default();
            assert!(crate::math::parse(tex).is_ok(), "{tex}");
        }
    }

    #[test]
    fn values_in_a_formula_stay_one_part() {
        for (tex, value, wanted) in [
            (r"\frac{{a}}{{b}}", json!(1), r"\frac{1}{1}"),
            (r"\sin{{a}}", json!("h"), r"\sin{h}"),
            (r"x_{{a}} + y", json!(""), r"x_{} + y"),
            (r"x^{{a}}", json!("ab"), r"x^{ab}"),
            (r"\left{{a}} x \right)", json!(""), r"\left. x \right)"),
            (r"x \\left{{a}}", json!(""), r"x \\left{}"),
            (r"\mbox{a {{a}}}", json!("R&D"), r"\mbox{a R\&D}"),
            (r"\fbox{a {{a}}}", json!("R&D"), r"\fbox{a R\&D}"),
        ] {
            let doc = json!({"data": {"a": value, "b": value}, "content": [{"type": "math", "tex": tex}]});
            let out = content(&doc).expect("filled");
            let found = out[0]["tex"].as_str().unwrap_or_default();
            assert!(crate::math::parse(found).is_ok(), "{found}");
            assert_eq!(found, wanted);
        }
    }

    #[test]
    fn data_brings_sources_but_no_elements() {
        let works = json!([{"id": "a", "type": "book", "title": "T"}]);
        let doc = |content: Value| json!({"data": {"w": works}, "content": content});
        let out = content(&doc(json!([{"type": "bibliography", "sources": "{{w}}"}])));
        assert_eq!(out.expect("filled")[0]["sources"], works);
        assert!(content(&doc(json!(["{{w}}"]))).is_err());
    }

    #[test]
    fn placeholders_of_a_file_know_the_names_in_force() {
        let data = json!({"items": [{"p": 1.5}, {"p": 2}], "name": "Ada"});
        let mut scope = Scope::new(&data, "de", DataLimits::default(), None).expect("data");
        assert_eq!(
            scope.text("sum(items.*.p) | number:2").as_deref(),
            Ok("3,50")
        );
        let entries = scope.entries("items").expect("a list");
        let depth = scope.depth();
        for (entry, shown) in entries.into_iter().zip(["1,5", "2"]) {
            scope.name("it", entry);
            assert_eq!(scope.text("it.p | number").as_deref(), Ok(shown));
            assert_eq!(scope.test("it.p > 1"), Ok(true));
            scope.leave(depth);
        }
        assert!(scope.text("it.p").is_err());
        assert_eq!(scope.test("missing"), Ok(false));
        let (message, hint) = scope.text("nme").expect_err("a name");
        assert!(
            message.contains("nme") && hint.is_some(),
            "{message} {hint:?}"
        );
        assert!(scope.entries("name").is_err());
    }
}
