//! Other pictures in place of those a file has.
//!
//! A picture keeps its place, its frame and what was made of it in Word;
//! only the file it shows is another one. It is named by its number, by
//! what its alternative text says, or by a placeholder in that text.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::decode::Found;
use crate::edit::{Trouble, empty, shorten};
use crate::graft::Graft;
use crate::picture::Format;
use crate::places::{at, at_mut, child_mut, cut, el, el_mut, listed, set_attr};
use crate::xml::{Element, Node};

/// The number of a picture, on the picture.
const IMAGE: &str = "\u{1}image";
/// On a picture: which of the files named by placeholders it is to show.
pub(crate) const FILE: &str = "\u{1}file";

/// How a picture is fitted into the frame of the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    /// All of it shows; the frame gets smaller on one side.
    #[default]
    Contain,
    /// It fills the frame; what is too much is cut off.
    Cover,
    /// It takes the shape of the frame.
    Stretch,
}

/// Which picture of a file is meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Which {
    /// By its number in its part, from 1.
    Number(usize),
    /// By its alternative text or its name.
    Name(String),
}

/// A picture that is to be shown.
#[derive(Debug, Clone)]
pub struct New {
    /// The file.
    pub file: Found,
    /// For an SVG: the bitmap for programs that cannot show it.
    pub fallback: Option<Found>,
}

/// Where a picture stands.
struct Site {
    path: Vec<usize>,
    /// How long the way to the drawing around it is.
    frame: Option<usize>,
    /// Whether the drawing is this picture and nothing else.
    alone: bool,
    /// How long the way to the choice between two drawings is.
    choice: Option<usize>,
    /// Whether it is a picture in the older language.
    old: bool,
}

/// The pictures below an element, in order.
fn sites(root: &Element) -> Vec<Site> {
    #[derive(Clone, Copy, Default)]
    struct Around {
        frame: Option<usize>,
        choice: Option<usize>,
    }
    fn walk(e: &Element, around: Around, path: &mut Vec<usize>, out: &mut Vec<Site>) {
        for (i, child) in e.children.iter().enumerate() {
            let Some(child) = el(child) else { continue };
            path.push(i);
            let mut inner = around;
            match child.name.as_str() {
                // What was deleted, what stands in for older programs, and
                // what another program drew.
                "w:del" | "w:moveFrom" | "mc:Fallback" | "ve:Fallback" | "w:object" => {
                    path.pop();
                    continue;
                }
                "mc:AlternateContent" | "ve:AlternateContent" => inner.choice = Some(path.len()),
                "wp:inline" | "wp:anchor" => inner.frame = Some(path.len()),
                "w:txbxContent" => inner = Around::default(),
                "pic:pic" => out.push(Site {
                    path: path.clone(),
                    frame: around.frame,
                    alone: around.frame.is_some_and(|f| path.len() == f + 3),
                    choice: around.choice,
                    old: false,
                }),
                "v:imagedata" => out.push(Site {
                    path: path.clone(),
                    frame: None,
                    alone: false,
                    choice: around.choice,
                    old: true,
                }),
                _ => {}
            }
            walk(child, inner, path, out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(root, Around::default(), &mut Vec::new(), &mut out);
    out
}

/// Numbers the pictures of a part.
pub(crate) fn mark(root: &mut Element) {
    for (i, site) in sites(root).iter().enumerate() {
        if let Some(e) = at_mut(root, &site.path) {
            set_attr(e, IMAGE, (i + 1).to_string());
        }
    }
}

/// What says how a picture is called: its alternative text, its title and
/// its name.
fn words<'a>(root: &'a Element, site: &Site) -> [Option<&'a str>; 3] {
    let Some(e) = at(root, &site.path) else {
        return [None; 3];
    };
    let about = if site.old {
        let shape = at(root, &site.path[..site.path.len() - 1]);
        return [
            shape.and_then(|s| s.attr("alt")),
            e.attr("o:title"),
            shape.and_then(|s| s.attr("id")),
        ];
    } else if site.alone {
        site.frame
            .and_then(|f| at(root, &site.path[..f]))
            .and_then(|f| f.child("wp:docPr"))
    } else {
        e.child("pic:nvPicPr").and_then(|p| p.child("pic:cNvPr"))
    };
    ["descr", "title", "name"]
        .map(|key| about.and_then(|a| a.attr(key)))
        .map(|v| v.filter(|v| !v.trim().is_empty()))
}

/// The pictures of a part that a name means: those with this alternative
/// text or title, or else with this name.
fn called(root: &Element, name: &str) -> (Vec<Site>, Vec<Site>) {
    let (mut said, mut named) = (Vec::new(), Vec::new());
    for site in sites(root) {
        let [alt, title, own] = words(root, &site);
        let is = |v: Option<&str>| v.is_some_and(|v| v.trim() == name.trim());
        if is(alt) || is(title) {
            said.push(site);
        } else if is(own) {
            named.push(site);
        }
    }
    (said, named)
}

/// Puts another file into pictures: in one part, or in all of them if the
/// picture is called by a name.
pub(crate) fn exchange(
    graft: &mut Graft,
    which: &Which,
    part: Option<usize>,
    new: &New,
    (fit, alt): (Fit, Option<&str>),
) -> Result<(), Trouble> {
    let live = *graft.live;
    let parts: Vec<usize> = match (part, which) {
        (Some(part), _) => vec![part],
        (None, Which::Number(_)) => vec![0],
        (None, Which::Name(_)) => (0..live).collect(),
    };
    let mut found: Vec<(usize, Site)> = Vec::new();
    match which {
        Which::Number(number) => {
            let root = &graft.stories[parts[0]].root;
            let shown = number.to_string();
            let all = sites(root);
            let total = all.len();
            let mut there = all.into_iter().filter(|site| {
                at(root, &site.path).and_then(|e| e.attr(IMAGE)) == Some(shown.as_str())
            });
            let Some(site) = there.next() else {
                return Err(Trouble::hint(
                    format!("there is no picture {number}: {total} stand there"),
                    "\"hieratic inspect\" lists the pictures; they count from 1 in the file as it was handed over, in each header and footer on their own",
                ));
            };
            if there.next().is_some() {
                return Err(Trouble::hint(
                    format!("picture {number} is there several times: the placeholders repeat it"),
                    "write {{ name | picture }} into its alternative text in Word, and let the data name the file",
                ));
            }
            found.push((parts[0], site));
        }
        Which::Name(name) => {
            let mut named = Vec::new();
            for part in parts {
                let (said, own) = called(&graft.stories[part].root, name);
                found.extend(said.into_iter().map(|s| (part, s)));
                named.extend(own.into_iter().map(|s| (part, s)));
            }
            if found.is_empty() {
                found = named;
            }
            if found.is_empty() {
                let mut names: Vec<String> = Vec::new();
                for story in &graft.stories[..live] {
                    for site in sites(&story.root) {
                        let [alt, title, own] = words(&story.root, &site);
                        if let Some(word) = alt.or(title).or(own)
                            && !names.iter().any(|n| n == word)
                        {
                            names.push(word.to_owned());
                        }
                    }
                }
                return Err(Trouble::hint(
                    format!("the file has no picture \"{}\"", shorten(name)),
                    if names.is_empty() {
                        "it has no pictures at all".to_owned()
                    } else {
                        format!(
                            "a picture is called by its alternative text or its name; there are: {}",
                            listed(&names)
                        )
                    },
                ));
            }
        }
    }
    for (part, site) in found {
        place(graft, part, &site, new, fit, alt)?;
    }
    Ok(())
}

/// Shows the files that placeholders named, in the order the filler found
/// them.
pub(crate) fn fill(graft: &mut Graft, files: &[New]) -> Result<(), Trouble> {
    for part in 0..*graft.live {
        for site in sites(&graft.stories[part].root) {
            let Some(e) = at_mut(&mut graft.stories[part].root, &site.path) else {
                continue;
            };
            let file = e.attr(FILE).and_then(|n| n.parse::<usize>().ok());
            e.attrs.retain(|(k, _)| k != FILE);
            if let Some(new) = file.and_then(|i| files.get(i)) {
                place(graft, part, &site, new, Fit::Contain, None)?;
            }
        }
    }
    Ok(())
}

/// The width and the height a picture is drawn with in a frame, and what
/// is cut off at the left, the top, the right and the bottom, as shares.
fn fitted(new: &New, (w, h): (f64, f64), fit: Fit) -> ((f64, f64), [f64; 4]) {
    let whole = [0.0; 4];
    let (own_w, own_h) = new.file.1.size_pt();
    if !(w > 0.0 && h > 0.0 && own_w > 0.0 && own_h > 0.0) {
        return ((w, h), whole);
    }
    let (shape, own) = (w / h, own_w / own_h);
    // As good as the same shape.
    if fit == Fit::Stretch || (own / shape - 1.0).abs() < 0.005 {
        return ((w, h), whole);
    }
    match fit {
        Fit::Contain => {
            let scale = (w / own_w).min(h / own_h);
            ((own_w * scale, own_h * scale), whole)
        }
        _ if own > shape => {
            let cut = (1.0 - shape / own) / 2.0;
            ((w, h), [cut, 0.0, cut, 0.0])
        }
        _ => {
            let cut = (1.0 - own / shape) / 2.0;
            ((w, h), [0.0, cut, 0.0, cut])
        }
    }
}

fn number(e: Option<&Element>, key: &str) -> Option<f64> {
    let v: f64 = e?.attr(key)?.trim().parse().ok()?;
    (v.is_finite() && v > 0.0 && v < 1e9).then_some(v)
}

fn down<'a>(e: &'a mut Element, way: &[&str]) -> Option<&'a mut Element> {
    way.iter().try_fold(e, |e, name| child_mut(e, name))
}

fn whole(v: f64) -> String {
    format!("{}", v.round().max(1.0) as i64)
}

fn place(
    graft: &mut Graft,
    part: usize,
    site: &Site,
    new: &New,
    fit: Fit,
    alt: Option<&str>,
) -> Result<(), Trouble> {
    // The files: an SVG goes in next to a bitmap for older programs.
    let (bitmap, svg) = if new.file.1.format == Format::Svg {
        let (data, format) = match &new.fallback {
            Some((data, info)) => (data.clone(), info.format),
            None => (
                Arc::from(crate::picture::solid_png(1, 1, [0, 0, 0, 0])),
                Format::Png,
            ),
        };
        let svg = graft.picture(part, &new.file.0, Format::Svg)?;
        (graft.picture(part, &data, format)?, Some(svg))
    } else {
        (graft.picture(part, &new.file.0, new.file.1.format)?, None)
    };
    let lost = || Trouble::new("the picture cannot be found any more");
    let root = &graft.stories[part].root;
    let was = {
        let e = at(root, &site.path).ok_or_else(lost)?;
        let id = if site.old {
            e.attr("r:id")
        } else {
            e.child("pic:blipFill")
                .and_then(|b| b.child("a:blip"))
                .and_then(|b| b.attr("r:embed"))
        };
        id.map(str::to_owned)
    };
    // The same picture for older programs stands beside it.
    let mut twins: Vec<String> = Vec::new();
    if let (Some(way), Some(was)) = (site.choice, &was) {
        let target = graft.leads_to(part, was)?;
        let mut ids = Vec::new();
        if let Some(around) = at(&graft.stories[part].root, &site.path[..way]) {
            for e in around.descendants("v:imagedata") {
                ids.extend(e.attr("r:id").map(str::to_owned));
            }
        }
        for id in ids {
            if target.is_some() && graft.leads_to(part, &id)? == target {
                twins.push(id);
            }
        }
    }
    let story = &mut graft.stories[part];
    story.touched = true;
    if !twins.is_empty()
        && let Some(around) = site
            .choice
            .and_then(|way| at_mut(&mut story.root, &site.path[..way]))
    {
        crate::template::each_mut(around, &mut |e| {
            if e.name == "v:imagedata"
                && e.attr("r:id")
                    .is_some_and(|id| twins.iter().any(|t| t == id))
            {
                set_attr(e, "r:id", bitmap.clone());
            }
        });
    }
    if site.old {
        let shape = at_mut(&mut story.root, &site.path[..site.path.len() - 1]).ok_or_else(lost)?;
        let style = shape.attr("style").unwrap_or_default().to_owned();
        let side = |key: &str| style_length(&style, key);
        let mut cuts = [0.0; 4];
        if let (Some(w), Some(h)) = (side("width"), side("height")) {
            let (size, cut) = fitted(new, (w, h), fit);
            cuts = cut;
            if size != (w, h) {
                set_attr(shape, "style", with_size(&style, size));
            }
        }
        if let Some(alt) = alt {
            set_attr(shape, "alt", alt.to_owned());
        }
        let e = at_mut(&mut story.root, &site.path).ok_or_else(lost)?;
        e.attrs.retain(|(k, _)| {
            !matches!(
                k.as_str(),
                "cropleft" | "croptop" | "cropright" | "cropbottom" | "o:href" | "r:href"
            )
        });
        for (key, cut) in ["cropleft", "croptop", "cropright", "cropbottom"]
            .iter()
            .zip(cuts)
        {
            if cut > 0.0 {
                // In shares of 65536.
                set_attr(e, key, format!("{}f", (cut * 65536.0).round() as i64));
            }
        }
        set_attr(e, "r:id", bitmap);
        return Ok(());
    }

    let frame_size = site
        .frame
        .filter(|_| site.alone)
        .and_then(|f| at(&story.root, &site.path[..f]))
        .map(|f| f.child("wp:extent"));
    let pic = at(&story.root, &site.path).ok_or_else(lost)?;
    let own_size = pic
        .child("pic:spPr")
        .and_then(|s| s.child("a:xfrm"))
        .and_then(|x| x.child("a:ext"));
    let size_of = |e: Option<&Element>| Some((number(e, "cx")?, number(e, "cy")?));
    let size = frame_size.and_then(size_of).or(size_of(own_size));
    let (new_size, cuts) = match size {
        Some(size) => fitted(new, size, fit),
        None => ((0.0, 0.0), [0.0; 4]),
    };
    let resized = size.filter(|size| *size != new_size);

    let pic = at_mut(&mut story.root, &site.path).ok_or_else(lost)?;
    let fill = child_mut(pic, "pic:blipFill").ok_or_else(lost)?;
    fill.children
        .retain(|n| el(n).is_none_or(|e| e.name != "a:srcRect"));
    if child_mut(fill, "a:blip").is_none() {
        fill.children.insert(0, empty("a:blip"));
    }
    if cuts.iter().any(|c| *c > 0.0) {
        let mut rect = Element {
            name: "a:srcRect".into(),
            ..Element::default()
        };
        for (key, cut) in ["l", "t", "r", "b"].iter().zip(cuts) {
            // Thousandths of a percent.
            set_attr(
                &mut rect,
                key,
                format!("{}", (cut * 100_000.0).round() as i64),
            );
        }
        let to = fill
            .children
            .iter()
            .position(|n| el(n).is_some_and(|e| e.name == "a:blip"))
            .map_or(0, |i| i + 1);
        fill.children.insert(to, Node::Element(rect));
    }
    if let Some(blip) = child_mut(fill, "a:blip") {
        blip.attrs.retain(|(k, _)| k != "r:link");
        set_attr(blip, "r:embed", bitmap);
        // Other forms of the old picture: an SVG, the state before an
        // effect.
        blip.children
            .retain(|n| el(n).is_none_or(|e| e.name != "a:extLst"));
        if let Some(svg) = svg {
            blip.children.push(svg_blip(svg));
        }
    }
    if let Some(old) = resized
        && let Some(xfrm) = down(pic, &["pic:spPr", "a:xfrm"])
    {
        if !site.alone
            && let Some(off) = child_mut(xfrm, "a:off")
        {
            // In the middle of where the old one stood.
            for (key, by) in [("x", old.0 - new_size.0), ("y", old.1 - new_size.1)] {
                let from = off
                    .attr(key)
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite() && v.abs() < 1e9)
                    .unwrap_or(0.0);
                set_attr(off, key, format!("{}", (from + by / 2.0).round() as i64));
            }
        }
        if let Some(ext) = child_mut(xfrm, "a:ext") {
            set_attr(ext, "cx", whole(new_size.0));
            set_attr(ext, "cy", whole(new_size.1));
        }
    }
    let about = if site.alone {
        let frame = site
            .frame
            .and_then(|f| at_mut(&mut story.root, &site.path[..f]))
            .ok_or_else(lost)?;
        if resized.is_some() {
            // Sizes as shares of the page would win.
            frame.children.retain(|n| {
                el(n).is_none_or(|e| !matches!(e.name.as_str(), "wp14:sizeRelH" | "wp14:sizeRelV"))
            });
            if let Some(extent) = child_mut(frame, "wp:extent") {
                set_attr(extent, "cx", whole(new_size.0));
                set_attr(extent, "cy", whole(new_size.1));
            }
        }
        child_mut(frame, "wp:docPr")
    } else {
        let pic = at_mut(&mut story.root, &site.path).ok_or_else(lost)?;
        down(pic, &["pic:nvPicPr", "pic:cNvPr"])
    };
    if let (Some(about), Some(alt)) = (about, alt) {
        set_attr(about, "descr", alt.to_owned());
        // It is not passed over any more.
        let decorative = |e: &Element| !e.descendants("adec:decorative").is_empty();
        if let Some(list) = child_mut(about, "a:extLst") {
            list.children
                .retain(|n| el(n).is_none_or(|e| !decorative(e)));
        }
        about
            .children
            .retain(|n| el(n).is_none_or(|e| e.name != "a:extLst" || !e.children.is_empty()));
    }
    Ok(())
}

fn svg_blip(id: String) -> Node {
    let mut blip = Element {
        name: "asvg:svgBlip".into(),
        ..Element::default()
    };
    set_attr(
        &mut blip,
        "xmlns:asvg",
        "http://schemas.microsoft.com/office/drawing/2016/SVG/main".into(),
    );
    set_attr(&mut blip, "r:embed", id);
    let mut ext = Element {
        name: "a:ext".into(),
        children: vec![Node::Element(blip)],
        ..Element::default()
    };
    set_attr(
        &mut ext,
        "uri",
        "{96DAC541-7B7A-43D3-8B79-37D633B846F1}".into(),
    );
    Node::Element(Element {
        name: "a:extLst".into(),
        children: vec![Node::Element(ext)],
        ..Element::default()
    })
}

/// A length in the style of an old drawing, in points.
fn style_length(style: &str, key: &str) -> Option<f64> {
    let value = style.split(';').find_map(|pair| {
        let (name, value) = pair.split_once(':')?;
        (name.trim() == key).then(|| value.trim())
    })?;
    let digits = value
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(value.len());
    let n: f64 = value[..digits].parse().ok()?;
    let unit = match &value[digits..] {
        "pt" => 1.0,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 7.2 / 2.54,
        "px" | "" => 0.75,
        "pc" => 12.0,
        _ => return None,
    };
    (n.is_finite() && n > 0.0 && n < 1e6).then_some(n * unit)
}

fn with_size(style: &str, (w, h): (f64, f64)) -> String {
    let mut out: Vec<String> = style
        .split(';')
        .filter(|pair| {
            let name = pair.split(':').next().unwrap_or_default().trim();
            !matches!(
                name,
                "" | "width" | "height" | "mso-width-percent" | "mso-height-percent"
            )
        })
        .map(str::to_owned)
        .collect();
    out.push(format!("width:{w:.2}pt"));
    out.push(format!("height:{h:.2}pt"));
    out.join(";")
}

/// What `inspect` says of the pictures of a part.
pub(crate) fn describe(
    root: &Element,
    part: &str,
    block_of: &dyn Fn(&[usize]) -> Option<usize>,
    out: &mut Vec<Value>,
    most: usize,
) {
    for (i, site) in sites(root).iter().enumerate() {
        if out.len() >= most {
            return;
        }
        let mut entry = serde_json::Map::new();
        entry.insert("image".into(), json!(i + 1));
        entry.insert("in".into(), json!(part));
        if let Some(block) = block_of(&site.path) {
            entry.insert("block".into(), json!(block));
        }
        let [alt, title, name] = words(root, site);
        for (key, value) in [("alt", alt.or(title)), ("name", name)] {
            if let Some(value) = value {
                entry.insert(key.into(), json!(cut(value)));
            }
        }
        let size = if site.old {
            let style = at(root, &site.path[..site.path.len() - 1])
                .and_then(|s| s.attr("style"))
                .unwrap_or_default();
            style_length(style, "width").zip(style_length(style, "height"))
        } else if site.alone {
            let extent = site
                .frame
                .and_then(|f| at(root, &site.path[..f]))
                .and_then(|f| f.child("wp:extent"));
            number(extent, "cx")
                .zip(number(extent, "cy"))
                .map(|(w, h)| (w / 12_700.0, h / 12_700.0))
        } else {
            None
        };
        if let Some((w, h)) = size {
            let mm = |pt: f64| format!("{:.1}mm", pt * 25.4 / 72.0);
            entry.insert("width".into(), json!(mm(w)));
            entry.insert("height".into(), json!(mm(h)));
        }
        out.push(Value::Object(entry));
    }
}

/// Takes `picture` off the end of what stands between the braces of a
/// placeholder; `None` if it is not there.
pub(crate) fn asked(name: &str) -> Option<&str> {
    let (value, last) = name.rsplit_once('|')?;
    (last.trim() == "picture").then(|| value.trim())
}

/// Names the picture below a drawing that is to show a file. Says whether
/// there is one.
pub(crate) fn name_file(drawing: &mut Element, index: usize) -> bool {
    for child in drawing.children.iter_mut().filter_map(el_mut) {
        if matches!(child.name.as_str(), "pic:pic" | "v:imagedata") {
            set_attr(child, FILE, index.to_string());
            return true;
        }
        if child.name != "w:txbxContent" && name_file(child, index) {
            return true;
        }
    }
    false
}
