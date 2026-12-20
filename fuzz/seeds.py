"""Fills fuzz/corpus with what the examples hold, as a start for fuzzing.

  python3 -I fuzz/seeds.py path/to/hieratic [files with fonts or styles...]
"""

import json
import pathlib
import subprocess
import sys
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
EXAMPLES = HERE.parent / "examples"
TOOL = sys.argv[1]


def put(target, name, data):
    folder = HERE / "corpus" / target
    folder.mkdir(parents=True, exist_ok=True)
    (folder / name).write_bytes(data if isinstance(data, bytes) else data.encode())


def run(*args, data=None):
    return subprocess.run([TOOL, *args], input=data, capture_output=True, check=False).stdout


def formulas(value):
    if isinstance(value, dict):
        if isinstance(value.get("tex"), str):
            yield value["tex"]
        value = list(value.values())
    if isinstance(value, list):
        for v in value:
            yield from formulas(v)


assets = [f"--file={p}" for p in (EXAMPLES / "assets").iterdir()]
parts = [line.split()[0].decode() for line in run("example").splitlines() if line.strip()]
documents = {p.stem: p.read_bytes() for p in EXAMPLES.glob("*.json")}
documents |= {f"part-{n}": out for n in parts if (out := run("example", n))}
words = set()
for name, data in documents.items():
    put("document", name, data)
    try:
        doc = json.loads(data)
    except ValueError:
        continue
    for i, tex in enumerate(formulas(doc)):
        put("formula", f"{name}-{i}", tex)
    file = run("render", "-", "-o", "-", *assets, data=data)
    if file:
        put("package", name, file)

# The parts of the file that the target "part" builds, under their numbers.
base = run("render", str(HERE / "base.json"), "-o", "-", *assets)
(HERE / "corpus" / "base.docx").write_bytes(base)
with zipfile.ZipFile(HERE / "corpus" / "base.docx") as z:
    for i, entry in enumerate(z.namelist()):
        put("part", f"{i}-{entry.replace('/', '-')}", bytes([i]) + z.read(entry))

for p in (EXAMPLES / "assets").iterdir():
    if p.suffix in (".png", ".svg", ".jpg") and p.stat().st_size < 1 << 18:
        put("picture", p.name, p.read_bytes())
    if p.suffix == ".bib":
        put("bibliography", p.name, p.read_bytes())
put("picture", "dot.gif", b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff\x21\xfe\x03abc\0\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;")
put("bibliography", "works.json", '[{"id": "a", "type": "book", "title": "T", "author": [{"family": "B"}], "issued": {"date-parts": [[2001]]}}]')
put("bibliography", "style.csl", """<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0"><info><title>t</title><id>t</id></info>
<citation><layout prefix="(" suffix=")" delimiter="; "><names variable="author"><name form="short"/></names><date variable="issued"><date-part name="year"/></date></layout></citation>
<bibliography><sort><key variable="title"/></sort><layout suffix="."><text variable="title" font-style="italic"/></layout></bibliography></style>""")
for i, text in enumerate([
    "{{ a }} {{ n * 2 | number:2 }}", "{{ d | date:long }}", "{{#each items as it}}\n{{ it.name | upper }}\n{{/each}}",
    "{{#if n > 3 and not b}}x{{/if}}", "{{ sum(items.*.p) | currency:EUR }}", "{{ x | default:'y' }}",
]):
    put("data", str(i), text)
for p in map(pathlib.Path, sys.argv[2:]):
    put("font" if p.suffix.lower() in (".ttf", ".otf", ".ttc", ".woff", ".woff2") else "bibliography", p.name, p.read_bytes())

# Words for the targets that read JSON or a Word file.
schema = json.loads(run("schema"))


def collect(value):
    if isinstance(value, dict):
        for key, v in value.items():
            if key in ("properties", "$defs"):
                words.update(v)
            if key in ("enum", "const"):
                words.update(w for w in (v if isinstance(v, list) else [v]) if isinstance(w, str))
            collect(v)
    elif isinstance(value, list):
        for v in value:
            collect(v)


collect(schema)
lines = sorted({json.dumps(w) for w in words if w.isascii() and w.isprintable() and '"' not in w and "\\" not in w})
(HERE / "corpus" / "words.dict").write_text("".join(f'"\\"{line[1:-1]}\\""\n' for line in lines), encoding="utf-8")
print({p.name: len(list(p.iterdir())) for p in (HERE / "corpus").iterdir() if p.is_dir()}, len(lines), "words")
