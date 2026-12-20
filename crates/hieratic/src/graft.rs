//! Takes content over from a document Hieratic wrote into an existing
//! file: its styles, lists, pictures, charts, notes and comments come
//! along under names and numbers that the file does not have yet.
//!
//! The content was written with the file as its template, so it names the
//! styles of the file. What the file has is left as it is; only what it
//! lacks is added.

use std::collections::{BTreeMap, BTreeSet};

use crate::docx::body::PIECE;
use crate::docx::{NAMESPACES, rel};
use crate::edit::{Trouble, limits, set_text, text_of};
use crate::numbering::Counter;
use crate::places::Story;
use crate::template::{Rel, each_mut, rels_of, rename_styles, resolve};
use crate::xml::{self, Element, Node};
use crate::zip::{self, ZipLimits};

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const TYPES: &str = "[Content_Types].xml";
/// The name of the document in what Hieratic writes.
const DOCUMENT: &str = "word/document.xml";

/// A file that new content is taken into.
pub(crate) struct Graft<'a> {
    /// The parts as they were handed over.
    pub files: &'a BTreeMap<String, Vec<u8>>,
    /// The names of the parts in their order; new ones go behind.
    pub order: &'a mut Vec<String>,
    /// The parts that are written anew.
    pub changed: &'a mut BTreeMap<String, Vec<u8>>,
    /// The parts with text, the document first.
    pub stories: &'a mut Vec<Story>,
    /// How many of them may be changed.
    pub live: &'a mut usize,
    /// What is being worked on.
    pub work: Work,
    /// When it has to be done.
    pub deadline: Option<std::time::Instant>,
}

/// Parts that grow piece by piece, and the names that are taken.
#[derive(Default)]
pub(crate) struct Work {
    /// What the person who asked for the changes should know of them.
    pub said: Vec<Trouble>,
    /// Relationships and the list of kinds, read once and written at the
    /// end.
    open: BTreeMap<String, Open>,
    /// The names of all parts, in lower case, once they are asked for.
    names: BTreeSet<String>,
    /// The number tried last for each kind of name.
    next: BTreeMap<String, usize>,
    /// The pictures that were added, by what they hold.
    pictures: BTreeMap<std::sync::Arc<[u8]>, String>,
    /// The relationships to them: by part and picture.
    shown: BTreeMap<(String, String), String>,
    /// The bookmarks that got other names.
    bookmarks: BTreeMap<String, String>,
}

struct Open {
    root: Element,
    /// The short name the part gives its language, with a colon.
    prefix: String,
    ids: BTreeSet<String>,
    next: usize,
}

impl Open {
    fn of(root: Element) -> Self {
        let prefix = root
            .name
            .split_once(':')
            .map_or(String::new(), |(p, _)| format!("{p}:"));
        let ids: BTreeSet<String> = root
            .elements()
            .filter_map(|e| e.attr("Id").map(str::to_owned))
            .collect();
        Self {
            prefix,
            next: ids.len(),
            ids,
            root,
        }
    }
}

/// What was taken over.
pub(crate) struct Taken {
    /// The content, piece by piece.
    pub pieces: Vec<Vec<Node>>,
    /// The sequences its captions are counted in, in lower case.
    pub captions: BTreeSet<String>,
}

/// The document the content was written as.
struct Source {
    files: BTreeMap<String, Vec<u8>>,
    /// What kind of part each is, by its name.
    kinds: BTreeMap<String, String>,
}

impl Source {
    fn of(files: BTreeMap<String, Vec<u8>>) -> Result<Self, Trouble> {
        let mut source = Self {
            files,
            kinds: BTreeMap::new(),
        };
        let types = source
            .part(TYPES)?
            .ok_or_else(|| Trouble::new("the new content does not say what its parts are"))?;
        let said = |by: &str| -> BTreeMap<String, String> {
            types
                .elements()
                .filter_map(|e| Some((e.attr(by)?.to_lowercase(), e.attr("ContentType")?.into())))
                .collect()
        };
        let (parts, endings) = (said("PartName"), said("Extension"));
        for name in source.files.keys() {
            let lower = name.to_lowercase();
            let kind = parts.get(&format!("/{lower}")).or_else(|| {
                let (_, extension) = lower.rsplit_once('.')?;
                endings.get(extension)
            });
            if let Some(kind) = kind {
                source.kinds.insert(name.clone(), kind.clone());
            }
        }
        Ok(source)
    }

    fn part(&self, name: &str) -> Result<Option<Element>, Trouble> {
        match self.files.get(name) {
            Some(data) => read(data).map(Some),
            None => Ok(None),
        }
    }
}

fn read(data: &[u8]) -> Result<Element, Trouble> {
    xml::parse_bytes(data, limits())
        .map_err(|e| Trouble::new(format!("the new content cannot be taken over: {e}")))
}

pub(crate) fn written(root: &Element) -> Vec<u8> {
    let mut text = String::from(xml::DECLARATION);
    root.write(&mut text);
    text.into_bytes()
}

fn node(name: &str, attrs: &[(&str, &str)]) -> Node {
    Node::Element(Element {
        name: name.into(),
        attrs: attrs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        children: Vec::new(),
    })
}

fn val<'a>(e: &'a Element, child: &str) -> Option<&'a str> {
    e.child(child)?.attr("w:val")
}

/// The folder of a part, with the slash at its end.
fn folder(part: &str) -> &str {
    part.rfind('/').map_or("", |i| &part[..=i])
}

fn rels_name(part: &str) -> String {
    let folder = folder(part);
    format!("{folder}_rels/{}.rels", &part[folder.len()..])
}

/// The name of a part as one in `from` writes it: below the same
/// folder, below the one above it, or from the top of the package.
pub(crate) fn target(from: &str, to: &str) -> String {
    match to.strip_prefix(folder(from)) {
        Some(rest) => rest.to_owned(),
        None => {
            let own = folder(from).trim_end_matches('/');
            match to.strip_prefix(folder(own)) {
                Some(rest) if !folder(own).is_empty() => format!("../{rest}"),
                _ => format!("/{to}"),
            }
        }
    }
}

/// The numbers of bookmarks, drawings, tracked changes and content
/// controls, which no two of them share.
fn each_number(root: &mut Element, f: &mut impl FnMut(&mut String)) {
    each_mut(root, &mut |e| {
        let key = match e.name.as_str() {
            "w:footnoteReference"
            | "w:endnoteReference"
            | "w:footnote"
            | "w:endnote"
            | "w:comment"
            | "w:commentRangeStart"
            | "w:commentRangeEnd"
            | "w:commentReference" => return,
            "w:id" => "w:val",
            name if name.ends_with(":docPr") || name.ends_with(":cNvPr") => "id",
            name if name.starts_with("w:") => "w:id",
            _ => return,
        };
        for (_, v) in e.attrs.iter_mut().filter(|(k, _)| k == key) {
            f(v);
        }
    });
}

impl Graft<'_> {
    pub fn bytes(&self, part: &str) -> Option<&[u8]> {
        self.changed
            .get(part)
            .or_else(|| self.files.get(part))
            .map(Vec::as_slice)
    }

    pub fn in_time(&self) -> Result<(), Trouble> {
        match self.deadline {
            Some(d) if std::time::Instant::now() >= d => {
                Err(Trouble::new("changing the file takes too long"))
            }
            _ => Ok(()),
        }
    }

    pub fn store(&mut self, part: &str, data: Vec<u8>) {
        if self.bytes(part).is_none() {
            self.order.push(part.to_owned());
        }
        self.changed.insert(part.to_owned(), data);
    }

    /// The name of the main part.
    fn main(&self) -> String {
        self.stories
            .first()
            .map_or_else(|| DOCUMENT.to_owned(), |s| s.name.clone())
    }

    /// A name no part has. Word finds parts whatever the case of their
    /// names.
    pub fn fresh(&mut self, stem: &str, extension: &str) -> Result<String, Trouble> {
        if self.work.names.is_empty() {
            let mut names: BTreeSet<String> = self.order.iter().map(|n| n.to_lowercase()).collect();
            // What the file says about a part it does not have would be
            // said twice.
            names.extend(
                self.opened(TYPES)?
                    .root
                    .elements()
                    .filter_map(|e| e.attr("PartName"))
                    .map(|n| n.trim().trim_start_matches('/').to_lowercase()),
            );
            self.work.names = names;
        }
        let start = format!("{}{stem}", folder(&self.main()));
        let next = self.work.next.entry(stem.to_owned()).or_insert(0);
        let names = &mut self.work.names;
        // Relationships can be left over as well.
        let mut take = |name: &str| {
            let name = name.to_lowercase();
            !names.contains(&rels_name(&name)) && names.insert(name)
        };
        // What a file has one of carries no number.
        let usual = format!("{start}.{extension}");
        if !stem.contains('/') && take(&usual) {
            return Ok(usual);
        }
        loop {
            *next += 1;
            let name = format!("{start}{next}.{extension}");
            if take(&name) {
                return Ok(name);
            }
        }
    }

    /// The part the document is related to in this way, if the file has
    /// it.
    pub fn related(&self, kind: &str) -> Result<Option<String>, Trouble> {
        let main = self.main();
        let tail = kind.rsplit('/').next().unwrap_or(kind);
        let rels = rels_of(self.files, &main).map_err(Trouble::new)?;
        Ok(rels
            .into_iter()
            .filter(|r| !r.external && r.kind.rsplit('/').next() == Some(tail))
            .filter_map(|r| resolve(&main, &r.target))
            .find(|name| self.files.contains_key(name)))
    }

    /// A part that grows, read at its first use.
    fn opened(&mut self, name: &str) -> Result<&mut Open, Trouble> {
        if !self.work.open.contains_key(name) {
            let root = match self.bytes(name) {
                Some(data) => read(data)?,
                None if name == TYPES => {
                    return Err(Trouble::new("the file does not say what its parts are"));
                }
                None => Element {
                    name: "Relationships".into(),
                    attrs: vec![("xmlns".into(), RELATIONSHIPS.into())],
                    children: Vec::new(),
                },
            };
            self.work.open.insert(name.to_owned(), Open::of(root));
        }
        self.work
            .open
            .get_mut(name)
            .ok_or_else(|| Trouble::new("a part of the file cannot be found"))
    }

    /// Adds a relationship to a part and gives its identifier.
    pub fn relate(
        &mut self,
        part: &str,
        kind: &str,
        target: &str,
        external: bool,
    ) -> Result<String, Trouble> {
        let open = self.opened(&rels_name(part))?;
        let id = loop {
            open.next += 1;
            let id = format!("rId{}", open.next);
            if open.ids.insert(id.clone()) {
                break id;
            }
        };
        let mut attrs = vec![("Id", id.as_str()), ("Type", kind), ("Target", target)];
        if external {
            attrs.push(("TargetMode", "External"));
        }
        let name = format!("{}Relationship", open.prefix);
        open.root.children.push(node(&name, &attrs));
        Ok(id)
    }

    /// Says what kind of part this is.
    pub fn declare(&mut self, part: &str, content_type: &str) -> Result<(), Trouble> {
        let open = self.opened(TYPES)?;
        let name = format!("{}Override", open.prefix);
        open.root.children.push(node(
            &name,
            &[
                ("PartName", &format!("/{part}")),
                ("ContentType", content_type),
            ],
        ));
        Ok(())
    }

    /// Adds a new part next to the document and gives its name.
    pub fn add_part(
        &mut self,
        stem: &str,
        extension: &str,
        content_type: &str,
        data: Vec<u8>,
    ) -> Result<String, Trouble> {
        let name = self.fresh(stem, extension)?;
        self.declare(&name, content_type)?;
        self.store(&name, data);
        Ok(name)
    }

    /// What a part is related to.
    pub fn leads(&mut self, part: &str) -> Result<Vec<Rel>, Trouble> {
        let rels = rels_name(part);
        if self.bytes(&rels).is_none() && !self.work.open.contains_key(&rels) {
            return Ok(Vec::new());
        }
        let open = self.opened(&rels)?;
        let said = |e: &Element, key: &str| e.attr(key).unwrap_or_default().to_owned();
        Ok(open
            .root
            .elements()
            .map(|e| Rel {
                id: said(e, "Id"),
                kind: said(e, "Type"),
                target: said(e, "Target"),
                external: said(e, "TargetMode").eq_ignore_ascii_case("external"),
            })
            .collect())
    }

    /// The parts that the relationships of one of the parts with text lead
    /// to.
    pub fn targets(&mut self, story: usize) -> Result<BTreeMap<String, String>, Trouble> {
        let Some(part) = self.stories.get(story).map(|s| s.name.clone()) else {
            return Ok(BTreeMap::new());
        };
        let all = self.leads(&part)?.into_iter().filter(|r| !r.external);
        Ok(all
            .filter_map(|r| Some((r.id, resolve(&part, &r.target)?)))
            .collect())
    }

    /// A copy of a part that leads nowhere, such as the colours of a chart;
    /// the part itself if it does or is not there.
    pub fn copy_small(&mut self, part: &str) -> Result<String, Trouble> {
        let kind = crate::edit::content_type(&self.opened(TYPES)?.root, part);
        let (Some(kind), true) = (kind, self.leads(part)?.is_empty()) else {
            return Ok(part.to_owned());
        };
        let Some(data) = self.bytes(part).map(<[u8]>::to_vec) else {
            return Ok(part.to_owned());
        };
        let Some((stem, extension)) = part
            .strip_prefix(folder(&self.main()))
            .and_then(|p| p.rsplit_once('.'))
        else {
            return Ok(part.to_owned());
        };
        let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        self.add_part(stem, extension, &kind, data)
    }

    /// A copy of a part next to it, with its relationships. Those in `swap`
    /// lead to other parts.
    pub fn copy_part(
        &mut self,
        part: &str,
        swap: &BTreeMap<String, String>,
    ) -> Result<String, Trouble> {
        let missing = || Trouble::new("a part of the file cannot be found");
        let kind =
            crate::edit::content_type(&self.opened(TYPES)?.root, part).ok_or_else(missing)?;
        let data = self.bytes(part).map(<[u8]>::to_vec).ok_or_else(missing)?;
        let (stem, extension) = part
            .strip_prefix(folder(&self.main()))
            .and_then(|p| p.rsplit_once('.'))
            .ok_or_else(missing)?;
        let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        let new = self.add_part(stem, extension, &kind, data)?;
        let rels = rels_name(part);
        if self.bytes(&rels).is_some() || self.work.open.contains_key(&rels) {
            let mut root = self.opened(&rels)?.root.clone();
            for e in root.children.iter_mut().filter_map(crate::places::el_mut) {
                let external = e
                    .attr("TargetMode")
                    .is_some_and(|m| m.eq_ignore_ascii_case("external"));
                let to = match e.attr("Id").and_then(|id| swap.get(id)) {
                    Some(to) => Some(to.clone()),
                    None if external => None,
                    None => e.attr("Target").and_then(|t| resolve(part, t)),
                };
                if let Some(to) = to {
                    crate::places::set_attr(e, "Target", target(&new, &to));
                }
            }
            self.store(&rels_name(&new), written(&root));
        }
        Ok(new)
    }

    /// The language of the document, if its styles say one.
    pub fn language(&self) -> Option<String> {
        let name = self.related("styles").ok().flatten()?;
        let root = read(self.bytes(&name)?).ok()?;
        let lang = root.child("w:docDefaults")?.descendants("w:lang");
        lang.first()?.attr("w:val").map(str::to_owned)
    }

    /// Takes the content over. `targets` says for each piece which of the
    /// parts with text it goes into; a piece that cannot stand there is
    /// told by its number.
    pub fn take(
        &mut self,
        package: &[u8],
        targets: &[usize],
    ) -> Result<Taken, (Option<usize>, Trouble)> {
        let (source, document, mut carried) = self.taken(package).map_err(|t| (None, t))?;
        let mut pieces: Vec<Element> = document
            .children
            .into_iter()
            .filter_map(|n| match n {
                Node::Element(body) if body.name == "w:body" => Some(body.children),
                _ => None,
            })
            .flatten()
            .filter_map(|n| match n {
                Node::Element(piece) if piece.name == PIECE => Some(piece),
                _ => None,
            })
            .collect();
        let found = rels_of(&source.files, DOCUMENT).map_err(|e| (None, Trouble::new(e)))?;
        let mut captions = BTreeSet::new();
        for (i, piece) in pieces.iter_mut().enumerate() {
            self.in_time().map_err(|t| (None, t))?;
            let at = targets.get(i).copied().unwrap_or(0);
            let names = sequences_of(piece);
            if at == 0 {
                captions.extend(names);
            } else if let Some(what) = not_in_a_margin(piece, !names.is_empty()) {
                return Err((
                    Some(i),
                    Trouble::hint(
                        format!(
                            "the content goes into a header or a footer, which cannot hold {what}"
                        ),
                        "put it into the text of the document",
                    ),
                ));
            }
            let Some(to) = self.stories.get(at).map(|s| s.name.clone()) else {
                continue;
            };
            self.relations(&source, (DOCUMENT, &found), &to, piece, &mut carried)
                .map_err(|t| (Some(i), t))?;
            if let Some(story) = self.stories.get_mut(at) {
                declare_names(&mut story.root);
                story.touched = true;
            }
        }
        self.stores(&source, &found).map_err(|t| (None, t))?;
        self.finish();
        Ok(Taken {
            pieces: pieces.into_iter().map(|p| p.children).collect(),
            captions,
        })
    }

    /// Brings along the data of controls and the works that are cited.
    fn stores(&mut self, source: &Source, found: &[Rel]) -> Result<(), Trouble> {
        for rel in found.iter().filter(|r| r.kind == rel::DATA) {
            let Some(part) = resolve(DOCUMENT, &rel.target) else {
                continue;
            };
            let Some(new) = source.part(&part)? else {
                continue;
            };
            let is_works = local(&new.name) == "Sources";
            let there = if is_works {
                self.works_part()?
            } else {
                crate::template::data_part(self.files)
            };
            if let Some(there) = there {
                let mut old = read(self.bytes(&there).unwrap_or_default())?;
                if is_works {
                    add_works(&mut old, new);
                } else {
                    add_data(&mut old, &new);
                }
                self.store(&there, written(&old));
                continue;
            }
            // The name of the store stands in a part of its own.
            let props = rels_of(&source.files, &part).map_err(Trouble::new)?;
            let props = props
                .first()
                .and_then(|r| source.files.get(&resolve(&part, &r.target)?))
                .cloned()
                .ok_or_else(|| Trouble::new("a part of the new content is missing"))?;
            let mut n = 0;
            let (name, beside) = loop {
                n += 1;
                let name = format!("customXml/item{n}.xml");
                let beside = format!("customXml/itemProps{n}.xml");
                let taken = |name: &str| {
                    self.order.iter().any(|o| o.eq_ignore_ascii_case(name))
                        || self.bytes(name).is_some()
                };
                if !taken(&name) && !taken(&beside) && !taken(&rels_name(&name)) {
                    break (name, beside);
                }
            };
            self.store(&name, written(&new));
            self.store(&beside, props);
            self.declare(
                &beside,
                "application/vnd.openxmlformats-officedocument.customXmlProperties+xml",
            )?;
            let file = beside.trim_start_matches("customXml/").to_owned();
            self.relate(&name, rel::DATA_PROPS, &file, false)?;
            let main = self.main();
            let up = "../".repeat(main.matches('/').count());
            self.relate(&main, rel::DATA, &format!("{up}{name}"), false)?;
        }
        Ok(())
    }

    /// The part of the file in which Word keeps the works that are cited.
    fn works_part(&mut self) -> Result<Option<String>, Trouble> {
        let main = self.main();
        for rel in rels_of(self.files, &main).map_err(Trouble::new)? {
            if !rel.external
                && rel.kind.ends_with("/customXml")
                && let Some(name) = resolve(&main, &rel.target)
                && let Some(Ok(root)) = self.bytes(&name).map(read)
                && local(&root.name) == "Sources"
            {
                return Ok(Some(name));
            }
        }
        Ok(None)
    }

    /// Switches on that even pages have headers of their own. Says whether
    /// they had them.
    pub fn even_pages(&mut self, on: bool) -> Result<bool, Trouble> {
        const NAME: &str = "w:evenAndOddHeaders";
        let Some(part) = self.related(rel::SETTINGS)? else {
            return if on {
                Err(Trouble::hint(
                    "the file has no settings, so even pages cannot have headers of their own",
                    "open it in Word and save it again",
                ))
            } else {
                Ok(false)
            };
        };
        let mut root = read(self.bytes(&part).unwrap_or_default())?;
        let had = root
            .child(NAME)
            .is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off")));
        if on && !had {
            root.children
                .retain(|n| !matches!(n, Node::Element(e) if e.name == NAME));
            // Word wants its settings in their order: this one stands in
            // front of these.
            let at = root
                .children
                .iter()
                .position(
                    |n| matches!(n, Node::Element(e) if !BEFORE_EVEN.contains(&e.name.as_str())),
                )
                .unwrap_or(root.children.len());
            root.children.insert(at, node(NAME, &[]));
            self.store(&part, written(&root));
        }
        Ok(had)
    }

    /// An empty header or footer, with its relationship in the document.
    pub fn blank_margin(&mut self, footer: bool) -> Result<String, Trouble> {
        let (stem, root, way) = if footer {
            ("footer", "w:ftr", rel::FOOTER)
        } else {
            ("header", "w:hdr", rel::HEADER)
        };
        let mut root = Element {
            name: root.into(),
            children: vec![node("w:p", &[])],
            ..Element::default()
        };
        declare_names(&mut root);
        let name = self.add_part(
            stem,
            "xml",
            &format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{stem}+xml"),
            written(&root),
        )?;
        let main = self.main();
        self.relate(&main, way, &target(&main, &name), false)
    }

    /// The styles of the file.
    pub fn styles(&self) -> Option<Element> {
        let name = self.related(rel::STYLES).ok().flatten()?;
        read(self.bytes(&name)?).ok()
    }

    /// The lists of the file.
    pub fn numbering(&self) -> Option<Element> {
        let name = self.related(rel::NUMBERING).ok().flatten()?;
        read(self.bytes(&name)?).ok()
    }

    /// The first run of a document that was written for it, taken over into
    /// one of the parts with text.
    pub fn take_run(&mut self, package: &[u8], story: usize) -> Result<Element, Trouble> {
        let missing = || Trouble::new("the new content cannot be found");
        let entries = zip::read(
            package,
            ZipLimits {
                max_entries: 1000,
                max_entry_bytes: 64 << 20,
                max_total_bytes: 128 << 20,
            },
        )
        .map_err(Trouble::new)?;
        let source = Source::of(entries.into_iter().map(|e| (e.name, e.data)).collect())?;
        let document = source.part(DOCUMENT)?.ok_or_else(missing)?;
        let runs = document.descendants("w:r");
        let mut run = (*runs.first().ok_or_else(missing)?).clone();
        // What stands there for programs that know the kind is there
        // already.
        for both in run.children.iter_mut() {
            if let Node::Element(e) = both
                && e.name == "mc:AlternateContent"
                && e.child("mc:Choice").and_then(|c| c.attr("Requires")) == Some("cx1")
            {
                e.children
                    .retain(|n| !matches!(n, Node::Element(c) if c.name == "mc:Choice"));
            }
        }
        self.renumber(&mut [&mut run])?;
        let found = rels_of(&source.files, DOCUMENT).map_err(Trouble::new)?;
        let to = self.stories.get(story).ok_or_else(missing)?.name.clone();
        self.relations(
            &source,
            (DOCUMENT, &found),
            &to,
            &mut run,
            &mut BTreeMap::new(),
        )?;
        if let Some(story) = self.stories.get_mut(story) {
            declare_names(&mut story.root);
            story.touched = true;
        }
        Ok(run)
    }

    /// The colours and fonts of the file.
    pub fn theme(&self) -> crate::model::Theme {
        let name = self.related("theme").ok().flatten();
        name.and_then(|n| read(self.bytes(&n)?).ok())
            .map(|root| crate::template::theme_model(&root))
            .unwrap_or_default()
    }

    /// Writes the parts that grew.
    pub fn finish(&mut self) {
        for (name, open) in std::mem::take(&mut self.work.open) {
            self.store(&name, written(&open.root));
        }
    }

    /// Adds a picture to the file, once, and gives its relationship in one
    /// of the parts with text.
    pub fn picture(
        &mut self,
        story: usize,
        data: &std::sync::Arc<[u8]>,
        format: crate::picture::Format,
    ) -> Result<String, Trouble> {
        self.in_time()?;
        let name = match self.work.pictures.get(data) {
            Some(name) => name.clone(),
            None => {
                let name = self.add_part(
                    "media/image",
                    format.extension(),
                    format.content_type(),
                    data.to_vec(),
                )?;
                self.work.pictures.insert(data.clone(), name.clone());
                name
            }
        };
        let part = self
            .stories
            .get(story)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let key = (part.clone(), name.clone());
        if let Some(id) = self.work.shown.get(&key) {
            return Ok(id.clone());
        }
        let id = self.relate(&part, rel::IMAGE, &target(&part, &name), false)?;
        self.work.shown.insert(key, id.clone());
        Ok(id)
    }

    /// The part a relationship of one of the parts with text leads to.
    pub fn leads_to(&mut self, story: usize, id: &str) -> Result<Option<String>, Trouble> {
        let Some(part) = self.stories.get(story).map(|s| s.name.clone()) else {
            return Ok(None);
        };
        let open = self.opened(&rels_name(&part))?;
        Ok(open
            .root
            .elements()
            .find(|e| e.attr("Id") == Some(id))
            .filter(|e| {
                !e.attr("TargetMode")
                    .is_some_and(|m| m.eq_ignore_ascii_case("external"))
            })
            .and_then(|e| resolve(&part, e.attr("Target")?)))
    }

    /// Fits the content into the file, but for what it refers to.
    fn taken(
        &mut self,
        package: &[u8],
    ) -> Result<(Source, Element, BTreeMap<String, String>), Trouble> {
        let entries = zip::read(
            package,
            ZipLimits {
                max_entries: 20_000,
                max_entry_bytes: 256 << 20,
                max_total_bytes: 256 << 20,
            },
        )
        .map_err(|e| Trouble::new(format!("the new content cannot be taken over: {e}")))?;
        let mut source = Source::of(entries.into_iter().map(|e| (e.name, e.data)).collect())?;
        let mut document = source
            .part(DOCUMENT)?
            .ok_or_else(|| Trouble::new("the new content cannot be found"))?;
        let mut footnotes = source.part("word/footnotes.xml")?;
        let mut endnotes = source.part("word/endnotes.xml")?;
        let mut comments = source.part("word/comments.xml")?;
        // The headers and footers of new sections.
        let mut margins: Vec<(String, Element)> = Vec::new();
        for (name, kind) in &source.kinds {
            if is_margin(kind)
                && let Some(root) = source.part(name)?
            {
                margins.push((name.clone(), root));
            }
        }

        {
            let mut roots: Vec<&mut Element> = vec![&mut document];
            roots.extend(footnotes.as_mut());
            roots.extend(endnotes.as_mut());
            roots.extend(comments.as_mut());
            roots.extend(margins.iter_mut().map(|(_, root)| root));
            self.in_time()?;
            self.renumber(&mut roots)?;
            self.rename_bookmarks(&mut roots);
            self.in_time()?;
            self.looks(&source, &mut roots)?;
            self.prompts(&source, &mut roots)?;
        }

        for (name, root) in margins {
            source.files.insert(name, written(&root));
        }

        // Notes and comments come first, then what refers to them.
        let mut carried = BTreeMap::new();
        for (kind, notes) in [("footnote", footnotes), ("endnote", endnotes)] {
            if let Some(notes) = notes {
                let numbers = self.notes(&source, kind, notes, &mut carried)?;
                let reference = format!("w:{kind}Reference");
                each_mut(&mut document, &mut |e| {
                    if e.name == reference {
                        renamed(e, "w:id", &numbers);
                    }
                });
            }
        }
        if let Some(comments) = comments {
            let numbers = self.comments(&source, comments, &mut carried)?;
            each_mut(&mut document, &mut |e| {
                if matches!(
                    e.name.as_str(),
                    "w:commentRangeStart" | "w:commentRangeEnd" | "w:commentReference"
                ) {
                    renamed(e, "w:id", &numbers);
                }
            });
        }
        Ok((source, document, carried))
    }

    /// Moves the numbers of the new content to where the file has none.
    fn renumber(&mut self, roots: &mut [&mut Element]) -> Result<(), Trouble> {
        const STEP: i64 = 1_000_000;
        let mut top = 0i64;
        for root in roots.iter_mut() {
            each_number(root, &mut |v| top = top.max(v.parse().unwrap_or(0)));
        }
        let mut used: BTreeSet<i64> = BTreeSet::new();
        for story in self.stories.iter_mut() {
            each_number(&mut story.root, &mut |v| {
                used.extend(v.trim().parse::<i64>());
            });
        }
        let room = STEP.max(top + 1);
        let mut base = room;
        while used.range(base..base + room).next().is_some() {
            base += room;
        }
        // Word takes 31 bits.
        if base + room > i64::from(i32::MAX) {
            return Err(Trouble::hint(
                "the file has no numbers left for new drawings and bookmarks",
                "open the file in Word and save it again",
            ));
        }
        for root in roots {
            each_number(root, &mut |v| {
                if let Ok(n) = v.parse::<i64>() {
                    *v = (base + n).to_string();
                }
            });
        }
        Ok(())
    }

    /// Gives the bookmarks of the new content names the file does not
    /// have, wherever they are used.
    fn rename_bookmarks(&mut self, roots: &mut [&mut Element]) {
        let mut taken: BTreeSet<String> = BTreeSet::new();
        let names = |root: &Element| -> Vec<String> {
            root.descendants("w:bookmarkStart")
                .iter()
                .filter_map(|b| b.attr("w:name"))
                .map(str::to_owned)
                .collect()
        };
        for story in self.stories.iter() {
            taken.extend(names(&story.root).iter().map(|n| n.to_lowercase()));
        }
        let own: Vec<String> = roots.iter().flat_map(|r| names(r)).collect();
        let mut all: BTreeSet<String> = own.iter().map(|n| n.to_lowercase()).collect();
        all.extend(taken.iter().cloned());
        let mut new: BTreeMap<String, String> = BTreeMap::new();
        // The number tried last for each name, as many labels start alike.
        let mut next: BTreeMap<String, usize> = BTreeMap::new();
        for name in own {
            if !taken.contains(&name.to_lowercase()) {
                continue;
            }
            // At most 40 characters.
            let base: String = name.chars().take(30).collect();
            let n = next.entry(base.to_lowercase()).or_insert(1);
            let fresh = loop {
                *n += 1;
                let fresh = format!("{base}_{n}");
                if all.insert(fresh.to_lowercase()) {
                    break fresh;
                }
            };
            new.insert(name, fresh);
        }
        if new.is_empty() {
            return;
        }
        for root in roots {
            each_mut(root, &mut |e| match e.name.as_str() {
                "w:bookmarkStart" => renamed(e, "w:name", &new),
                "w:hyperlink" => renamed(e, "w:anchor", &new),
                "w:instrText" => {
                    let code = text_of(e);
                    let mut words: Vec<&str> = code.split(' ').collect();
                    let first = words.iter().position(|w| !w.is_empty());
                    if let Some(i) = first
                        && matches!(words[i], "REF" | "PAGEREF" | "NOTEREF")
                        && let Some(name) = words.get(i + 1).and_then(|w| new.get(*w))
                    {
                        words[i + 1] = name;
                        let code = words.join(" ");
                        set_text(e, code);
                    }
                }
                _ => {}
            });
        }
        // Drawings name their target in a relationship; see `relations`.
        self.work.bookmarks = new;
    }

    /// Adds the words of empty controls to those the file keeps ready, so
    /// that they come back when a reader empties a control.
    fn prompts(&mut self, source: &Source, roots: &mut [&mut Element]) -> Result<(), Trouble> {
        let Some(new) = source.part("word/glossary/document.xml")? else {
            return Ok(());
        };
        let main = self.main();
        let Some(part) = self.related(rel::GLOSSARY)? else {
            let name = self.add_part(
                "glossary/document",
                "xml",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.glossary+xml",
                written(&new),
            )?;
            self.relate(&main, rel::GLOSSARY, &target(&main, &name), false)?;
            return Ok(());
        };
        let mut words = read(self.bytes(&part).unwrap_or_default())?;
        let entries = |root: &Element| -> Vec<Element> {
            root.child("w:docParts")
                .into_iter()
                .flat_map(Element::elements)
                .filter(|e| e.name == "w:docPart")
                .cloned()
                .collect()
        };
        let about = |e: &Element, key: &str| -> String {
            e.child("w:docPartPr")
                .and_then(|p| val(p, key))
                .unwrap_or_default()
                .to_owned()
        };
        let body = |e: &Element| {
            let mut text = String::new();
            if let Some(body) = e.child("w:docPartBody") {
                body.write(&mut text);
            }
            text
        };
        let mut names = BTreeSet::new();
        let mut guids = BTreeSet::new();
        // The words Hieratic put there before.
        let mut known: BTreeMap<String, String> = BTreeMap::new();
        for e in entries(&words) {
            let (name, guid) = (about(&e, "w:name"), about(&e, "w:guid"));
            if guid.starts_with(&crate::control::hint_guid(0)[..24]) {
                known.entry(body(&e)).or_insert_with(|| name.clone());
            }
            names.insert(name.to_lowercase());
            guids.insert(guid.to_uppercase());
        }
        let mut map = BTreeMap::new();
        let mut added = Vec::new();
        let mut next = 0;
        for mut e in entries(&new) {
            let old = about(&e, "w:name");
            if let Some(name) = known.get(&body(&e)) {
                map.insert(old, name.clone());
                continue;
            }
            let (name, guid) = loop {
                let (name, guid) = (
                    crate::control::hint_name(next),
                    crate::control::hint_guid(next),
                );
                next += 1;
                if !names.contains(&name.to_lowercase()) && !guids.contains(&guid) {
                    break (name, guid);
                }
            };
            each_mut(&mut e, &mut |pr| {
                if pr.name != "w:docPartPr" {
                    return;
                }
                for c in pr.children.iter_mut() {
                    let Node::Element(c) = c else { continue };
                    match c.name.as_str() {
                        "w:name" => c.attrs = vec![("w:val".into(), name.clone())],
                        "w:guid" => c.attrs = vec![("w:val".into(), guid.clone())],
                        _ => {}
                    }
                }
            });
            map.insert(old, name);
            added.push(Node::Element(e));
        }
        for root in roots {
            each_mut(root, &mut |e| {
                if e.name == "w:placeholder" {
                    for c in &mut e.children {
                        if let Node::Element(c) = c {
                            renamed(c, "w:val", &map);
                        }
                    }
                }
            });
        }
        if added.is_empty() {
            return Ok(());
        }
        let list = crate::track::child_at(&mut words, "w:docParts", |root| root.children.len());
        list.children.extend(added);
        declare_names(&mut words);
        self.store(&part, written(&words));
        Ok(())
    }

    /// Adds the styles and lists the content uses and the file lacks.
    fn looks(&mut self, source: &Source, roots: &mut [&mut Element]) -> Result<(), Trouble> {
        let styles = source
            .part("word/styles.xml")?
            .ok_or_else(|| Trouble::new("the new content has no styles"))?;
        let own_lists = source.part("word/numbering.xml")?;
        let main = self.main();

        // The lists that are new: those of the file kept their numbers.
        let lists_part = self.related(rel::NUMBERING)?;
        let mut lists = match &lists_part {
            Some(name) => read(self.bytes(name).unwrap_or_default())?,
            None => Element {
                name: "w:numbering".into(),
                ..Element::default()
            },
        };
        // A number can be written with spaces around it.
        let number = |e: &Element, key: &str| -> Option<i64> { e.attr(key)?.trim().parse().ok() };
        let numbers = |root: &Element, name: &str, key: &str| -> BTreeSet<i64> {
            root.elements()
                .filter(|e| e.name == name)
                .filter_map(|e| number(e, key))
                .collect()
        };
        let had = [
            numbers(&lists, "w:abstractNum", "w:abstractNumId"),
            numbers(&lists, "w:num", "w:numId"),
        ];
        let mut new_lists: Vec<Element> = Vec::new();
        if let Some(own) = &own_lists {
            for e in own.elements() {
                let new = match e.name.as_str() {
                    "w:abstractNum" => {
                        number(e, "w:abstractNumId").is_some_and(|id| !had[0].contains(&id))
                    }
                    "w:num" => number(e, "w:numId").is_some_and(|id| !had[1].contains(&id)),
                    _ => false,
                };
                if new {
                    new_lists.push(e.clone());
                }
            }
        }

        // The styles in use, and what they build on.
        let by_id: BTreeMap<&str, &Element> = styles
            .elements()
            .filter(|e| e.name == "w:style")
            .filter_map(|e| Some((e.attr("w:styleId")?, e)))
            .collect();
        let mut wanted: Vec<String> = Vec::new();
        let gather = |e: &Element, wanted: &mut Vec<String>| {
            let mut stack = vec![e];
            while let Some(e) = stack.pop() {
                if matches!(
                    e.name.as_str(),
                    "w:pStyle"
                        | "w:rStyle"
                        | "w:tblStyle"
                        | "w:basedOn"
                        | "w:next"
                        | "w:link"
                        | "w:numStyleLink"
                        | "w:styleLink"
                ) && let Some(id) = e.attr("w:val")
                {
                    wanted.push(id.to_owned());
                }
                stack.extend(e.elements());
            }
        };
        for root in roots.iter() {
            gather(root, &mut wanted);
        }
        for list in &new_lists {
            gather(list, &mut wanted);
        }
        let styles_part = self.related(rel::STYLES)?;
        let mut target_styles = match &styles_part {
            Some(name) => read(self.bytes(name).unwrap_or_default())?,
            None => Element {
                name: "w:styles".into(),
                ..Element::default()
            },
        };
        let first_name = |e: &Element| -> String {
            val(e, "w:name")
                .and_then(|n| n.split(',').next())
                .unwrap_or_default()
                .trim()
                .to_lowercase()
        };
        let kind = |e: &Element| e.attr("w:type").unwrap_or("paragraph").to_owned();
        let mut named: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut ids: BTreeSet<String> = BTreeSet::new();
        let mut names: BTreeSet<String> = BTreeSet::new();
        for e in target_styles.elements().filter(|e| e.name == "w:style") {
            let Some(id) = e.attr("w:styleId").filter(|id| !id.is_empty()) else {
                continue;
            };
            // Of two with one identifier or one name the first counts.
            if ids.insert(id.to_lowercase()) {
                let name = first_name(e);
                names.insert(name.clone());
                named
                    .entry((kind(e), name))
                    .or_insert_with(|| id.to_owned());
            }
        }
        let mut map: BTreeMap<String, String> = BTreeMap::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut added: Vec<Element> = Vec::new();
        while let Some(id) = wanted.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let Some(style) = by_id.get(id.as_str()) else {
                continue;
            };
            let name = first_name(style);
            if let Some(found) = named.get(&(kind(style), name.clone())) {
                map.insert(id.clone(), found.clone());
                continue;
            }
            gather(style, &mut wanted);
            let mut style = (*style).clone();
            // The file has its own idea of what is usual.
            style.attrs.retain(|(k, _)| k != "w:default");
            let mut fresh = id.clone();
            let mut n = 1usize;
            while !ids.insert(fresh.to_lowercase()) {
                n += 1;
                fresh = format!("{id}{n}");
            }
            // A style of another kind may have the name.
            if !names.insert(name) {
                let mut n = 1usize;
                let shown = val(&style, "w:name").unwrap_or_default().to_owned();
                let other = loop {
                    n += 1;
                    let other = format!("{shown} {n}");
                    if names.insert(other.to_lowercase()) {
                        break other;
                    }
                };
                for child in &mut style.children {
                    if let Node::Element(c) = child
                        && c.name == "w:name"
                    {
                        c.attrs = vec![("w:val".into(), other.clone())];
                    }
                }
            }
            map.insert(id, fresh);
            added.push(style);
        }
        map.retain(|from, to| from != to);

        for root in roots {
            rename_styles(root, &map);
        }
        if !added.is_empty() {
            added.reverse();
            target_styles
                .children
                .extend(added.into_iter().map(|mut e| {
                    rename_styles(&mut e, &map);
                    Node::Element(e)
                }));
            declare_names(&mut target_styles);
            match styles_part {
                Some(name) => self.store(&name, written(&target_styles)),
                None => {
                    let name = self.add_part(
                        "styles",
                        "xml",
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml",
                        written(&target_styles),
                    )?;
                    self.relate(&main, rel::STYLES, &target(&main, &name), false)?;
                }
            }
        }
        if !new_lists.is_empty() {
            // The shapes of lists come before the lists.
            let (shapes, nums): (Vec<Element>, Vec<Element>) = new_lists
                .into_iter()
                .map(|mut e| {
                    rename_styles(&mut e, &map);
                    e
                })
                .partition(|e| e.name == "w:abstractNum");
            let first = |names: &[&str], list: &[Node]| {
                list.iter()
                    .position(|n| matches!(n, Node::Element(e) if names.contains(&e.name.as_str())))
                    .unwrap_or(list.len())
            };
            let at = first(&["w:num", "w:numIdMacAtCleanup"], &lists.children);
            lists
                .children
                .splice(at..at, shapes.into_iter().map(Node::Element));
            let at = first(&["w:numIdMacAtCleanup"], &lists.children);
            lists
                .children
                .splice(at..at, nums.into_iter().map(Node::Element));
            declare_names(&mut lists);
            match lists_part {
                Some(name) => self.store(&name, written(&lists)),
                None => {
                    let name = self.add_part(
                        "numbering",
                        "xml",
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml",
                        written(&lists),
                    )?;
                    self.relate(&main, rel::NUMBERING, &target(&main, &name), false)?;
                }
            }
        }
        Ok(())
    }

    /// Adds footnotes or endnotes and gives their new numbers.
    fn notes(
        &mut self,
        source: &Source,
        kind: &str,
        mut notes: Element,
        carried: &mut BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, Trouble> {
        let main = self.main();
        let root = format!("w:{kind}s");
        let one = format!("w:{kind}");
        let from = format!("word/{kind}s.xml");
        let found = self.stories[..*self.live]
            .iter()
            .position(|s| s.root.name == root);
        let Some(i) = found else {
            let name = self.add_part(
                &format!("{kind}s"),
                "xml",
                &format!(
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}s+xml"
                ),
                Vec::new(),
            )?;
            let way = if kind == "footnote" {
                rel::FOOTNOTES
            } else {
                rel::ENDNOTES
            };
            self.relate(&main, way, &target(&main, &name), false)?;
            self.all_relations(source, &from, &name, &mut notes, carried)?;
            self.stories.insert(
                *self.live,
                Story {
                    name,
                    root: notes,
                    touched: true,
                    braces: false,
                },
            );
            *self.live += 1;
            return Ok(BTreeMap::new());
        };
        let name = self.stories[i].name.clone();
        self.all_relations(source, &from, &name, &mut notes, carried)?;
        let story = &mut self.stories[i];
        let mut free = Free::of(&story.root, 0);
        let mut numbers = BTreeMap::new();
        for node in notes.children {
            let Node::Element(mut note) = node else {
                continue;
            };
            // The lines above the notes are there already.
            if note.name != one || note.attr("w:type").is_some() {
                continue;
            }
            let next = free.next();
            for (_, v) in note.attrs.iter_mut().filter(|(k, _)| k == "w:id") {
                numbers.insert(v.clone(), next.to_string());
                *v = next.to_string();
            }
            story.root.children.push(Node::Element(note));
        }
        declare_names(&mut story.root);
        story.touched = true;
        Ok(numbers)
    }

    /// Adds comments and gives their new numbers.
    fn comments(
        &mut self,
        source: &Source,
        mut comments: Element,
        carried: &mut BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, Trouble> {
        const FROM: &str = "word/comments.xml";
        let main = self.main();
        let mut threads = source.part("word/commentsExtended.xml")?;
        // Which comment answers which is said by the numbers of their
        // paragraphs.
        let mut used: BTreeSet<String> = BTreeSet::new();
        for story in self.stories.iter_mut() {
            each_mut(&mut story.root, &mut |e| {
                if let Some(id) = e.attr("w14:paraId") {
                    used.insert(id.to_uppercase());
                }
            });
        }
        let mut paragraphs = BTreeMap::new();
        let mut next = 0x1000_0000u32;
        for p in comments.descendants("w:p") {
            if let Some(id) = p.attr("w14:paraId") {
                let fresh = loop {
                    next += 1;
                    let fresh = format!("{next:08X}");
                    if used.insert(fresh.clone()) {
                        break fresh;
                    }
                };
                paragraphs.insert(id.to_owned(), fresh);
            }
        }
        each_mut(&mut comments, &mut |e| {
            renamed(e, "w14:paraId", &paragraphs)
        });
        if let Some(threads) = &mut threads {
            each_mut(threads, &mut |e| {
                renamed(e, "w15:paraId", &paragraphs);
                renamed(e, "w15:paraIdParent", &paragraphs);
            });
        }

        let mut numbers = BTreeMap::new();
        match self.related(rel::COMMENTS)? {
            Some(name) => {
                self.all_relations(source, FROM, &name, &mut comments, carried)?;
                let mut root = read(self.bytes(&name).unwrap_or_default())?;
                let mut free = Free::of(&root, -1);
                for node in comments.children {
                    let Node::Element(mut comment) = node else {
                        continue;
                    };
                    let next = free.next();
                    for (_, v) in comment.attrs.iter_mut().filter(|(k, _)| k == "w:id") {
                        numbers.insert(v.clone(), next.to_string());
                        *v = next.to_string();
                    }
                    root.children.push(Node::Element(comment));
                }
                declare_names(&mut root);
                self.store(&name, written(&root));
            }
            None => {
                let name = self.add_part(
                    "comments",
                    "xml",
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml",
                    Vec::new(),
                )?;
                self.relate(&main, rel::COMMENTS, &target(&main, &name), false)?;
                self.all_relations(source, FROM, &name, &mut comments, carried)?;
                self.store(&name, written(&comments));
            }
        }
        if let Some(threads) = threads {
            match self.related(rel::COMMENTS_EXTENDED)? {
                Some(name) => {
                    let mut root = read(self.bytes(&name).unwrap_or_default())?;
                    root.children.extend(threads.children);
                    declare_names(&mut root);
                    self.store(&name, written(&root));
                }
                None => {
                    let name = self.add_part(
                        "commentsExtended",
                        "xml",
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml",
                        written(&threads),
                    )?;
                    self.relate(&main, rel::COMMENTS_EXTENDED, &target(&main, &name), false)?;
                }
            }
        }
        Ok(numbers)
    }

    /// The same for a part of which all is taken.
    fn all_relations(
        &mut self,
        source: &Source,
        from: &str,
        to: &str,
        root: &mut Element,
        carried: &mut BTreeMap<String, String>,
    ) -> Result<(), Trouble> {
        let all = rels_of(&source.files, from).map_err(Trouble::new)?;
        self.relations(source, (from, &all), to, root, carried)
    }

    /// Brings along what a part of the new content points at, and gives
    /// it the identifiers of the part `to` of the file.
    fn relations(
        &mut self,
        source: &Source,
        (from, all): (&str, &[Rel]),
        to: &str,
        root: &mut Element,
        carried: &mut BTreeMap<String, String>,
    ) -> Result<(), Trouble> {
        let mut used: BTreeSet<String> = BTreeSet::new();
        each_mut(root, &mut |e| {
            for (k, v) in &e.attrs {
                if k.starts_with("r:") {
                    used.insert(v.clone());
                }
            }
        });
        let mut ids: BTreeMap<String, String> = BTreeMap::new();
        for found in all {
            if !used.contains(&found.id) {
                continue;
            }
            let target = if found.external {
                // A drawing can lead to a bookmark.
                found
                    .target
                    .strip_prefix('#')
                    .and_then(|name| self.work.bookmarks.get(name))
                    .map_or_else(|| found.target.clone(), |name| format!("#{name}"))
            } else {
                let part = resolve(from, &found.target)
                    .ok_or_else(|| Trouble::new("a part of the new content is missing"))?;
                let name = self.carry(source, &part, carried)?;
                target(to, &name)
            };
            let id = self.relate(to, &found.kind, &target, found.external)?;
            ids.insert(found.id.clone(), id);
        }
        each_mut(root, &mut |e| {
            for (_, v) in e.attrs.iter_mut().filter(|(k, _)| k.starts_with("r:")) {
                if let Some(new) = ids.get(v) {
                    v.clone_from(new);
                }
            }
        });
        Ok(())
    }

    /// Copies a picture, or a chart with its workbook, into the file and
    /// gives its new name.
    fn carry(
        &mut self,
        source: &Source,
        part: &str,
        carried: &mut BTreeMap<String, String>,
    ) -> Result<String, Trouble> {
        if let Some(name) = carried.get(part) {
            return Ok(name.clone());
        }
        self.in_time()?;
        let missing = || Trouble::new("a part of the new content is missing");
        let data = source.files.get(part).ok_or_else(missing)?.clone();
        let kind = source.kinds.get(part).ok_or_else(missing)?;
        let file = part.strip_prefix("word/").unwrap_or(part);
        let (stem, extension) = file.rsplit_once('.').ok_or_else(missing)?;
        let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        if is_margin(kind) {
            let kind = kind.clone();
            let name = self.add_part(stem, extension, &kind, Vec::new())?;
            carried.insert(part.to_owned(), name.clone());
            let mut root = read(&data)?;
            self.all_relations(source, part, &name, &mut root, carried)?;
            self.stories.insert(
                *self.live,
                Story {
                    name: name.clone(),
                    root,
                    touched: true,
                    braces: false,
                },
            );
            *self.live += 1;
            return Ok(name);
        }
        let name = self.add_part(stem, extension, kind, data)?;
        carried.insert(part.to_owned(), name.clone());
        // A chart leads to its workbook, and one of the newer kinds to its
        // style and colours as well.
        let mut leads = Vec::new();
        for inner in rels_of(&source.files, part).map_err(Trouble::new)? {
            let beside = resolve(part, &inner.target).ok_or_else(missing)?;
            let copy = self.carry(source, &beside, carried)?;
            // Both lie in folders next to the document.
            let main = self.main();
            let beside = copy.strip_prefix(folder(&main)).unwrap_or(&copy);
            leads.push(node(
                "Relationship",
                &[
                    ("Id", &inner.id),
                    ("Type", &inner.kind),
                    ("Target", &format!("../{beside}")),
                ],
            ));
        }
        if !leads.is_empty() {
            let root = Element {
                name: "Relationships".into(),
                attrs: vec![("xmlns".into(), RELATIONSHIPS.into())],
                children: leads,
            };
            self.store(&rels_name(&name), written(&root));
        }
        Ok(name)
    }
}

/// The settings that stand in front of the one about even pages.
const BEFORE_EVEN: &[&str] = &[
    "w:writeProtection",
    "w:view",
    "w:zoom",
    "w:removePersonalInformation",
    "w:removeDateAndTime",
    "w:doNotDisplayPageBoundaries",
    "w:displayBackgroundShape",
    "w:printPostScriptOverText",
    "w:printFractionalCharacterWidth",
    "w:printFormsData",
    "w:embedTrueTypeFonts",
    "w:embedSystemFonts",
    "w:saveSubsetFonts",
    "w:saveFormsData",
    "w:mirrorMargins",
    "w:alignBordersAndEdges",
    "w:bordersDoNotSurroundHeader",
    "w:bordersDoNotSurroundFooter",
    "w:gutterAtTop",
    "w:hideSpellingErrors",
    "w:hideGrammaticalErrors",
    "w:activeWritingStyle",
    "w:proofState",
    "w:formsDesign",
    "w:attachedTemplate",
    "w:linkStyles",
    "w:stylePaneFormatFilter",
    "w:stylePaneSortMethod",
    "w:documentType",
    "w:mailMerge",
    "w:revisionView",
    "w:trackRevisions",
    "w:doNotTrackMoves",
    "w:doNotTrackFormatting",
    "w:documentProtection",
    "w:autoFormatOverride",
    "w:styleLockTheme",
    "w:styleLockQFSet",
    "w:defaultTabStop",
    "w:autoHyphenation",
    "w:consecutiveHyphenLimit",
    "w:hyphenationZone",
    "w:doNotHyphenateCaps",
    "w:showEnvelope",
    "w:summaryLength",
    "w:clickAndTypeStyle",
    "w:defaultTableStyle",
];

fn is_margin(kind: &str) -> bool {
    kind.ends_with(".header+xml") || kind.ends_with(".footer+xml")
}

/// The name without its short name of a language.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// Adds works to those Word keeps, each once.
fn add_works(old: &mut Element, new: Element) {
    let said = |work: &Element, key: &str| -> String {
        work.elements()
            .find(|e| local(&e.name) == key)
            .map(Element::text)
            .unwrap_or_default()
    };
    let mut tags: BTreeMap<String, String> = old
        .elements()
        .map(|w| (said(w, "Tag").to_lowercase(), said(w, "Title")))
        .collect();
    // The new ones name their language themselves.
    let space = new.attr("xmlns:b").map(str::to_owned);
    for mut work in new.children.into_iter().filter_map(|n| match n {
        Node::Element(e) => Some(e),
        Node::Text(_) => None,
    }) {
        let (tag, title) = (said(&work, "Tag"), said(&work, "Title"));
        let mut fresh = tag.clone();
        let mut n = 1;
        while let Some(known) = tags.get(&fresh.to_lowercase()) {
            if *known == title {
                break;
            }
            n += 1;
            fresh = format!("{tag}{n}");
        }
        if tags.contains_key(&fresh.to_lowercase()) {
            continue;
        }
        tags.insert(fresh.to_lowercase(), title);
        for child in &mut work.children {
            if let Node::Element(e) = child {
                match local(&e.name) {
                    "Tag" => e.children = vec![Node::Text(fresh.clone())],
                    // Word counts them itself.
                    "RefOrder" => e.children.clear(),
                    _ => {}
                }
            }
        }
        work.children
            .retain(|n| !matches!(n, Node::Element(e) if local(&e.name) == "RefOrder"));
        if let Some(space) = &space {
            work.attrs.push(("xmlns:b".into(), space.clone()));
        }
        old.children.push(Node::Element(work));
    }
}

/// Adds what is new to the data of the file. What is there stays in its
/// place; an empty value takes the new one.
fn add_data(old: &mut Element, new: &Element) {
    let prefix = old.name.split_once(':').map(|(p, _)| p.to_owned());
    fn add(old: &mut Element, new: &Element, prefix: Option<&str>) {
        if new.elements().next().is_none() {
            if old.children.is_empty() {
                old.children.clone_from(&new.children);
            }
            return;
        }
        let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
        for child in new.elements() {
            let name = local(&child.name);
            let nth = seen.entry(name).or_insert(0);
            let found = old
                .children
                .iter_mut()
                .filter_map(|n| match n {
                    Node::Element(e) if local(&e.name) == name => Some(e),
                    _ => None,
                })
                .nth(*nth);
            *nth += 1;
            match found {
                Some(found) => add(found, child, prefix),
                None => {
                    let mut child = child.clone();
                    if let Some(prefix) = prefix {
                        each_mut(&mut child, &mut |e| {
                            e.name = format!("{prefix}:{}", local(&e.name));
                        });
                    }
                    old.children.push(Node::Element(child));
                }
            }
        }
    }
    add(old, new, prefix.as_deref());
}

/// The numbers that notes or comments leave free.
struct Free {
    used: BTreeSet<i64>,
    last: i64,
}

impl Free {
    /// Numbers behind those of the file, and behind `floor`.
    fn of(root: &Element, floor: i64) -> Self {
        let used: BTreeSet<i64> = root
            .elements()
            .filter_map(|e| e.attr("w:id")?.trim().parse().ok())
            .collect();
        // Word takes 31 bits.
        let last = used.last().map_or(floor, |n| {
            (*n).clamp(floor, i64::from(i32::MAX) - 1_000_000)
        });
        Self { used, last }
    }

    fn next(&mut self) -> i64 {
        loop {
            self.last += 1;
            if !self.used.contains(&self.last) {
                return self.last;
            }
        }
    }
}

/// Exchanges the value of an attribute for its new one.
fn renamed(e: &mut Element, key: &str, names: &BTreeMap<String, String>) {
    for (_, v) in e.attrs.iter_mut().filter(|(k, _)| k == key) {
        if let Some(new) = names.get(v) {
            v.clone_from(new);
        }
    }
}

/// Gives the root of a part the short names of the languages the new
/// content is written in.
fn declare_names(root: &mut Element) {
    const IGNORABLE: &str = "mc:Ignorable";
    for (key, uri) in NAMESPACES {
        if *key != IGNORABLE && root.attr(key).is_none() {
            root.attrs.push(((*key).to_owned(), (*uri).to_owned()));
        }
    }
    // Programs that do not know the newer languages pass them over. Word
    // 2007 writes the same attribute under another short name.
    let added = NAMESPACES
        .iter()
        .find(|(k, _)| *k == IGNORABLE)
        .map_or("", |(_, v)| *v);
    match root
        .attrs
        .iter_mut()
        .find(|(k, _)| k == IGNORABLE || k == "ve:Ignorable")
    {
        Some((_, list)) => {
            for name in added.split(' ') {
                if !list.split_whitespace().any(|n| n == name) {
                    list.push(' ');
                    list.push_str(name);
                }
            }
        }
        None => root.attrs.push((IGNORABLE.to_owned(), added.to_owned())),
    }
}

/// What a field counts.
struct Sequence {
    /// The name of the sequence, in lower case.
    name: String,
    counter: Counter,
    /// The number it is set to.
    set: Option<u32>,
    /// The level of headings it begins anew with.
    within: usize,
    /// Whether it shows the last number again.
    repeats: bool,
    /// Whether it says more than that, which is left to Word.
    odd: bool,
}

/// Reads the code of a field that counts, such as `SEQ Figure \* ARABIC`.
fn sequence(code: &str) -> Option<Sequence> {
    let mut words = code.split_whitespace();
    if !words.next()?.eq_ignore_ascii_case("SEQ") {
        return None;
    }
    let mut out = Sequence {
        name: words.next()?.trim_matches('"').to_lowercase(),
        counter: Counter::Decimal,
        set: None,
        within: 0,
        repeats: false,
        odd: false,
    };
    while let Some(word) = words.next() {
        match word {
            "\\*" => {
                let format = words.next().unwrap_or_default();
                match Counter::of_switch(word, format) {
                    Some(counter) => out.counter = counter,
                    None if format.eq_ignore_ascii_case("arabic") => {}
                    None if format.eq_ignore_ascii_case("mergeformat") => {}
                    None => out.odd = true,
                }
            }
            "\\#" => match Counter::of_switch(word, words.next().unwrap_or_default()) {
                Some(counter) => out.counter = counter,
                None => out.odd = true,
            },
            "\\n" | "\\h" => {}
            "\\c" => out.repeats = true,
            _ => match word.strip_prefix("\\r") {
                Some(n) => {
                    let n = if n.is_empty() {
                        words.next().unwrap_or_default()
                    } else {
                        n
                    };
                    match n.parse() {
                        Ok(n) => out.set = Some(n),
                        Err(_) => out.odd = true,
                    }
                }
                None => match word.strip_prefix("\\s") {
                    Some(n) => {
                        let n = if n.is_empty() {
                            words.next().unwrap_or_default()
                        } else {
                            n
                        };
                        match n.parse() {
                            Ok(n @ 1..=9) => out.within = n,
                            _ => out.odd = true,
                        }
                    }
                    None => out.odd = true,
                },
            },
        }
    }
    Some(out)
}

/// A field that has begun.
struct Field {
    code: String,
    shows: bool,
    /// What it shows from now on, until it has been written.
    new: Option<String>,
    /// Its sequence.
    name: String,
    /// The sequence and the number of a field in its code.
    inner: Option<(String, String)>,
}

/// Counts the captions of a text.
struct Count<'n> {
    names: &'n BTreeSet<String>,
    /// The heading styles of Word, with their levels.
    headings: &'n BTreeMap<String, usize>,
    /// How many headings came by, by the level.
    seen: [u32; 10],
    /// What each sequence has counted to, and the headings there were then.
    numbers: BTreeMap<String, (u32, [u32; 10])>,
    open: Vec<Field>,
    /// The sequences that showed another number.
    changed: BTreeSet<String>,
    /// Whether the old numbers are kept, and only looked at.
    look: bool,
    /// The sequences that are left to Word.
    odd: BTreeSet<String>,
}
impl Count<'_> {
    fn number(&mut self, code: &str) -> Option<(String, String)> {
        let seq = sequence(code).filter(|s| self.names.contains(&s.name))?;
        if self.odd.contains(&seq.name) {
            return None;
        }
        if seq.odd {
            self.odd.insert(seq.name);
            return None;
        }
        let (n, seen) = self.numbers.entry(seq.name.clone()).or_default();
        if seq.repeats {
            return Some((seq.name, seq.counter.format(*n)));
        }
        if seq.within > 0 && seen[1..=seq.within] != self.seen[1..=seq.within] {
            *n = 0;
        }
        *seen = self.seen;
        *n = seq.set.unwrap_or_else(|| n.saturating_add(1));
        Some((seq.name, seq.counter.format(*n)))
    }

    fn show(&mut self, e: &mut Element, name: String, new: String) {
        if text_of(e) != new {
            self.changed.insert(name);
            if !self.look {
                set_text(e, new);
            }
        }
    }

    fn walk(&mut self, e: &mut Element) {
        match e.name.as_str() {
            // The second copy of a drawing, and what is not there.
            "mc:Fallback" | "w:del" | "w:moveFrom" => return,
            "w:p" => {
                let style = e.child("w:pPr").and_then(|pr| val(pr, "w:pStyle"));
                if let Some(level) = style.and_then(|s| self.headings.get(s)) {
                    self.seen[*level] += 1;
                }
            }
            "w:fldSimple" => {
                let code = e.attr("w:instr").unwrap_or_default().to_owned();
                if let Some((name, new)) = self.number(&code) {
                    self.open.push(Field {
                        code: String::new(),
                        shows: true,
                        new: Some(new),
                        name,
                        inner: None,
                    });
                    for child in &mut e.children {
                        if let Node::Element(child) = child {
                            self.walk(child);
                        }
                    }
                    self.open.pop();
                    return;
                }
            }
            "w:fldChar" => {
                match e.attr("w:fldCharType") {
                    Some("begin") => self.open.push(Field {
                        code: String::new(),
                        shows: false,
                        new: None,
                        name: String::new(),
                        inner: None,
                    }),
                    Some("separate") => {
                        if let Some(code) = self.open.last().map(|f| f.code.clone()) {
                            let quoted = code.trim().eq_ignore_ascii_case("QUOTE");
                            let inner = self.open.last_mut().and_then(|f| f.inner.take());
                            let new = match inner.filter(|_| quoted) {
                                Some(inner) => Some(inner),
                                None => self.number(&code),
                            };
                            // A number in the code of another field, which
                            // shows it.
                            if let Some(i) = self.open.len().checked_sub(2)
                                && !self.open[i].shows
                            {
                                self.open[i].inner.clone_from(&new);
                            }
                            if let Some(field) = self.open.last_mut() {
                                field.shows = true;
                                if let Some((name, new)) = new {
                                    field.name = name;
                                    field.new = Some(new);
                                }
                            }
                        }
                    }
                    Some("end") => {
                        self.open.pop();
                    }
                    _ => {}
                }
                return;
            }
            "w:instrText" => {
                if let Some(field) = self.open.last_mut()
                    && !field.shows
                    && field.code.len() < 1000
                {
                    field.code.push_str(&text_of(e));
                }
                return;
            }
            "w:t" => {
                if let Some(field) = self.open.last_mut()
                    && field.shows
                    && let Some(new) = &mut field.new
                {
                    // The first text takes the number, others of the
                    // same field are emptied.
                    let new = std::mem::take(new);
                    let name = field.name.clone();
                    self.show(e, name, new);
                }
                return;
            }
            _ => {}
        }
        for child in &mut e.children {
            if let Node::Element(child) = child {
                self.walk(child);
            }
        }
    }
}

/// The sequences the captions in new content are counted in.
fn sequences_of(piece: &Element) -> BTreeSet<String> {
    piece
        .descendants("w:instrText")
        .into_iter()
        .filter_map(|code| Some(sequence(&text_of(code))?.name))
        .collect()
}

/// What Word takes in the text of a document only, if a piece holds it.
fn not_in_a_margin(piece: &Element, captions: bool) -> Option<&'static str> {
    let mut stack = vec![piece];
    while let Some(e) = stack.pop() {
        match e.name.as_str() {
            "w:footnoteReference" | "w:endnoteReference" => return Some("a note"),
            "w:commentReference" => return Some("a comment"),
            _ => stack.extend(e.elements()),
        }
    }
    captions.then_some("a numbered caption")
}

/// The sequences whose captions all show the number they stand at, so that
/// they can be counted again when something is added or taken out.
pub(crate) fn steady_captions(
    document: &mut Element,
    headings: &BTreeMap<String, usize>,
) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut stack = vec![&*document];
    while let Some(e) = stack.pop() {
        let code = match e.name.as_str() {
            "w:instrText" => text_of(e),
            "w:fldSimple" => e.attr("w:instr").unwrap_or_default().to_owned(),
            _ => String::new(),
        };
        if names.len() < 1000 {
            names.extend(sequence(&code).map(|s| s.name));
        }
        stack.extend(e.elements());
    }
    if names.is_empty() {
        return names;
    }
    let mut count = Count {
        names: &names,
        headings,
        seen: [0; 10],
        numbers: BTreeMap::new(),
        open: Vec::new(),
        changed: BTreeSet::new(),
        look: true,
        odd: BTreeSet::new(),
    };
    count.walk(document);
    let left: BTreeSet<String> = count.changed.union(&count.odd).cloned().collect();
    names.difference(&left).cloned().collect()
}

/// Numbers the captions of these sequences anew, in the order they stand
/// in: new ones have come between the old ones. Says whether a number may
/// have changed.
pub(crate) fn count_captions(
    document: &mut Element,
    names: &BTreeSet<String>,
    headings: &BTreeMap<String, usize>,
) -> bool {
    let mut count = Count {
        names,
        headings,
        seen: [0; 10],
        numbers: BTreeMap::new(),
        open: Vec::new(),
        changed: BTreeSet::new(),
        look: true,
        odd: BTreeSet::new(),
    };
    count.walk(document);
    // Sequences that start anew with every chapter, or the like.
    let odd = count.odd.clone();
    count.look = false;
    count.seen = [0; 10];
    count.numbers.clear();
    count.open.clear();
    count.walk(document);
    let changed = !count.changed.is_empty() || !odd.is_empty();
    if !odd.is_empty() {
        worked_out_again(document, &|code| {
            sequence(code).is_some_and(|s| odd.contains(&s.name))
        });
    }
    changed
}

/// Lets Word work out the fields again that refer to a place: those that
/// show its page, the number of a note or of a heading, and, if the
/// numbers of captions changed, all others. Says whether there are any.
pub(crate) fn refresh(root: &mut Element, captions: bool) -> bool {
    worked_out_again(root, &|code| {
        let mut words = code.split_whitespace();
        let first = words.next().unwrap_or_default().to_ascii_uppercase();
        match first.as_str() {
            "PAGEREF" | "NOTEREF" => true,
            "REF" => {
                captions
                    || words.any(|w| {
                        matches!(
                            w.to_ascii_lowercase().as_str(),
                            "\\n" | "\\r" | "\\w" | "\\p"
                        )
                    })
            }
            _ => false,
        }
    })
}

/// Marks the fields with such a code, so that Word works them out when it
/// opens the file.
pub(crate) fn worked_out_again(document: &mut Element, wanted: &dyn Fn(&str) -> bool) -> bool {
    // Which beginnings of fields, counted through the text, are theirs.
    let mut open: Vec<(usize, String)> = Vec::new();
    let mut seen = 0usize;
    let mut theirs: BTreeSet<usize> = BTreeSet::new();
    let mut stack: Vec<&Element> = vec![document];
    while let Some(e) = stack.pop() {
        match (e.name.as_str(), e.attr("w:fldCharType")) {
            ("w:fldChar", Some("begin")) => {
                open.push((seen, String::new()));
                seen += 1;
            }
            ("w:fldChar", Some("end")) => {
                if let Some((n, code)) = open.pop()
                    && wanted(&code)
                {
                    theirs.insert(n);
                }
            }
            ("w:instrText", _) => {
                if let Some((_, code)) = open.last_mut()
                    && code.len() < 1000
                {
                    code.push_str(&text_of(e));
                }
            }
            _ => {}
        }
        let kids: Vec<&Element> = e.elements().collect();
        stack.extend(kids.into_iter().rev());
    }
    let mut at = 0usize;
    let mut marked = false;
    let mut stack: Vec<&mut Element> = vec![document];
    while let Some(e) = stack.pop() {
        let dirty = match e.name.as_str() {
            "w:fldChar" if e.attr("w:fldCharType") == Some("begin") => {
                at += 1;
                theirs.contains(&(at - 1))
            }
            "w:fldSimple" => e.attr("w:instr").is_some_and(wanted),
            _ => false,
        };
        if dirty && !matches!(e.attr("w:dirty"), Some("true" | "1" | "on")) {
            e.attrs.retain(|(k, _)| k != "w:dirty");
            e.attrs.push(("w:dirty".into(), "true".into()));
            marked = true;
        }
        stack.extend(e.children.iter_mut().rev().filter_map(|n| match n {
            Node::Element(c) => Some(c),
            Node::Text(_) => None,
        }));
    }
    marked
}
