#!/usr/bin/env python3
"""Development only: prepares the tasks for a model and checks what it made.

  python3 -I evals/check.py prepare FOLDER [task ...]   a folder for each task
  python3 -I evals/check.py check FOLDER [task ...]     looks at FOLDER/<task>/result.docx

The program has to be built before (cargo build). Nothing is sent anywhere,
and no model is started here.
"""
import json
import re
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
    "wp": "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
}
W = "{%s}" % SPACES["w"]
MOST = 64 << 20


def name(short):
    prefix, local = short.split(":")
    return "{%s}%s" % (SPACES[prefix], local)


def prepare(task, folder):
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "task.txt").write_text(task["ask"] + "\n", encoding="utf-8")
    for file, text in task.get("give", {}).items():
        (folder / file).write_text(text + "\n", encoding="utf-8")
    for file, document in task.get("make", {}).items():
        made = json.dumps(document).encode()
        run = subprocess.run([PROGRAM, "render", "-", "-o", folder / file], input=made, capture_output=True)
        if run.returncode:
            sys.exit(run.stderr.decode())


def read(path):
    """The parts of a file, with limits: a model may leave anything there."""
    with zipfile.ZipFile(path) as z:
        if sum(i.file_size for i in z.infolist()) > MOST:
            raise ValueError("the file is too large")
        return {i.filename: z.read(i) for i in z.infolist()}


def xml(data):
    if b"<!DOCTYPE" in data[:4096]:
        raise ValueError("a document type in the XML")
    return ET.fromstring(data)


def text_of(root):
    """The text, each paragraph on a line. Of two forms of a drawing only
    the newer one counts."""
    out = []

    def walk(e):
        if e.tag.endswith("}Fallback") or e.tag in (W + "instrText", W + "delText"):
            return
        if e.tag == W + "t":
            out.append(e.text or "")
        elif e.tag in (W + "tab", W + "br"):
            out.append(" ")
        for child in e:
            walk(child)
        if e.tag == W + "p":
            out.append("\n")

    walk(root)
    return "".join(out)


def faults(task, path):
    if not path.is_file():
        return ["there is no result.docx"]
    parts = read(path)
    document = xml(parts["word/document.xml"])
    for parent in list(document.iter()):
        for child in list(parent):
            if child.tag.endswith("}Fallback"):
                parent.remove(child)
    text = text_of(document)
    out = []
    for word in task.get("words", []):
        ways = word if isinstance(word, list) else [word]
        if not any(w in text for w in ways):
            out.append(f"the text does not say {' or '.join(map(repr, ways))}")
    out += [f"the text still says {w!r}" for w in task.get("absent", []) if w in text]
    at = -1
    for word in task.get("order", []):
        found = text.find(word, at + 1)
        if found < 0:
            out.append(f"{word!r} does not stand behind what comes before it")
            break
        at = found

    def least(what, count, wanted):
        if count < wanted:
            out.append(f"{what}: {count}, wanted are at least {wanted}")

    for tag, wanted in task.get("elements", {}).items():
        least(tag, sum(1 for _ in document.iter(name(tag))), wanted)
    for start, wanted in task.get("parts", {}).items():
        least(f"parts {start}*", sum(1 for p in parts if p.startswith(start) and p.endswith(".xml")), wanted)

    styles = xml(parts["word/styles.xml"])
    ids = {}
    for style in styles.iter(W + "style"):
        ids[style.get(W + "styleId")] = style.find(W + "name").get(W + "val").lower()
    used = [ids.get(s.get(W + "val"), "") for s in document.iter(W + "pStyle")]
    for style, wanted in task.get("headings", {}).items():
        least(f"paragraphs in the style {style!r}", used.count(style), wanted)
    if "numbered" in task:
        counted = {s.get(W + "styleId") for s in styles.iter(W + "style") if s.find(f"{W}pPr/{W}numPr") is not None}
        found = 0
        for look in document.iter(W + "pPr"):
            style = look.find(W + "pStyle")
            key = style.get(W + "val") if style is not None else ""
            number = look.find(f"{W}numPr/{W}numId")
            has = key in counted if number is None else number.get(W + "val") != "0"
            found += ids.get(key, "").startswith("heading") and has
        least("headings with a number", found, task["numbered"])
    if "right" in task:
        aligned = sum(1 for j in document.iter(W + "jc") if j.get(W + "val") in ("right", "end"))
        least("paragraphs on the right", aligned, task["right"])
    if "levels" in task:
        levels = {i.get(W + "val") for i in document.iter(W + "ilvl")}
        least("levels of lists", len(levels), task["levels"])
    if "landscape" in task:
        wide = sum(1 for s in document.iter(W + "pgSz") if s.get(W + "orient") == "landscape")
        least("sections on their side", wide, task["landscape"])
        if wide and wide == sum(1 for _ in document.iter(W + "pgSz")):
            out.append("all pages are on their side")
    if "choice" in task:
        choices = {i.get(W + "displayText") or i.get(W + "value") for i in document.iter(W + "listItem")}
        out += [f"{c!r} cannot be chosen" for c in task["choice"] if c not in choices]
    if "fields" in task:
        codes = ""
        for part, data in parts.items():
            if re.fullmatch(r"word/(document|header\d+|footer\d+)\.xml", part):
                root = xml(data)
                codes += " ".join(e.text or "" for e in root.iter(W + "instrText")) + " "
                codes += " ".join(e.get(W + "instr", "") for e in root.iter(W + "fldSimple")) + " "
        out += [f"there is no field {f}" for f in task["fields"] if f not in codes.split()]
    if "chart" in task:
        charts = [xml(d) for p, d in parts.items() if p.startswith("word/charts/chart") and p.endswith(".xml")]
        values = {(e.text or "").removesuffix(".0") for c in charts for e in c.iter() if e.tag.endswith("}v")}
        out += [f"the chart does not show {v}" for v in task["chart"] if v not in values]
    if task.get("described"):
        drawn = list(document.iter(name("wp:docPr")))
        if not drawn or not all((d.get("descr") or "").strip() for d in drawn):
            out.append("a drawing has no description")
    if "language" in task:
        langs = {e.get(W + "val", "")[:2] for e in styles.iter(W + "lang")}
        if task["language"] not in langs:
            out.append(f"the document does not say that it is in the language {task['language']!r}")
    return out


def main():
    if len(sys.argv) < 3 or sys.argv[1] not in ("prepare", "check"):
        sys.exit(__doc__)
    tasks = json.loads((HERE / "tasks.json").read_text(encoding="utf-8"))["tasks"]
    wanted = sys.argv[3:] or [t["id"] for t in tasks]
    unknown = set(wanted) - {t["id"] for t in tasks}
    if unknown:
        sys.exit(f"there is no task {', '.join(sorted(unknown))}")
    folder, good = Path(sys.argv[2]), 0
    for task in (t for t in tasks if t["id"] in wanted):
        place = folder / task["id"]
        if sys.argv[1] == "prepare":
            prepare(task, place)
            continue
        try:
            found = faults(task, place / "result.docx")
        except Exception as e:  # whatever is in the file, the next one is looked at
            found = [f"the file cannot be read: {e}"]
        good += not found
        print(f"{'ok    ' if not found else 'FAILED'} {task['id']}")
        for fault in found:
            print(f"         {fault}")
    if sys.argv[1] == "check":
        print(f"{good} of {len(wanted)} tasks done")
        sys.exit(good != len(wanted))


main()
