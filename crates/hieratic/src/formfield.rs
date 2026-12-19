//! The form fields Word had before content controls: texts, checkboxes
//! and lists to choose from. Each is a field whose beginning says what it
//! is and what it is called.

use serde_json::{Value, json};

use crate::edit::{Trouble, shorten, text_of};
use crate::places::{
    el, el_mut, in_place_of, more_than_text, new_run, run_look, set_attr, shown_nodes, val,
};
use crate::xml::{Element, Node};

/// What Word shows in a text field that is not filled in.
const BLANK: &str = "\u{2002}\u{2002}\u{2002}\u{2002}\u{2002}";

/// The most form fields of one name in one paragraph.
const MOST_ALIKE: usize = 500;

/// What a form field says about itself, if the start of a field is one.
fn data(mark: &Element) -> Option<&Element> {
    (mark.name == "w:fldChar" && mark.attr("w:fldCharType") == Some("begin"))
        .then(|| mark.child("w:ffData"))?
}

fn name_of(data: &Element) -> Option<&str> {
    val(data, "w:name").filter(|n| !n.is_empty())
}

fn on(e: &Element) -> bool {
    !matches!(e.attr("w:val"), Some("0" | "false" | "off"))
}

/// Whether an element holds what somebody took out with a tracked change.
fn deleted(e: &Element) -> bool {
    matches!(e.name.as_str(), "w:del" | "w:moveFrom")
}

/// The beginnings of the fields below an element that were not deleted, in
/// their order.
fn begins(root: &Element) -> Vec<&Element> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if e.name == "w:fldChar" {
            out.push(e);
        }
        if !deleted(e) {
            let inner: Vec<&Element> = e.elements().collect();
            stack.extend(inner.into_iter().rev());
        }
    }
    out
}

/// The names of the form fields below an element.
pub(crate) fn names(root: &Element) -> Vec<&str> {
    let all = begins(root).into_iter();
    all.filter_map(|mark| data(mark).and_then(name_of))
        .collect()
}

/// Whether a form field below an element has this name.
pub(crate) fn has(root: &Element, name: &str) -> bool {
    names(root).contains(&name)
}

/// Whether one has it that somebody took out with a tracked change.
pub(crate) fn had(root: &Element, name: &str) -> bool {
    root.descendants("w:fldChar")
        .into_iter()
        .any(|mark| data(mark).and_then(name_of) == Some(name))
}

/// The ways to the lists of runs in which a form field with this name
/// begins.
pub(crate) fn ways(root: &Element, name: &str) -> Vec<Vec<usize>> {
    fn walk(e: &Element, name: &str, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        for (i, child) in e.children.iter().enumerate() {
            let Some(child) = el(child) else { continue };
            if child.name == "w:r"
                && child
                    .elements()
                    .any(|m| data(m).and_then(name_of) == Some(name))
                && out.last() != Some(path)
            {
                out.push(path.clone());
            }
            if deleted(child) {
                continue;
            }
            path.push(i);
            walk(child, name, path, out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(root, name, &mut Vec::new(), &mut out);
    out
}

/// Cuts runs that hold marks of fields beside other things into runs with
/// one thing each.
fn one_each(list: &mut Vec<Node>) {
    let marks = |n: &Node| {
        el(n).is_some_and(|r| {
            r.name == "w:r"
                && r.child("w:fldChar").is_some()
                && r.elements().filter(|c| c.name != "w:rPr").count() > 1
        })
    };
    if !list.iter().any(marks) {
        return;
    }
    for node in std::mem::take(list) {
        match node {
            Node::Element(run) if marks(&Node::Element(run.clone())) => {
                let look = run.child("w:rPr").cloned();
                for child in run.children {
                    if matches!(&child, Node::Element(c) if c.name == "w:rPr")
                        || matches!(child, Node::Text(_))
                    {
                        continue;
                    }
                    let mut children: Vec<Node> = look.iter().cloned().map(Node::Element).collect();
                    children.push(child);
                    list.push(Node::Element(Element {
                        name: run.name.clone(),
                        attrs: run.attrs.clone(),
                        children,
                    }));
                }
            }
            other => list.push(other),
        }
    }
}

/// Where a field stands in a list of runs: its beginning, the mark in
/// front of what it shows, and its end.
#[derive(Clone, Copy)]
struct Place {
    begin: usize,
    separate: Option<usize>,
    end: usize,
}

fn mark_of(node: &Node) -> Option<&Element> {
    el(node).filter(|r| r.name == "w:r")?.child("w:fldChar")
}

fn place(list: &[Node], begin: usize) -> Option<Place> {
    let mut depth = 0usize;
    let mut separate = None;
    for (i, node) in list.iter().enumerate().skip(begin) {
        match mark_of(node).and_then(|m| m.attr("w:fldCharType")) {
            Some("begin") => depth += 1,
            Some("separate") if depth == 1 => separate = Some(i),
            Some("end") if depth == 1 => {
                return Some(Place {
                    begin,
                    separate,
                    end: i,
                });
            }
            Some("end") => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// All fields in a list of runs, by where they begin. One pass, however
/// many never end.
fn places(list: &[Node]) -> std::collections::BTreeMap<usize, Place> {
    let mut out = std::collections::BTreeMap::new();
    let mut open: Vec<(usize, Option<usize>)> = Vec::new();
    for (i, node) in list.iter().enumerate() {
        match mark_of(node).and_then(|m| m.attr("w:fldCharType")) {
            Some("begin") => open.push((i, None)),
            Some("separate") => {
                if let Some(last) = open.last_mut() {
                    last.1 = Some(i);
                }
            }
            Some("end") => {
                if let Some((begin, separate)) = open.pop() {
                    out.insert(
                        begin,
                        Place {
                            begin,
                            separate,
                            end: i,
                        },
                    );
                }
            }
            _ => {}
        }
    }
    out
}

/// The choices of a list.
fn choices(list: &Element) -> Vec<&str> {
    list.elements()
        .filter(|e| e.name == "w:listEntry")
        .map(|e| e.attr("w:val").unwrap_or_default())
        .collect()
}

/// Gives the form fields with this name in a list of runs a new text or a
/// tick.
pub(crate) fn set(
    parent: &mut Element,
    name: &str,
    text: Option<&str>,
    checked: Option<bool>,
) -> Result<(), Trouble> {
    one_each(&mut parent.children);
    let list = &mut parent.children;
    let many = list
        .iter()
        .filter(|n| mark_of(n).and_then(data).and_then(name_of) == Some(name))
        .count();
    if many > MOST_ALIKE {
        return Err(Trouble::new(format!(
            "one paragraph holds more than {MOST_ALIKE} form fields \"{}\"",
            shorten(name)
        )));
    }
    let mut from = 0;
    while let Some(begin) = list
        .iter()
        .enumerate()
        .skip(from)
        .find(|(_, n)| mark_of(n).and_then(data).and_then(name_of) == Some(name))
        .map(|(i, _)| i)
    {
        set_one(list, begin, name, text, checked)?;
        from = begin + 1;
    }
    Ok(())
}

fn set_one(
    list: &mut Vec<Node>,
    begin: usize,
    name: &str,
    text: Option<&str>,
    checked: Option<bool>,
) -> Result<(), Trouble> {
    let shown = format!("the form field \"{}\"", shorten(name));
    let odd = || {
        Trouble::hint(
            format!("{shown} is not one Word would write"),
            "open the file in Word, save it, and try again",
        )
    };
    let about = mark_of(&list[begin]).and_then(data).ok_or_else(odd)?;
    if about.child("w:enabled").is_some_and(|e| !on(e)) {
        return Err(Trouble::hint(
            format!("{shown} is not open for filling in"),
            "allow filling it in in Word (Developer, Properties), or leave it alone",
        ));
    }
    if about.child("w:checkBox").is_some() {
        let Some(checked) = checked else {
            return Err(Trouble::hint(
                format!("{shown} is a checkbox, which holds no text"),
                "write \"checked\": true or false",
            ));
        };
        let check = about_mut(&mut list[begin], "w:checkBox").ok_or_else(odd)?;
        check
            .children
            .retain(|n| el(n).is_none_or(|e| e.name != "w:checked"));
        let mut mark = Element {
            name: "w:checked".into(),
            ..Element::default()
        };
        set_attr(&mut mark, "w:val", if checked { "1" } else { "0" }.into());
        check.children.push(Node::Element(mark));
        return Ok(());
    }
    let Some(text) = text else {
        return Err(Trouble::hint(
            format!("{shown} is no checkbox"),
            "write \"text\" in place of \"checked\"",
        ));
    };
    if let Some(entries) = about.child("w:ddList") {
        let all = choices(entries);
        let Some(number) = all.iter().position(|c| *c == text) else {
            let names: Vec<String> = all
                .iter()
                .take(20)
                .map(|c| format!("\"{}\"", shorten(c)))
                .collect();
            return Err(Trouble::hint(
                format!("{shown} has no choice \"{}\"", shorten(text)),
                format!("it has: {}", names.join(", ")),
            ));
        };
        let entries = about_mut(&mut list[begin], "w:ddList").ok_or_else(odd)?;
        entries
            .children
            .retain(|n| el(n).is_none_or(|e| e.name != "w:result"));
        let mut result = Element {
            name: "w:result".into(),
            ..Element::default()
        };
        set_attr(&mut result, "w:val", number.to_string());
        entries.children.insert(0, Node::Element(result));
        return Ok(());
    }
    let most = about
        .child("w:textInput")
        .and_then(|t| val(t, "w:maxLength"))
        .and_then(|n| n.trim().parse::<usize>().ok())
        .filter(|n| *n > 0);
    if let Some(most) = most
        && text.encode_utf16().count() > most
    {
        return Err(Trouble::hint(
            format!("{shown} takes at most {most} characters"),
            "write a shorter text, or allow a longer one in Word (Developer, Properties)",
        ));
    }
    let Some(place) = place(list, begin) else {
        // Its end may stand in a link or another piece of the line.
        let more = list[begin..].iter().filter_map(el).any(|e| {
            e.name != "w:r"
                && e.descendants("w:fldChar")
                    .iter()
                    .any(|m| m.attr("w:fldCharType") == Some("end"))
        });
        return Err(Trouble::hint(
            if more {
                format!("{shown} ends inside of something else in its line")
            } else {
                format!("{shown} goes over several paragraphs, or has no end")
            },
            "fill it in in Word, or use a content control",
        ));
    };
    let look = list[place.begin..place.end]
        .iter()
        .filter_map(el)
        .filter(|r| r.name == "w:r")
        .find_map(|r| r.child("w:rPr"))
        .map(crate::places::look);
    let start = match place.separate {
        Some(i) => i + 1,
        None => {
            let mut run = list[place.begin].clone();
            if let Some(run) = el_mut(&mut run) {
                run.children
                    .retain(|n| el(n).is_some_and(|e| e.name == "w:rPr"));
                let mut mark = Element {
                    name: "w:fldChar".into(),
                    ..Element::default()
                };
                set_attr(&mut mark, "w:fldCharType", "separate".into());
                run.children.push(Node::Element(mark));
            }
            list.insert(place.end, run);
            place.end + 1
        }
    };
    let end = place.end + usize::from(place.separate.is_none());
    let old = Element {
        name: "w:p".into(),
        attrs: Vec::new(),
        children: list[start..end].to_vec(),
    };
    if let Some(what) = more_than_text(&old) {
        return Err(Trouble::hint(
            format!("{shown} holds {what}, which a new text would wipe out"),
            "fill it in in Word",
        ));
    }
    let look = run_look(&old).or(look);
    let text = if text.is_empty() { BLANK } else { text };
    let new = in_place_of(&[&old], new_run(look.as_ref(), text));
    list.splice(start..end, new);
    Ok(())
}

/// A part of what a form field says about itself.
fn about_mut<'a>(run: &'a mut Node, name: &str) -> Option<&'a mut Element> {
    let mut e = el_mut(run)?;
    for name in ["w:fldChar", "w:ffData", name] {
        e = e
            .children
            .iter_mut()
            .filter_map(el_mut)
            .find(|c| c.name == name)?;
    }
    Some(e)
}

/// What `inspect` says of the form fields that begin in a list of runs.
pub(crate) fn describe(parent: &Element, part: &str, out: &mut Vec<Value>, most: usize) {
    let begins = |n: &Node| mark_of(n).and_then(data).is_some();
    if deleted(parent) || !parent.children.iter().any(begins) {
        return;
    }
    let mut list = parent.children.clone();
    one_each(&mut list);
    let all_places = places(&list);
    for (i, node) in list.iter().enumerate() {
        let Some(about) = mark_of(node).and_then(data) else {
            continue;
        };
        if out.len() >= most {
            return;
        }
        let mut entry = serde_json::Map::new();
        if let Some(name) = name_of(about) {
            entry.insert("control".into(), json!(crate::places::cut(name)));
        }
        entry.insert("in".into(), json!(part));
        let kind = if let Some(check) = about.child("w:checkBox") {
            let ticked = check.child("w:checked").or(check.child("w:default"));
            entry.insert("checked".into(), json!(ticked.is_some_and(on)));
            "form field: checkbox"
        } else if let Some(entries) = about.child("w:ddList") {
            let all = choices(entries);
            let number = val(entries, "w:result")
                .or(val(entries, "w:default"))
                .and_then(|n| n.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let text = all.get(number).copied().unwrap_or_default();
            entry.insert("text".into(), json!(crate::places::cut(text)));
            let all: Vec<String> = all
                .iter()
                .take(100)
                .map(|c| crate::places::cut(c))
                .collect();
            entry.insert("choices".into(), json!(all));
            "form field: choice"
        } else {
            if let Some(Place {
                separate: Some(from),
                end,
                ..
            }) = all_places.get(&i).copied()
            {
                let text: String = list[from..end]
                    .iter()
                    .filter_map(el)
                    .flat_map(|e| e.descendants("w:t"))
                    .map(text_of)
                    .collect();
                if text.trim().is_empty() {
                    entry.insert("empty".into(), json!(true));
                }
                entry.insert("text".into(), json!(shown_nodes(&list[from..end])));
            }
            "form field: text"
        };
        entry.insert("kind".into(), json!(kind));
        if about.child("w:enabled").is_some_and(|e| !on(e)) {
            entry.insert("locked".into(), json!(true));
        }
        out.push(Value::Object(entry));
    }
}
