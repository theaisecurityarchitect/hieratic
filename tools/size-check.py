"""Checks that text made larger is larger by the same factor wherever it stands.

Every piece of content is written plainly, then with `scale` around it, inside
of what is around it, and both at once; the sizes of all words have to agree.

    python3 -I tools/size-check.py target/debug/hieratic
"""

import json
import re
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOM = tempfile.TemporaryDirectory()
TOOL = str(Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/hieratic").resolve())


def sizes(content, styles, where):
    """The words of a document and the size of each, in points."""
    template = Path(ROOM.name) / "t.docx"
    if "template" in styles:
        document = {"hieratic": 1, "template": "t.docx"}
        more = ["--file", f"t.docx={template}"]
        if not template.exists():
            source = Path(ROOM.name) / "t.json"
            old = {"hieratic": 1, "styles": styles["template"], "content": ["a"]}
            source.write_text(json.dumps(old))
            subprocess.run([TOOL, "render", source, "-o", template], check=True, timeout=60)
    else:
        document, more = {"hieratic": 1, "styles": styles}, []
    if where == "header":
        document |= {"page": {"header": [content]}, "content": []}
    else:
        document["content"] = [content]
    source, target = Path(ROOM.name) / "a.json", Path(ROOM.name) / "a.docx"
    source.write_text(json.dumps(document))
    done = subprocess.run(
        [TOOL, "render", source, "-o", target, *more], capture_output=True, text=True, timeout=60
    )
    if done.returncode:
        return done.stderr.splitlines()[:1]
    with zipfile.ZipFile(target) as package:
        looks = package.read("word/styles.xml").decode()
        part = "word/document.xml"
        if where == "header":
            part = next(n for n in package.namelist() if n.startswith("word/header"))
        text = package.read(part).decode()
    of, base = {}, {}
    for style in re.finditer(r'<w:style [^>]*w:styleId="([^"]+)".*?</w:style>', looks, re.S):
        if size := re.search(r'<w:sz w:val="(\d+)"', style[0]):
            of[style[1]] = int(size[1])
        if parent := re.search(r'<w:basedOn w:val="([^"]+)"', style[0]):
            base[style[1]] = parent[1]
    usual = re.search(r'<w:sz w:val="(\d+)"', looks.split("</w:docDefaults>")[0])

    def by_style(name):
        while name:
            if name in of:
                return of[name]
            name = base.get(name)
        return int(usual[1]) if usual else 20

    out, open_pars = [], []
    for m in re.finditer(r"<(/?)w:(p|r|pStyle|sz|t)(?: ([^>]*?))?(/?)>([^<]*)", text):
        close, tag, attributes, empty, words = m.groups()
        value = re.search(r'val="([^"]+)', attributes or "")
        if tag == "p" and not empty:
            if close:
                open_pars.pop()
            else:
                open_pars.append({"style": "Normal", "run": False, "size": None})
        elif not open_pars:
            continue
        elif tag == "pStyle":
            open_pars[-1]["style"] = value[1]
        elif tag == "r":
            open_pars[-1] |= {"run": not close, "size": None}
        elif tag == "sz" and open_pars[-1]["run"]:
            open_pars[-1]["size"] = int(value[1])
        elif tag == "t" and not close and words:
            par = open_pars[-1]
            out.append((words.strip(" "), (par["size"] or by_style(par["style"])) / 2))
    return out


def scale(content, by="200%"):
    return {"type": "scale", "x": by, "reflow": True, "content": [content]}


def rect(*content, **more):
    return {"type": "rect", "width": 150, "height": 90, "content": list(content), **more}


HEAD = {"type": "heading", "level": 2, "text": "a"}
CODE = {"type": "code", "text": "a"}
BIG = {"type": "paragraph", "style": "big", "text": "a"}
TWICE = {"type": "paragraph", "size": "2em", "text": "a"}
PIECES = {
    "text": "a",
    "twice": TWICE,
    "heading": HEAD,
    "styled": BIG,
    "box": rect("a"),
    "box with a size": rect("a", size=14),
    "box of 2em": rect("a", size="2em"),
    "box with a heading": rect(HEAD),
    "box with a style": rect(BIG),
    "box with 2em": rect(TWICE),
    "box with code": rect(CODE),
    "box with a quotation": rect({"type": "quote", "content": ["a"]}),
    "box without a size": {"type": "rect", "content": ["a"]},
    "group": {"type": "group", "elements": [rect("a"), rect("b", x=10, size=14)]},
    "turned": {"type": "rotate", "angle": 5, "content": ["a"]},
    "box in a line": {"type": "paragraph", "text": ["a ", rect("b")]},
    "box in a heading": {"type": "heading", "level": 2, "text": ["a ", rect("b")]},
    "line": ["a", {"type": "span", "size": "2em", "text": "b"}, {"type": "span", "size": 9, "text": "c"}],
    "quotation": {"type": "quote", "content": ["a", rect("b")], "attribution": "c"},
    "list": {"type": "list", "items": ["a", ["b", CODE]]},
    "table": {
        "type": "table",
        "rows": [
            {"size": 14, "cells": ["a", {"size": "2em", "content": ["b"]}]},
            ["c", {"size": 9, "content": [HEAD, BIG, rect("f")]}],
        ],
    },
    "code in a line": ["a ", {"type": "code", "text": "b"}],
    "code in a list": {"type": "list", "items": [["a", CODE], {"content": [CODE, ["b ", CODE]]}]},
    "a list in a box of its own": {"type": "block", "content": [{"type": "list", "items": ["a"]}]},
    "quotation in a line": ["a ", {"type": "quote", "size": "2em", "text": "b"}],
    "words from others": ["a ", {"type": "quote", "text": "b"}],
    "quoted words": {"type": "quote", "block": False, "size": "2em", "text": "b"},
    "share in a heading": {
        "type": "heading", "level": 2, "text": ["a ", {"type": "span", "size": "2em", "text": "b"}],
    },
    "share in a style": {
        "type": "paragraph", "style": "big", "text": ["a ", {"type": "span", "size": "0.5em", "text": "b"}],
    },
    "figure with a size": {"type": "figure", "size": 14, "content": ["a"], "caption": "b"},
    "terms": {"type": "terms", "items": [{"term": "a", "description": ["b", CODE]}]},
    "figure": {"type": "figure", "content": ["a"], "caption": ["b ", {"type": "span", "size": "2em", "text": "c"}]},
    "placed": {"type": "place", "align": "top right", "content": ["a", HEAD]},
    "turned in a line": ["a ", {"type": "rotate", "angle": 5, "content": ["b"]}, " c"],
    "box in pieces": ["a ", rect("b"), " c"],
    "box in a styled line": {"type": "paragraph", "style": "big", "text": ["a ", rect("b")]},
    "box with a table": rect({"type": "table", "rows": [[["a", HEAD]]]}),
    "stack": {"type": "stack", "items": ["a", HEAD]},
    "whose words": {
        "type": "quote", "content": ["a"],
        "attribution": ["b ", {"type": "span", "size": "2em", "text": "c"}, {"type": "span", "size": 9, "text": "d"}],
    },
    "scaled": scale("a"),
    "scaled box": scale(rect("a")),
    "scaled heading": scale(HEAD),
}
AROUND = {
    "nothing": lambda c: c,
    "block": lambda c: {"type": "block", "content": [c]},
    "block of 20": lambda c: {"type": "block", "size": 20, "content": [c]},
    "block of 2em": lambda c: {"type": "block", "size": "2em", "content": [c]},
    "table of 20": lambda c: {"type": "table", "size": 20, "rows": [[[c]]]},
    "row of 20": lambda c: {"type": "table", "rows": [{"size": 20, "cells": [[c]]}]},
    "cell of 2em": lambda c: {
        "type": "table", "size": 14, "rows": [[{"size": "2em", "content": [c]}]]
    },
    "quotation": lambda c: {"type": "quote", "content": [c]},
    "quotation of 20": lambda c: {"type": "quote", "size": 20, "content": [c]},
    "list of 2em": lambda c: {"type": "list", "size": "2em", "items": [[c]]},
}
STYLES = {
    "plain": {},
    "normal": {"normal": {"size": 12}},
    "all": {
        "normal": {"size": 12}, "big": {"size": 30}, "quote": {"size": 16},
        "heading2": {"size": 19}, "header": {"size": 8}, "list": {"size": 13},
        "caption": {"size": 10}, "code": {"size": 7},
    },
    "shares": {
        "paragraph": {"size": "1.5em"}, "quote": {"size": "1.5em"}, "big": {"extends": "title"},
        "list": {"extends": "heading3"}, "heading": {"size": "2em"},
    },
    "built on others": {
        "big": {"extends": "base"}, "base": {"size": 30}, "quote": {"size": 16},
    },
}

STYLES["of a template"] = {"template": STYLES["all"]}


def main():
    count = wrong = 0
    for named, styles in STYLES.items():
        for what, piece in PIECES.items():
            if "big" in json.dumps(piece) and "big" not in styles.get("template", styles):
                continue
            for place, around in AROUND.items():
                for where in ("text", "header"):
                    plain = sizes(around(piece), styles, where)
                    if any(isinstance(p, str) for p in plain):
                        continue
                    hidden = {"type": "hide", "content": [piece]}
                    blank = sizes(around(hidden), styles, where)
                    seen = []
                    for how, content, was, by in [
                        ("outside", scale(around(piece)), plain, 2),
                        ("inside", around(scale(piece)), plain, 2),
                        ("both", scale(around(scale(piece, "50%"))), plain, 1),
                        ("twice", around(scale(scale(piece, "50%"))), plain, 1),
                        ("as it was", around(scale(piece, "100%")), plain, 1),
                        ("turned", around({"type": "rotate", "angle": 5, "content": [piece]}), plain, 1),
                        ("hidden", scale(around(hidden)), blank, 2),
                    ]:
                        if content in seen:
                            continue
                        seen.append(content)
                        found = sizes(content, styles, where)
                        # What has no place in a drawing is refused, and said.
                        if any("cannot stand" in f for f in found if isinstance(f, str)):
                            continue
                        count += 1
                        same = len(found) == len(was) and all(
                            not isinstance(f, str) and f[0] == w[0] and abs(f[1] - by * w[1]) <= 0.51
                            for f, w in zip(found, was)
                        )
                        if not same:
                            wrong += 1
                            print(f"{named}, {where}: {what} in {place}, {how}: {was} -> {found}")
    print(f"{count} compared, {wrong} wrong")
    return wrong > 0


if __name__ == "__main__":
    sys.exit(main())
