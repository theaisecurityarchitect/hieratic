#!/usr/bin/env python3
"""Development only: prepares the tasks for a model and checks what it made.

  python3 -I evals/check.py prepare FOLDER [task ...]   a folder for each task
  python3 -I evals/check.py check FOLDER [task ...]     looks at FOLDER/<task>/result.docx

The program has to be built before (cargo build). Nothing is sent anywhere,
and no model is started here. What a check means stands in tasks.json.
"""
import json
import math
import re
import signal
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
PROGRAM = HERE.parent / "target" / "debug" / "hieratic"
SPACES = {
    "w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    "w14": "http://schemas.microsoft.com/office/word/2010/wordml",
    "wps": "http://schemas.microsoft.com/office/word/2010/wordprocessingShape",
    "wpc": "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas",
    "wpg": "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup",
    "wp": "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
    "a": "http://schemas.openxmlformats.org/drawingml/2006/main",
    "c": "http://schemas.openxmlformats.org/drawingml/2006/chart",
}
W = "{%s}" % SPACES["w"]
# A model may leave anything there: how much is read, and for how long.
MOST_BYTES = 16 << 20
MOST_PARTS = 500
MOST_SECONDS = 60


def name(short):
    prefix, local = short.split(":")
    return "{%s}%s" % (SPACES[prefix], local)


def prepare(task, folder):
    folder.mkdir(parents=True, exist_ok=True)
    if (folder / "result.docx").exists():
        sys.exit(f"{folder} has a result already; take another folder")
    ask = task["ask"] + "\n\nUse the program hieratic. Leave the document as result.docx in this folder.\n"
    (folder / "task.txt").write_text(ask, encoding="utf-8")
    for file, text in task.get("give", {}).items():
        (folder / file).write_text(text + "\n", encoding="utf-8")
    for file, document in task.get("make", {}).items():
        made = json.dumps(document).encode()
        run = subprocess.run([PROGRAM, "render", "-", "-o", folder / file], input=made, capture_output=True)
        if run.returncode:
            sys.exit(run.stderr.decode())


def read(path):
    """The XML parts of a file. The sizes it states are not believed."""
    parts, left = {}, MOST_BYTES
    with zipfile.ZipFile(path) as z:
        entries = z.infolist()
        if len(entries) > MOST_PARTS:
            raise ValueError("too many parts")
        for entry in entries:
            if entry.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
                raise ValueError("a part is packed in a way Word does not know")
            if entry.filename in parts:
                raise ValueError("two parts have the same name")
            if not entry.filename.endswith((".xml", ".rels")):
                continue
            data = bytearray()
            with z.open(entry) as part:
                while piece := part.read(1 << 16):
                    data += piece
                    left -= len(piece)
                    if left < 0:
                        raise ValueError("the parts are too large")
            parts[entry.filename] = bytes(data)
    return parts


def xml(data):
    text = data.decode("utf-8-sig")
    if "<!DOCTYPE" in text or "<!ENTITY" in text:
        raise ValueError("a document type in the XML")
    root = ET.fromstring(text)
    # Of two forms of a drawing only the newer one counts.
    for parent in root.iter():
        if any(c.tag.endswith("}Fallback") for c in parent):
            parent[:] = [c for c in parent if not c.tag.endswith("}Fallback")]
    return root


def val(e, path):
    found = e.find(path.replace("w:", W)) if e is not None else None
    return None if found is None else found.get(W + "val", "true")


def on(value):
    return value not in (None, "0", "false", "off")


def smooth(text):
    """White space of every kind is one space."""
    return " ".join(text.split())


def words_of(e):
    """The text in an element, without what was deleted and the codes of
    fields; paragraphs within it end with a space."""
    out, stack = [], [e]
    while stack:
        e = stack.pop()
        if isinstance(e, str):
            out.append(e)
            continue
        if e.tag == W + "t":
            out.append(e.text or "")
        elif e.tag in (W + "tab", W + "br", W + "ptab"):
            out.append(" ")
        elif e.tag not in (W + "pPr", W + "rPr"):
            if e.tag == W + "p":
                stack.append(" ")
            stack.extend(reversed(e))
    return smooth("".join(out))


def number(text):
    """The number in a cell such as "£2,400.00", or None. A sign before three
    digits at the end parts thousands, before two the pence."""
    text = re.sub(r"(?i)\b(pounds?|sterling|euros?|each|apiece)\b|([.,][-–—]+|/[-–—])\s*$", "", text)
    digits = re.sub(r"[^\d.,-]", "", text)
    if not re.search(r"\d", digits) or re.search(r"[A-Za-z]{4,}", text):
        return None
    cents = re.fullmatch(r"(.*)[.,](\d\d?)", digits)
    whole, part = cents.groups() if cents else (digits, "0")
    try:
        return float(re.sub(r"[.,]", "", whole) + "." + part)
    except ValueError:
        return None


class Document:
    """What the checks need to know of a file."""

    def __init__(self, path):
        self.parts = read(path)
        self.root = xml(self.parts["word/document.xml"])
        self.styles = {}
        for s in xml(self.parts["word/styles.xml"]).iter(W + "style"):
            self.styles[s.get(W + "styleId")] = s
        self.formats = self.numbering()
        # Each paragraph, with the table cell it stands in.
        self.paragraphs, self.tables, self.sections = [], [], []
        body = self.root.find(W + "body")
        start = 0
        stack = [(e, False) for e in reversed(body)]
        while stack:
            e, inside = stack.pop()
            if e.tag == W + "p":
                self.paragraphs.append((e, inside))
                for sect in e.iterfind(f"{W}pPr/{W}sectPr"):
                    self.sections.append((sect, start, len(self.paragraphs)))
                    start = len(self.paragraphs)
            elif e.tag == W + "sectPr":
                self.sections.append((e, start, len(self.paragraphs)))
            elif e.tag != W + "sdtPr":
                if e.tag == W + "tbl":
                    self.tables.append((e, len(self.paragraphs)))
                # A block with a background is a table of one cell.
                real = e.tag == W + "tbl" and sum(1 for _ in e.iterfind(f"{W}tr/{W}tc")) > 1
                stack.extend((c, inside or real) for c in reversed(e))
        self.texts = [words_of(p) for p, _ in self.paragraphs]
        self.text = "\n".join(self.texts)
        around = [p for p in self.parts if re.fullmatch(r"word/(header|footer)\d*\.xml", p)]
        self.margins = {p: xml(self.parts[p]) for p in around}

    def chain(self, style):
        """A style and those it is based on."""
        for _ in range(50):
            e = self.styles.get(style)
            if e is None:
                return
            yield e
            style = val(e, "w:basedOn")

    def numbering(self):
        """The kind of number of each list, by its levels."""
        if "word/numbering.xml" not in self.parts:
            return {}
        root = xml(self.parts["word/numbering.xml"])
        lists = {}
        for a in root.iterfind(W + "abstractNum"):
            levels = {l.get(W + "ilvl"): val(l, "w:numFmt") for l in a.iterfind(W + "lvl")}
            lists[a.get(W + "abstractNumId")] = levels
        return {n.get(W + "numId"): lists.get(val(n, "w:abstractNumId"), {}) for n in root.iterfind(W + "num")}

    def style_of(self, p):
        return val(p, "w:pPr/w:pStyle") or "Normal"

    def style_name(self, p):
        e = self.styles.get(self.style_of(p))
        return (val(e, "w:name") or "").lower()

    def is_sentence(self, i):
        """Whether a paragraph ends as a sentence does, and is no heading and
        no part of a table."""
        p, inside = self.paragraphs[i]
        return not inside and not self.style_name(p).startswith(("heading", "toc", "title")) and ends_well(self.texts[i])

    def is_indented(self, p):
        props = [p.find(W + "pPr")] + [s.find(W + "pPr") for s in self.chain(self.style_of(p))]
        sides = [e.find(W + "ind") for e in props if e is not None]
        far = next((n for s in sides if s is not None for n in (s.get(W + "left"), s.get(W + "start")) if n), "0")
        return int(far) > 0

    def list_of(self, p):
        """Which list a paragraph is in, its level and the kind of number."""
        props = [p.find(W + "pPr")] + [s.find(W + "pPr") for s in self.chain(self.style_of(p))]
        num = next((n for n in (val(e, "w:numPr/w:numId") for e in props) if n is not None), None)
        level = next((n for n in (val(e, "w:numPr/w:ilvl") for e in props) if n is not None), "0")
        if num in (None, "0"):
            return None
        return num, int(level), self.formats.get(num, {}).get(level)

    def aligned(self, p):
        props = [p.find(W + "pPr")] + [s.find(W + "pPr") for s in self.chain(self.style_of(p))]
        return next((j for j in (val(e, "w:jc") for e in props) if j is not None), "left")

    def is_bold(self, p, words):
        """Whether the words are bold in a paragraph, by themselves or
        through a style."""
        bold = ""
        for run in p.iter(W + "r"):
            props = [run.find(W + "rPr")]
            for style in (val(run, "w:rPr/w:rStyle"), self.style_of(p)):
                props += [s.find(W + "rPr") for s in self.chain(style)]
            if on(next((b for b in (val(e, "w:b") for e in props) if b is not None), None)):
                bold += words_of(run) or " "
        return squeeze(words) in squeeze(bold)

    def rows(self, table):
        """The cells of a table, row by row: the text and the paragraphs."""
        return [[(words_of(c), list(c.iter(W + "p"))) for c in r.iter(W + "tc")] for r in table.iter(W + "tr")]


def ends_well(text):
    return len(text.split()) >= 2 and re.search(r"[.!?…][\"'”“’»)\]]*$", text.strip()) is not None


def squeeze(text):
    return "".join(text.split()).lower()


def fits(cell, wanted):
    if wanted == "#":
        return re.search(r"\d", cell) is not None
    if isinstance(wanted, (int, float)):
        return number(cell) == wanted
    return squeeze(wanted) in squeeze(cell)


def subsequence(row, wanted):
    """Whether the cells hold what is wanted, in this order."""
    cells = iter(row)
    return all(any(fits(cell, w) for cell, _ in cells) for w in wanted)


def faults(task, path):
    if not path.is_file():
        return ["there is no result.docx"]
    d = Document(path)
    out = []
    everywhere = squeeze(d.text + "\n" + "\n".join(words_of(m) for m in d.margins.values()))

    def say(good, fault):
        if not good:
            out.append(fault)

    for word in task.get("words", []):
        say(squeeze(word) in everywhere, f"the text does not say {word!r}")
    for word in task.get("absent", []):
        say(squeeze(word) not in everywhere, f"the text still says {word!r}")
    for word in task.get("bold", []):
        good = any(squeeze(word) in squeeze(t) and d.is_bold(p, word) for (p, _), t in zip(d.paragraphs, d.texts))
        say(good, f"{word!r} is not bold")
    for tag, wanted in task.get("elements", {}).items():
        count = sum(1 for _ in d.root.iter(name(tag)))
        say(count >= wanted, f"{tag}: {count}, wanted are at least {wanted}")

    heads = [(i, t) for i, ((p, _), t) in enumerate(zip(d.paragraphs, d.texts)) if d.style_name(p) == "heading 1"]
    for word in task.get("headings", []):
        say(any(squeeze(word) in squeeze(t) for _, t in heads), f"there is no heading {word!r}")
    if "chapters" in task:
        for word in task["chapters"]:
            at = next((n for n, (_, t) in enumerate(heads) if squeeze(word) in squeeze(t)), None)
            if at is None:
                out.append(f"there is no chapter {word!r}")
                continue
            start = heads[at][0]
            end = heads[at + 1][0] if at + 1 < len(heads) else len(d.texts)
            say(d.list_of(d.paragraphs[start][0]), f"the chapter {word!r} has no number")
            say(any(d.is_sentence(i) for i in range(start + 1, end)), f"the chapter {word!r} has no text")
        first = [i for i, t in heads if any(squeeze(w) in squeeze(t) for w in task["chapters"])]
        front = d.paragraphs[: first[0]] if first else []
        say(
            any(
                words_of(p)
                and not d.style_name(p).startswith("toc")
                and not re.fullmatch(r"(table of )?contents\W*", words_of(p).lower())
                and not (d.style_name(p).startswith("heading") and d.list_of(p))
                for p, _ in front
            ),
            "there is no title in front of the chapters",
        )
    if "fields" in task:
        codes = {"document": [d.root], "footer": [m for p, m in d.margins.items() if "footer" in p]}
        for place, field in task["fields"]:
            said = " ".join(
                (e.text or "") if e.tag == W + "instrText" else e.get(W + "instr", "")
                for root in codes[place]
                for e in root.iter()
                if e.tag in (W + "instrText", W + "fldSimple")
            )
            say(field in said.split(), f"there is no field {field} in the {place}")

    if "table" in task:
        best = None
        for table, _ in d.tables:
            found = table_faults(d, table, task["table"])
            if best is None or len(found) < len(best):
                best = found
        out += ["there is no table"] if best is None else best
    if "steps" in task:
        out += step_faults(d, task["steps"])
    for item in task.get("bullets", []):
        good = any(squeeze(item) in squeeze(t) and d.list_of(p) for (p, _), t in zip(d.paragraphs, d.texts))
        say(good, f"{item!r} is in no list")
    for word, side in task.get("aligned", {}).items():
        good = any(squeeze(word) in squeeze(t) and d.aligned(p) == side for (p, _), t in zip(d.paragraphs, d.texts))
        say(good, f"{word!r} is not set {side}")
    if "chart" in task:
        out += chart_faults(d, task["chart"])
    if "arrows" in task:
        out += arrow_faults(d, task["arrows"])
    if "sections" in task:
        out += section_faults(d, task["sections"])
    if "choice" in task:
        choices = [
            {i.get(W + "displayText") or i.get(W + "value") for i in e.iter(W + "listItem")}
            for kind in ("dropDownList", "comboBox")
            for e in d.root.iter(W + kind)
        ]
        say(any(set(task["choice"]) <= c for c in choices), f"nothing lets one choose between {task['choice']}")
    if "paragraphs" in task:
        # Word for word, and nothing besides.
        have, want = [t for t in d.texts if t], [smooth(t) for t in task["paragraphs"]]
        for text in want:
            say(text in have, f"there is no paragraph {text!r}")
        if not out:
            say(have == want, f"the paragraphs are not the ones that were asked for: {have}")
    if "language" in task:
        said = [e.get(W + "val", "") for e in xml(d.parts["word/styles.xml"]).iter(W + "lang")]
        say(any(s.lower().startswith(task["language"]) for s in said), "the language of the document is not set")
    return out


def table_faults(d, table, wanted):
    out, rows = [], d.rows(table)
    first = table.find(W + "tr")
    if first is None or not on(val(first, "w:trPr/w:tblHeader")):
        out.append("the table has no header row")
    if not rows or not subsequence(rows[0], wanted["header"]):
        out.append(f"the header does not have the columns {wanted['header']}")
    def full(row):
        """Whether there is a number below each column that is asked for."""
        if len(row) != len(rows[0]):
            return True
        below = [c for (head, _), (c, _) in zip(rows[0], row) if any(fits(head, w) for w in wanted["header"])]
        return all(fits(c, "#") for c in below)

    for row in wanted.get("rows", []):
        if not any(subsequence(r, row) and ("#" not in row or full(r)) for r in rows[1:]):
            out.append(f"there is no row with {row}")
    if wanted.get("last") and not (rows and subsequence(rows[-1], wanted["last"])):
        out.append(f"the last row is not {wanted['last']}")
    if wanted.get("right"):
        cells = [c for r in rows[1:] for c in r[1:] if number(c[0]) is not None]
        if not cells or any(d.aligned(p) not in ("right", "end") for _, ps in cells for p in ps if words_of(p)):
            out.append("the numbers do not stand on the right")
    return out


def step_faults(d, wanted):
    kinds = [d.list_of(p) or (None, 0, "more" if d.is_indented(p) else "text") for p, _ in d.paragraphs]
    items = [(kind, t) for kind, t in zip(kinds, d.texts) if t]
    steps = [i for i, ((_, level, kind), _) in enumerate(items) if kind == "decimal" and level == 0]
    # Where the text goes on, the points of a step have ended.
    ends = [i for i, ((_, _, kind), _) in enumerate(items) if kind == "text"]
    out = []
    if len(steps) != wanted["count"]:
        out.append(f"numbered steps: {len(steps)}, wanted are {wanted['count']}")
    below = {}
    for i, ((_, _, kind), text) in enumerate(items):
        if kind == "bullet":
            step = max((s for s in steps if s < i), default=None)
            if step is not None and any(step < end < i for end in ends):
                step = None
            below.setdefault(step, []).append(text)
    if not any(
        step is not None
        and squeeze(wanted["about"]) in squeeze(items[step][1])
        and len(texts) == len(wanted["below"])
        and all(squeeze(w) in squeeze(t) for w, t in zip(wanted["below"], texts))
        for step, texts in below.items()
    ):
        out.append(f"below the step about {wanted['about']!r} there are not the points {wanted['below']}")
    return out


def chart_faults(d, wanted):
    for part, data in d.parts.items():
        if not re.fullmatch(r"word/charts/chart\d*\.xml", part):
            continue
        root = xml(data)
        bars = root.find(f".//{name('c:barChart')}")
        if bars is None or bars.find(name("c:barDir")).get("val") != "col":
            return ["the chart has no columns"]
        out = []
        for series in bars.iterfind(name("c:ser")):
            lists = []
            for kind in ("c:cat", "c:val"):
                values = series.find(name(kind))
                points = [] if values is None else list(values.iter(name("c:pt")))
                lists.append([(p.findtext(name("c:v")) or "").removesuffix(".0") for p in points])
            if lists == [[str(v) for v in wanted["categories"]], [str(v) for v in wanted["values"]]]:
                break
        else:
            out.append(f"the chart does not show {wanted['values']} for {wanted['categories']}")
        drawn = list(d.root.iter(name("wp:docPr")))
        if not drawn or not all((e.get("descr") or "").strip() for e in drawn):
            out.append("the chart has no description")
        place = next((i for i, (p, _) in enumerate(d.paragraphs) if p.find(f".//{name('wp:docPr')}") is not None), 0)
        # The sentence can stand in the paragraph of the chart, behind it.
        runs = list(d.paragraphs[place][0].iter(W + "r"))
        at = next((i for i, r in enumerate(runs) if r.find(f".//{name('wp:docPr')}") is not None), len(runs))
        beside = ends_well("".join(words_of(r) for r in runs[at + 1 :]))
        if not beside and not any(d.is_sentence(i) for i in range(place + 1, len(d.texts))):
            out.append("there is no sentence below the chart")
        return out
    return ["there is no chart"]


def arrow_faults(d, wanted):
    """In a flow chart the words beside an arrow stand closer to the shape it
    leads to than to the other one."""
    # On a canvas, or in a group where no line holds on to a shape.
    for group in [*d.root.iter(name("wpc:wpc")), *d.root.iter(name("wpg:wgp"))]:
        places = {}
        for shape in group.iter(name("wps:wsp")):
            box = shape.find(f".//{name('a:xfrm')}")
            words = squeeze(words_of(shape))
            if box is None or not words:
                continue
            off, size = box.find(name("a:off")), box.find(name("a:ext"))
            x, y = (int(off.get(k)) + int(size.get(s)) / 2 for k, s in (("x", "cx"), ("y", "cy")))
            places[words] = (x, y)
        ends = [end for _, end in wanted]
        if not all(any(squeeze(e) in w for w in places) for e in ends):
            continue
        out = []
        for label, end in wanted:
            at = places.get(label)
            if at is None:
                out.append(f"no arrow says {label!r}")
                continue
            far = {e: min(math.dist(at, p) for w, p in places.items() if squeeze(e) in w) for e in ends}
            if min(far, key=far.get) != end:
                out.append(f"{label!r} does not lead to {end!r}")
        return out
    return ["there is no flow chart with the shapes that were asked for"]


def section_faults(d, wanted):
    """Which way the pages lie on which the words stand."""
    out = []
    for word, landscape, *cell in wanted:
        found = False
        for sect, start, end in d.sections:
            size = sect.find(W + "pgSz")
            texts = d.texts[start:end]
            if cell:
                texts = [t for t, (_, inside) in zip(texts, d.paragraphs[start:end]) if inside]
            if size is None or not any(squeeze(word) in squeeze(t) for t in texts):
                continue
            wide = int(size.get(W + "w", 0)) > int(size.get(W + "h", 0))
            found |= wide == landscape
        if not found:
            out.append(f"{word!r} does not stand on a page that is {'on its side' if landscape else 'upright'}")
    return out


def main():
    if len(sys.argv) < 3 or sys.argv[1] not in ("prepare", "check"):
        sys.exit(__doc__)
    tasks = json.loads((HERE / "tasks.json").read_text(encoding="utf-8"))["tasks"]
    wanted = sys.argv[3:] or [t["id"] for t in tasks]
    unknown = set(wanted) - {t["id"] for t in tasks}
    if unknown:
        sys.exit(f"there is no task {', '.join(sorted(unknown))}")

    def late(*_):
        raise TimeoutError("looking at it takes too long")

    signal.signal(signal.SIGALRM, late)
    folder, good, count = Path(sys.argv[2]), 0, 0
    for task in (t for t in tasks if t["id"] in wanted):
        place = folder / task["id"]
        if sys.argv[1] == "prepare":
            prepare(task, place)
            continue
        count += 1
        signal.alarm(MOST_SECONDS)
        try:
            found = faults(task, place / "result.docx")
        except Exception as e:  # whatever is in the file, the next one is looked at
            found = [f"the file cannot be read: {type(e).__name__}: {str(e)[:200]!r}"]
        signal.alarm(0)
        good += not found
        print(f"{'ok    ' if not found else 'FAILED'} {task['id']}")
        for fault in found[:20]:
            print(f"         {fault[:400]}")
    if sys.argv[1] == "check":
        print(f"{good} of {count} tasks done")
        sys.exit(good != count)


main()
