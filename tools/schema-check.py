"""Development only: checks the parts of DOCX files against the published
schemas of the format (ECMA-376, Part 4, transitional).

  python3 -I tools/schema-check.py schemas-folder file.docx [more.docx ...]

The folder holds the files of OfficeOpenXML-XMLSchema-Transitional.zip, which
is part of the standard and not kept here. What the standard leaves to
newer versions is taken out first, as a reader does that knows only the
standard: names the file allows to ignore, and of every choice the one for
older programs. The work is done by xmllint.

The tests store every file they make in the folder that HIERATIC_KEEP names."""

import os
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
import zipfile

MC = "{http://schemas.openxmlformats.org/markup-compatibility/2006}"
BASE = "http://schemas.openxmlformats.org/"
W = BASE + "wordprocessingml/2006/main"
# What the schemas know.
KNOWN = (
    BASE + "wordprocessingml/2006/main",
    BASE + "officeDocument/2006/",
    BASE + "drawingml/2006/",
    "urn:schemas-microsoft-com:vml",
    "urn:schemas-microsoft-com:office:office",
    "urn:schemas-microsoft-com:office:word",
    "http://www.w3.org/XML/1998/namespace",
)
SCHEMA = {
    W: "wml.xsd",
    BASE + "drawingml/2006/main": "dml-main.xsd",
    BASE + "drawingml/2006/chart": "dml-chart.xsd",
    BASE + "drawingml/2006/diagram": "dml-diagram.xsd",
    BASE + "officeDocument/2006/extended-properties": "shared-documentPropertiesExtended.xsd",
    BASE + "officeDocument/2006/custom-properties": "shared-documentPropertiesCustom.xsd",
    BASE + "officeDocument/2006/bibliography": "shared-bibliography.xsd",
}


XML = """<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema"
  targetNamespace="http://www.w3.org/XML/1998/namespace">
  <xsd:attribute name="lang" type="xsd:string"/>
  <xsd:attribute name="space" type="xsd:string"/>
</xsd:schema>"""


def space(name):
    return name[1:].split("}")[0] if name.startswith("{") else ""


def known(name):
    return any(space(name).startswith(k) for k in KNOWN)


def plain(e):
    """Takes out what an old reader passes over."""
    out = []
    for child in list(e):
        if child.tag == MC + "AlternateContent":
            way = child.find(MC + "Fallback")
            if way is not None:
                plain(way)
                out.extend(list(way))
        elif known(child.tag):
            full = len(child)
            plain(child)
            # An extension that held only newer names says nothing any more.
            if full and not len(child) and child.tag.endswith("}ext"):
                continue
            out.append(child)
    for child in list(e):
        e.remove(child)
    e.extend(out)
    for key in list(e.attrib):
        if key.startswith("{") and not known(key):
            del e.attrib[key]


def main(folder, files):
    found = 0
    with tempfile.TemporaryDirectory() as tmp:
        # The schemas name the one of XML itself without saying where it is.
        for root, _, names in os.walk(folder):
            for name in names:
                if name.endswith(".xsd"):
                    with open(os.path.join(root, name), encoding="utf-8") as f:
                        text = f.read()
                    text = re.sub(
                        r'(namespace="http://www.w3.org/XML/1998/namespace")\s*/>',
                        r'\1 schemaLocation="xml.xsd"/>',
                        text,
                    )
                    with open(os.path.join(tmp, name), "w", encoding="utf-8") as f:
                        f.write(text)
        with open(os.path.join(tmp, "xml.xsd"), "w", encoding="utf-8") as f:
            f.write(XML)
        todo = {}
        for file in files:
            with zipfile.ZipFile(file) as z:
                for part in z.namelist():
                    if not part.endswith(".xml"):
                        continue
                    root = ET.fromstring(z.read(part))
                    schema = SCHEMA.get(space(root.tag))
                    if not schema:
                        continue
                    plain(root)
                    path = os.path.join(tmp, "%d.xml" % sum(map(len, todo.values())))
                    ET.ElementTree(root).write(path, encoding="utf-8", xml_declaration=True)
                    todo.setdefault(schema, {})[path] = "%s %s" % (file, part)
        for schema, parts in todo.items():
            paths = list(parts)
            for i in range(0, len(paths), 200):
                run = subprocess.run(
                    ["xmllint", "--nonet", "--noout", "--schema", os.path.join(tmp, schema)]
                    + paths[i : i + 200],
                    capture_output=True,
                    text=True,
                )
                for line in run.stderr.splitlines():
                    if line.endswith(" validates"):
                        continue
                    path = re.match(r"[^:]*", line).group()
                    name = parts.get(path, "")
                    if line.endswith(("fails to validate", "validates")):
                        continue
                    if name:
                        found += 1
                        line = re.sub(r"\{[^}]*\}", "", line[len(path) :])
                        print(name + line[:400])
                    elif not name:
                        found += 1
                        print(line[:400])
        print("%d parts, %d problems" % (sum(map(len, todo.values())), found))
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1], sys.argv[2:]))
