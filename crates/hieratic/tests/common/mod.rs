//! Reads a DOCX back and checks that its parts fit together. Used by all
//! tests that look at a finished file.
#![allow(dead_code)]

pub mod fonts;
pub mod raw;

use std::collections::{BTreeMap, BTreeSet};

use hieratic::xml::{Element, Node, XmlLimits, parse_bytes};
use hieratic::zip::{ZipLimits, read};

/// A DOCX read back into memory.
pub struct Package {
    pub parts: BTreeMap<String, Vec<u8>>,
}

/// The order of the children of some elements, as the schema of the file
/// format demands it. Word refuses or repairs files that get it wrong.
const ORDERS: &[(&str, &[&str])] = &[
    (
        "wps:wsp",
        &[
            "wps:cNvPr",
            "wps:cNvSpPr",
            "wps:cNvCnPr",
            "wps:spPr",
            "wps:txbx",
            "wps:bodyPr",
        ],
    ),
    (
        "wps:spPr",
        &[
            "a:xfrm",
            "a:custGeom",
            "a:prstGeom",
            "a:noFill",
            "a:solidFill",
            "a:gradFill",
            "a:blipFill",
            "a:pattFill",
            "a:ln",
            "a:effectLst",
            "a:scene3d",
        ],
    ),
    (
        "a:ln",
        &[
            "a:noFill",
            "a:solidFill",
            "a:gradFill",
            "a:prstDash",
            "a:custDash",
            "a:round",
            "a:bevel",
            "a:miter",
            "a:headEnd",
            "a:tailEnd",
        ],
    ),
    ("a:xfrm", &["a:off", "a:ext", "a:chOff", "a:chExt"]),
    ("wp:docPr", &["a:hlinkClick", "a:extLst"]),
    ("wps:cNvPr", &["a:hlinkClick", "a:extLst"]),
    ("wpg:cNvPr", &["a:hlinkClick", "a:extLst"]),
    ("pic:cNvPr", &["a:hlinkClick", "a:extLst"]),
    (
        "m:rPr",
        &["m:lit", "m:nor", "m:scr", "m:sty", "m:brk", "m:aln"],
    ),
    ("m:r", &["m:rPr", "w:rPr", "m:t"]),
    ("m:fPr", &["m:type", "m:ctrlPr"]),
    ("m:f", &["m:fPr", "m:num", "m:den"]),
    ("m:radPr", &["m:degHide", "m:ctrlPr"]),
    ("m:rad", &["m:radPr", "m:deg", "m:e"]),
    (
        "m:naryPr",
        &[
            "m:chr",
            "m:limLoc",
            "m:grow",
            "m:subHide",
            "m:supHide",
            "m:ctrlPr",
        ],
    ),
    ("m:nary", &["m:naryPr", "m:sub", "m:sup", "m:e"]),
    (
        "m:dPr",
        &[
            "m:begChr", "m:sepChr", "m:endChr", "m:grow", "m:shp", "m:ctrlPr",
        ],
    ),
    ("m:d", &["m:dPr", "m:e"]),
    ("m:accPr", &["m:chr", "m:ctrlPr"]),
    ("m:acc", &["m:accPr", "m:e"]),
    ("m:barPr", &["m:pos", "m:ctrlPr"]),
    ("m:bar", &["m:barPr", "m:e"]),
    (
        "m:boxPr",
        &[
            "m:opEmu",
            "m:noBreak",
            "m:diff",
            "m:brk",
            "m:aln",
            "m:ctrlPr",
        ],
    ),
    ("m:box", &["m:boxPr", "m:e"]),
    (
        "m:borderBoxPr",
        &[
            "m:hideTop",
            "m:hideBot",
            "m:hideLeft",
            "m:hideRight",
            "m:strikeH",
            "m:strikeV",
            "m:strikeBLTR",
            "m:strikeTLBR",
            "m:ctrlPr",
        ],
    ),
    ("m:borderBox", &["m:borderBoxPr", "m:e"]),
    ("m:groupChrPr", &["m:chr", "m:pos", "m:vertJc", "m:ctrlPr"]),
    ("m:groupChr", &["m:groupChrPr", "m:e"]),
    ("m:funcPr", &["m:ctrlPr"]),
    ("m:func", &["m:funcPr", "m:fName", "m:e"]),
    ("m:limLow", &["m:limLowPr", "m:e", "m:lim"]),
    ("m:limUpp", &["m:limUppPr", "m:e", "m:lim"]),
    ("m:sSub", &["m:sSubPr", "m:e", "m:sub"]),
    ("m:sSup", &["m:sSupPr", "m:e", "m:sup"]),
    ("m:sSubSup", &["m:sSubSupPr", "m:e", "m:sub", "m:sup"]),
    (
        "m:phantPr",
        &[
            "m:show",
            "m:zeroWid",
            "m:zeroAsc",
            "m:zeroDesc",
            "m:transp",
            "m:ctrlPr",
        ],
    ),
    ("m:phant", &["m:phantPr", "m:e"]),
    (
        "m:eqArrPr",
        &[
            "m:baseJc",
            "m:maxDist",
            "m:objDist",
            "m:rSpRule",
            "m:rSp",
            "m:ctrlPr",
        ],
    ),
    ("m:eqArr", &["m:eqArrPr", "m:e"]),
    (
        "m:mPr",
        &[
            "m:baseJc",
            "m:plcHide",
            "m:rSpRule",
            "m:cGpRule",
            "m:rSp",
            "m:cSp",
            "m:cGp",
            "m:mcs",
            "m:ctrlPr",
        ],
    ),
    ("m:m", &["m:mPr", "m:mr"]),
    ("m:mr", &["m:e"]),
    ("m:mc", &["m:mcPr"]),
    ("m:mcPr", &["m:count", "m:mcJc"]),
    ("m:oMathPara", &["m:oMathParaPr", "m:oMath"]),
    (
        "w:pPr",
        &[
            "w:pStyle",
            "w:keepNext",
            "w:keepLines",
            "w:pageBreakBefore",
            "w:framePr",
            "w:widowControl",
            "w:numPr",
            "w:suppressLineNumbers",
            "w:pBdr",
            "w:shd",
            "w:tabs",
            "w:suppressAutoHyphens",
            "w:kinsoku",
            "w:wordWrap",
            "w:overflowPunct",
            "w:topLinePunct",
            "w:autoSpaceDE",
            "w:autoSpaceDN",
            "w:bidi",
            "w:adjustRightInd",
            "w:snapToGrid",
            "w:spacing",
            "w:ind",
            "w:contextualSpacing",
            "w:mirrorIndents",
            "w:suppressOverlap",
            "w:jc",
            "w:textDirection",
            "w:textAlignment",
            "w:textboxTightWrap",
            "w:outlineLvl",
            "w:divId",
            "w:cnfStyle",
            "w:rPr",
            "w:sectPr",
            "w:pPrChange",
        ],
    ),
    (
        "w:rPr",
        &[
            "w:ins",
            "w:del",
            "w:moveFrom",
            "w:moveTo",
            "w:rStyle",
            "w:rFonts",
            "w:b",
            "w:bCs",
            "w:i",
            "w:iCs",
            "w:caps",
            "w:smallCaps",
            "w:strike",
            "w:dstrike",
            "w:outline",
            "w:shadow",
            "w:emboss",
            "w:imprint",
            "w:noProof",
            "w:snapToGrid",
            "w:vanish",
            "w:webHidden",
            "w:color",
            "w:spacing",
            "w:w",
            "w:kern",
            "w:position",
            "w:sz",
            "w:szCs",
            "w:highlight",
            "w:u",
            "w:effect",
            "w:bdr",
            "w:shd",
            "w:fitText",
            "w:vertAlign",
            "w:rtl",
            "w:cs",
            "w:em",
            "w:lang",
            "w:eastAsianLayout",
            "w:specVanish",
            "w:oMath",
            "w14:textOutline",
            "w14:textFill",
            "w14:ligatures",
            "w14:numForm",
            "w14:numSpacing",
            "w14:stylisticSets",
            "w14:cntxtAlts",
            "w:rPrChange",
        ],
    ),
    (
        "w:tblPr",
        &[
            "w:tblStyle",
            "w:tblpPr",
            "w:tblOverlap",
            "w:bidiVisual",
            "w:tblStyleRowBandSize",
            "w:tblStyleColBandSize",
            "w:tblW",
            "w:jc",
            "w:tblCellSpacing",
            "w:tblInd",
            "w:tblBorders",
            "w:shd",
            "w:tblLayout",
            "w:tblCellMar",
            "w:tblLook",
            "w:tblCaption",
            "w:tblDescription",
            "w:tblPrChange",
        ],
    ),
    (
        "w:tcPr",
        &[
            "w:cnfStyle",
            "w:tcW",
            "w:gridSpan",
            "w:hMerge",
            "w:vMerge",
            "w:tcBorders",
            "w:shd",
            "w:noWrap",
            "w:tcMar",
            "w:textDirection",
            "w:tcFitText",
            "w:vAlign",
            "w:hideMark",
            "w:cellIns",
            "w:cellDel",
            "w:cellMerge",
            "w:tcPrChange",
        ],
    ),
    (
        "w:sectPr",
        &[
            "w:headerReference",
            "w:footerReference",
            "w:footnotePr",
            "w:endnotePr",
            "w:type",
            "w:pgSz",
            "w:pgMar",
            "w:paperSrc",
            "w:pgBorders",
            "w:lnNumType",
            "w:pgNumType",
            "w:cols",
            "w:formProt",
            "w:vAlign",
            "w:noEndnote",
            "w:titlePg",
            "w:textDirection",
            "w:bidi",
            "w:rtlGutter",
            "w:docGrid",
        ],
    ),
    (
        "w:pBdr",
        &[
            "w:top",
            "w:left",
            "w:bottom",
            "w:right",
            "w:between",
            "w:bar",
        ],
    ),
    (
        "w:tblBorders",
        &[
            "w:top",
            "w:left",
            "w:start",
            "w:bottom",
            "w:right",
            "w:end",
            "w:insideH",
            "w:insideV",
        ],
    ),
    (
        "w:tcBorders",
        &[
            "w:top",
            "w:left",
            "w:start",
            "w:bottom",
            "w:right",
            "w:end",
            "w:insideH",
            "w:insideV",
            "w:tl2br",
            "w:tr2bl",
        ],
    ),
    (
        "w:tcMar",
        &["w:top", "w:left", "w:start", "w:bottom", "w:right", "w:end"],
    ),
    (
        "w:tblCellMar",
        &["w:top", "w:left", "w:start", "w:bottom", "w:right", "w:end"],
    ),
    ("w:pgBorders", &["w:top", "w:left", "w:bottom", "w:right"]),
    (
        "w:style",
        &[
            "w:name",
            "w:aliases",
            "w:basedOn",
            "w:next",
            "w:link",
            "w:autoRedefine",
            "w:hidden",
            "w:uiPriority",
            "w:semiHidden",
            "w:unhideWhenUsed",
            "w:qFormat",
            "w:locked",
            "w:personal",
            "w:personalCompose",
            "w:personalReply",
            "w:rsid",
            "w:pPr",
            "w:rPr",
            "w:tblPr",
            "w:trPr",
            "w:tcPr",
            "w:tblStylePr",
        ],
    ),
    (
        "w:lvl",
        &[
            "w:start",
            "w:numFmt",
            "mc:AlternateContent",
            "w:lvlRestart",
            "w:pStyle",
            "w:isLgl",
            "w:suff",
            "w:lvlText",
            "w:lvlPicBulletId",
            "w:legacy",
            "w:lvlJc",
            "w:pPr",
            "w:rPr",
        ],
    ),
    ("w:numPr", &["w:ilvl", "w:numId", "w:ins"]),
    ("w:tbl", &["w:tblPr", "w:tblGrid", "w:tr", "w:sdt"]),
    (
        "wp:inline",
        &[
            "wp:extent",
            "wp:effectExtent",
            "wp:docPr",
            "wp:cNvGraphicFramePr",
            "a:graphic",
        ],
    ),
    (
        "wp:anchor",
        &[
            "wp:simplePos",
            "wp:positionH",
            "wp:positionV",
            "wp:extent",
            "wp:effectExtent",
            "wp:wrapNone",
            "wp:wrapSquare",
            "wp:wrapTight",
            "wp:wrapThrough",
            "wp:wrapTopAndBottom",
            "wp:docPr",
            "wp:cNvGraphicFramePr",
            "a:graphic",
        ],
    ),
    ("pic:pic", &["pic:nvPicPr", "pic:blipFill", "pic:spPr"]),
    ("pic:blipFill", &["a:blip", "a:srcRect", "a:stretch"]),
    ("pic:spPr", &["a:xfrm", "a:prstGeom", "a:ln"]),
    ("w:tr", &["w:tblPrEx", "w:trPr", "w:tc"]),
    (
        "w:settings",
        &[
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
            "w:evenAndOddHeaders",
            "w:bookFoldRevPrinting",
            "w:bookFoldPrinting",
            "w:bookFoldPrintingSheets",
            "w:drawingGridHorizontalSpacing",
            "w:drawingGridVerticalSpacing",
            "w:displayHorizontalDrawingGridEvery",
            "w:displayVerticalDrawingGridEvery",
            "w:doNotUseMarginsForDrawingGridOrigin",
            "w:drawingGridHorizontalOrigin",
            "w:drawingGridVerticalOrigin",
            "w:doNotShadeFormData",
            "w:noPunctuationKerning",
            "w:characterSpacingControl",
            "w:printTwoOnOne",
            "w:strictFirstAndLastChars",
            "w:noLineBreaksAfter",
            "w:noLineBreaksBefore",
            "w:savePreviewPicture",
            "w:doNotValidateAgainstSchema",
            "w:saveInvalidXml",
            "w:ignoreMixedContent",
            "w:alwaysShowPlaceholderText",
            "w:doNotDemarcateInvalidXml",
            "w:saveXmlDataOnly",
            "w:useXSLTWhenSaving",
            "w:saveThroughXslt",
            "w:showXMLTags",
            "w:alwaysMergeEmptyNamespace",
            "w:updateFields",
            "w:hdrShapeDefaults",
            "w:footnotePr",
            "w:endnotePr",
            "w:compat",
            "w:docVars",
            "w:rsids",
            "m:mathPr",
            "w:attachedSchema",
            "w:themeFontLang",
            "w:clrSchemeMapping",
            "w:doNotIncludeSubdocsInStats",
            "w:doNotAutoCompressPictures",
            "w:forceUpgrade",
            "w:captions",
            "w:readModeInkLockDown",
            "w:smartTagType",
            "sl:schemaLibrary",
            "w:shapeDefaults",
            "w:doNotEmbedSmartTags",
            "w:decimalSymbol",
            "w:listSeparator",
        ],
    ),
];

fn walk<'a>(e: &'a Element, f: &mut impl FnMut(&'a Element)) {
    f(e);
    for child in e.elements() {
        walk(child, f);
    }
}

/// Takes out the copies of what is drawn on a canvas.
fn without_copies(e: &mut Element) {
    let canvas = e
        .child("mc:Choice")
        .is_some_and(|c| c.attr("Requires") == Some("wpc"));
    if canvas {
        assert!(
            e.child("mc:Fallback").is_some(),
            "a canvas has no copy for programs that do not know it"
        );
        e.children
            .retain(|n| !matches!(n, Node::Element(e) if e.name == "mc:Fallback"));
    }
    for n in &mut e.children {
        if let Node::Element(e) = n {
            without_copies(e);
        }
    }
}

impl Package {
    /// Unpacks a DOCX. Panics if it is not a sound archive.
    pub fn open(bytes: &[u8]) -> Self {
        let entries = read(bytes, ZipLimits::default()).expect("the file is a ZIP archive");
        Self {
            parts: entries.into_iter().map(|e| (e.name, e.data)).collect(),
        }
    }

    /// The XML of a part.
    pub fn xml(&self, name: &str) -> Element {
        let data = self
            .parts
            .get(name)
            .unwrap_or_else(|| panic!("no part {name}"));
        parse_bytes(data, XmlLimits::default()).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// The main document.
    ///
    /// What is drawn on a canvas is there once: the copy for programs that
    /// know no canvas is left out.
    pub fn document(&self) -> Element {
        let mut root = self.xml("word/document.xml");
        without_copies(&mut root);
        root
    }

    /// A part as it is written.
    pub fn raw(&self, name: &str) -> String {
        String::from_utf8(self.parts[name].clone()).expect("UTF-8")
    }

    /// The text of the paragraphs of the main document.
    pub fn paragraphs(&self) -> Vec<String> {
        self.document()
            .descendants("w:p")
            .iter()
            .map(|p| p.descendants("w:t").iter().map(|t| t.text()).collect())
            .collect()
    }

    /// All text of the main document, paragraphs joined by line breaks.
    pub fn text(&self) -> String {
        self.paragraphs().join("\n")
    }

    /// Checks that the parts of the package fit together. Gives a list of
    /// everything that is wrong.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut roots: BTreeMap<&str, Element> = BTreeMap::new();
        for (name, data) in &self.parts {
            if name.ends_with(".xml") || name.ends_with(".rels") {
                match parse_bytes(data, XmlLimits::default()) {
                    Ok(root) => {
                        roots.insert(name, root);
                    }
                    Err(e) => out.push(format!("{name}: not well-formed: {e}")),
                }
            }
        }
        // Content types cover every part.
        if let Some(types) = roots.get("[Content_Types].xml") {
            let defaults: BTreeSet<&str> = types
                .elements()
                .filter(|e| e.name == "Default")
                .filter_map(|e| e.attr("Extension"))
                .collect();
            let overrides: BTreeSet<&str> = types
                .elements()
                .filter(|e| e.name == "Override")
                .filter_map(|e| e.attr("PartName"))
                .collect();
            for name in self.parts.keys() {
                if name == "[Content_Types].xml" {
                    continue;
                }
                let ext = name.rsplit('.').next().unwrap_or("");
                let path = format!("/{name}");
                if !overrides.contains(path.as_str()) && !defaults.contains(ext) {
                    out.push(format!("{name}: no content type"));
                }
                // Data of other programs is plain XML, as Word writes it.
                let data = name.starts_with("customXml/item") && !name.contains("Props");
                if ext == "xml" && !data && !overrides.contains(path.as_str()) {
                    out.push(format!("{name}: an XML part without an override"));
                }
            }
            for o in &overrides {
                if !self.parts.contains_key(o.trim_start_matches('/')) {
                    out.push(format!("content type for a part that is missing: {o}"));
                }
            }
        } else {
            out.push("no [Content_Types].xml".into());
        }
        // Relationships point at parts that exist, and every r:id is known.
        for (name, root) in &roots {
            if !name.ends_with(".rels") {
                continue;
            }
            // word/_rels/document.xml.rels belongs to word/document.xml.
            let (dir, file) = name
                .rsplit_once("/_rels/")
                .unwrap_or(("", name.trim_start_matches("_rels/")));
            let owner = if dir.is_empty() {
                file.trim_end_matches(".rels").to_owned()
            } else {
                format!("{dir}/{}", file.trim_end_matches(".rels"))
            };
            let mut ids = BTreeSet::new();
            for r in root.elements() {
                let id = r.attr("Id").unwrap_or("");
                if !ids.insert(id) {
                    out.push(format!("{name}: the relationship {id} is there twice"));
                }
                if r.attr("TargetMode") == Some("External") {
                    continue;
                }
                let target = r.attr("Target").unwrap_or("");
                let full = if dir.is_empty() {
                    target.to_owned()
                } else if let Some(up) = target.strip_prefix("../") {
                    match dir.rsplit_once('/') {
                        Some((above, _)) => format!("{above}/{up}"),
                        None => up.to_owned(),
                    }
                } else {
                    format!("{dir}/{target}")
                };
                if !self.parts.contains_key(&full) {
                    out.push(format!("{name}: {id} points at {full}, which is missing"));
                }
            }
            if !owner.is_empty() {
                if let Some(part) = roots.get(owner.as_str()) {
                    walk(part, &mut |e| {
                        for (k, v) in &e.attrs {
                            if (k == "r:id" || k == "r:embed" || k == "r:link")
                                && !ids.contains(v.as_str())
                            {
                                out.push(format!(
                                    "{owner}: {} uses the unknown relationship {v}",
                                    e.name
                                ));
                            }
                        }
                    });
                } else {
                    out.push(format!("{name}: relationships of a part that is missing"));
                }
            }
        }
        // Parts that use relationships have a relationships part.
        for (name, root) in &roots {
            if name.ends_with(".rels") {
                continue;
            }
            let mut uses = false;
            walk(root, &mut |e| {
                uses |= e.attrs.iter().any(|(k, _)| k == "r:id" || k == "r:embed");
            });
            let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));
            let rels = if dir.is_empty() {
                format!("_rels/{file}.rels")
            } else {
                format!("{dir}/_rels/{file}.rels")
            };
            if uses && !self.parts.contains_key(&rels) {
                out.push(format!("{name}: uses relationships but has no {rels}"));
            }
        }
        // Styles, numbering and bookmarks that are used exist.
        let mut style_ids: BTreeMap<String, String> = BTreeMap::new();
        if let Some(styles) = roots.get("word/styles.xml") {
            for s in styles.elements().filter(|e| e.name == "w:style") {
                let id = s.attr("w:styleId").unwrap_or("").to_owned();
                let kind = s.attr("w:type").unwrap_or("").to_owned();
                if style_ids.insert(id.clone(), kind).is_some() {
                    out.push(format!("styles: the style {id} is there twice"));
                }
            }
            for s in styles.elements().filter(|e| e.name == "w:style") {
                for key in ["w:basedOn", "w:next", "w:link"] {
                    if let Some(v) = s.child(key).and_then(|e| e.attr("w:val"))
                        && !style_ids.contains_key(v)
                    {
                        out.push(format!("styles: {key} names the unknown style {v}"));
                    }
                }
            }
        } else {
            out.push("no word/styles.xml".into());
        }
        let mut num_ids = BTreeSet::new();
        num_ids.insert("0".to_owned());
        if let Some(numbering) = roots.get("word/numbering.xml") {
            let abstracts: BTreeSet<&str> = numbering
                .elements()
                .filter(|e| e.name == "w:abstractNum")
                .filter_map(|e| e.attr("w:abstractNumId"))
                .collect();
            for n in numbering.elements().filter(|e| e.name == "w:num") {
                // Word shows no marks of a level that only begins anew beside
                // one the list brings itself.
                let over: Vec<bool> = n
                    .elements()
                    .filter(|e| e.name == "w:lvlOverride")
                    .map(|e| e.elements().any(|l| l.name == "w:lvl"))
                    .collect();
                if over.contains(&true) && over.contains(&false) {
                    out.push("word/numbering.xml: a list brings only some of its levels".into());
                }
                num_ids.insert(n.attr("w:numId").unwrap_or("").to_owned());
                let a = n
                    .child("w:abstractNumId")
                    .and_then(|e| e.attr("w:val"))
                    .unwrap_or("");
                if !abstracts.contains(a) {
                    out.push(format!("numbering: the unknown definition {a}"));
                }
            }
            for a in numbering.elements().filter(|e| e.name == "w:abstractNum") {
                if a.elements().filter(|e| e.name == "w:lvl").count() != 9 {
                    out.push("numbering: a definition without nine levels".into());
                }
            }
        }
        let mut bookmark_ids = BTreeSet::new();
        // Bookmarks are known across the parts: a link in the text may
        // lead into a footnote.
        let mut bookmarks = BTreeSet::new();
        let mut anchors = Vec::new();
        for (name, root) in &roots {
            if !name.starts_with("word/") || name.ends_with(".rels") {
                continue;
            }
            let mut starts = Vec::new();
            let mut ends = Vec::new();
            let mut once = root.clone();
            without_copies(&mut once);
            walk(&once, &mut |e| {
                let val = e.attr("w:val").unwrap_or("");
                match e.name.as_str() {
                    "w:pStyle" | "w:rStyle" | "w:tblStyle"
                        if *name != "word/styles.xml" || true =>
                    {
                        let want = match e.name.as_str() {
                            "w:pStyle" => "paragraph",
                            "w:rStyle" => "character",
                            _ => "table",
                        };
                        match style_ids.get(val) {
                            Some(kind) if kind == want => {}
                            Some(kind) => {
                                out.push(format!("{name}: {} uses the {kind} style {val}", e.name))
                            }
                            None => {
                                out.push(format!("{name}: {} uses the unknown style {val}", e.name))
                            }
                        }
                    }
                    "w:numId" => {
                        if !num_ids.contains(val) {
                            out.push(format!("{name}: the unknown list {val}"));
                        }
                    }
                    "w:bookmarkStart" => {
                        let id = e.attr("w:id").unwrap_or("").to_owned();
                        let bname = e.attr("w:name").unwrap_or("").to_owned();
                        let ok = bname.chars().count() <= 40
                            && bname
                                .chars()
                                .next()
                                .is_some_and(|c| c.is_alphabetic() || c == '_')
                            && bname.chars().all(|c| c.is_alphanumeric() || c == '_');
                        if !ok {
                            out.push(format!(
                                "{name}: Word does not accept the bookmark name {bname}"
                            ));
                        }
                        if !bookmarks.insert(bname.to_lowercase()) {
                            out.push(format!("{name}: the bookmark {bname} is there twice"));
                        }
                        starts.push(id);
                    }
                    "w:bookmarkEnd" => ends.push(e.attr("w:id").unwrap_or("").to_owned()),
                    "w:hyperlink" => {
                        if let Some(a) = e.attr("w:anchor") {
                            anchors.push((*name, a.to_lowercase()));
                        }
                    }
                    // Fields that point at a bookmark.
                    "w:instrText" => {
                        let code = e.text();
                        let mut words = code.split_whitespace();
                        if matches!(words.next(), Some("REF" | "PAGEREF"))
                            && let Some(target) = words.next()
                        {
                            anchors.push((*name, target.to_lowercase()));
                        }
                    }
                    "w:tc" => {
                        if !ends_in_paragraph(e) {
                            out.push(format!(
                                "{name}: a table cell does not end with a paragraph"
                            ));
                        }
                    }
                    "w:body" | "w:footnote" | "w:endnote" | "w:hdr" | "w:ftr" => {
                        let empty = e.elements().all(|c| c.name == "w:sectPr");
                        if !empty && !ends_in_paragraph(e) {
                            out.push(format!("{name}: {} does not end with a paragraph", e.name));
                        }
                    }
                    "w:tbl" => {
                        let cols = e.child("w:tblGrid").map_or(0, |g| g.elements().count());
                        for tr in e.elements().filter(|c| c.name == "w:tr") {
                            let mut n = 0;
                            for tc in tr.elements().filter(|c| c.name == "w:tc") {
                                n += tc
                                    .child("w:tcPr")
                                    .and_then(|p| p.child("w:gridSpan"))
                                    .and_then(|g| g.attr("w:val"))
                                    .and_then(|v| v.parse::<usize>().ok())
                                    .unwrap_or(1);
                            }
                            if n != cols {
                                out.push(format!(
                                    "{name}: a table row covers {n} of {cols} columns"
                                ));
                            }
                        }
                    }
                    _ => {}
                }
                // Two tables with nothing between them grow together.
                let mut before = "";
                for child in e.elements() {
                    if child.name == "w:tbl" && before == "w:tbl" {
                        out.push(format!("{name}: two tables stand in a row in {}", e.name));
                    }
                    before = child.name.as_str();
                }
                if let Some((_, order)) = ORDERS.iter().find(|(n, _)| *n == e.name) {
                    let mut last = 0;
                    for child in e.elements() {
                        match order.iter().position(|o| *o == child.name) {
                            Some(pos) if pos < last => out.push(format!(
                                "{name}: {} stands after its place in {}",
                                child.name, e.name
                            )),
                            Some(pos) => last = pos,
                            None => out
                                .push(format!("{name}: {} is not known in {}", child.name, e.name)),
                        }
                    }
                }
            });
            let mut s = starts.clone();
            s.sort();
            let mut e = ends.clone();
            e.sort();
            if s != e {
                out.push(format!("{name}: bookmarks that start and end do not match"));
            }
            for id in starts {
                if !bookmark_ids.insert(id.clone()) {
                    out.push(format!("{name}: the bookmark id {id} is there twice"));
                }
            }
        }
        for (name, a) in anchors {
            if !bookmarks.contains(&a) {
                out.push(format!("{name}: a link to the missing bookmark {a}"));
            }
        }
        // The body ends with the section properties.
        if let Some(doc) = roots.get("word/document.xml") {
            let last = doc
                .child("w:body")
                .and_then(|b| b.elements().last())
                .map(|e| e.name.clone());
            if last.as_deref() != Some("w:sectPr") {
                out.push("document: the body does not end with section properties".into());
            }
        } else {
            out.push("no word/document.xml".into());
        }
        out
    }

    /// Stores the package in the folder `HIERATIC_KEEP` names, for
    /// `tools/schema-check.py`.
    fn keep(&self) {
        let Some(folder) = std::env::var_os("HIERATIC_KEEP") else {
            return;
        };
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut zip = hieratic::zip::ZipWriter::new();
        for (name, data) in &self.parts {
            zip.add(name, data).unwrap();
        }
        let test = std::thread::current().name().unwrap_or("test").to_owned();
        let name = format!("{test}-{}-{n}.docx", std::process::id()).replace("::", "-");
        std::fs::write(
            std::path::Path::new(&folder).join(name),
            zip.finish().unwrap(),
        )
        .unwrap();
    }

    /// Panics with a list if the package has problems.
    pub fn assert_sound(&self) {
        self.keep();
        let problems = self.problems();
        assert!(
            problems.is_empty(),
            "the package has problems:\n{}",
            problems.join("\n")
        );
    }
}

/// Renders JSON and reads the result back, checking that it is sound.
pub fn render(json: &str) -> Package {
    let bytes = hieratic::render(json.as_bytes(), &hieratic::Options::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let package = Package::open(&bytes);
    package.assert_sound();
    package
}

/// Renders the content of a document with nothing else set.
pub fn render_content(content: &str) -> Package {
    render(&format!("{{\"hieratic\": 1, \"content\": {content}}}"))
}

/// The problems Hieratic reports for a document, as `path: message (hint)`.
pub fn problems(json: &str) -> Vec<String> {
    hieratic::check(json.as_bytes(), &hieratic::Limits::default())
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// The text of an element: all its `w:t` joined.
#[allow(dead_code)]
pub fn text_of(e: &Element) -> String {
    e.descendants("w:t").iter().map(|t| t.text()).collect()
}

/// Whether content ends in a paragraph, or in a control that does.
fn ends_in_paragraph(e: &Element) -> bool {
    // The mark of an end can stand behind the last paragraph.
    match e
        .elements()
        .filter(|c| !matches!(c.name.as_str(), "w:sectPr" | "w:bookmarkEnd"))
        .last()
    {
        Some(last) if last.name == "w:sdt" => {
            last.child("w:sdtContent").is_some_and(ends_in_paragraph)
        }
        last => last.is_some_and(|l| l.name == "w:p"),
    }
}

/// A file with one part changed.
pub fn in_part(archive: &[u8], part: &str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let mut zip = hieratic::zip::ZipWriter::new();
    for entry in hieratic::zip::read(archive, hieratic::zip::ZipLimits::default()).unwrap() {
        let data = if entry.name == part {
            let text = String::from_utf8(entry.data).unwrap();
            let new = change(&text);
            assert_ne!(new, text, "{part} was not changed");
            new.into_bytes()
        } else {
            entry.data
        };
        zip.add(&entry.name, &data).unwrap();
    }
    zip.finish().unwrap()
}
