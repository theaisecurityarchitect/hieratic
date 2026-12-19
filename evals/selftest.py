#!/usr/bin/env python3
"""Development only: tries the checks of the tasks with answers of our own.

  python3 -I evals/selftest.py

Every answer in evals/answers is written with the program and checked: the
right ones have to pass, and the wrong ones, each with one mistake, must not.
"""
import json
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
PROGRAM = HERE.parent / "target" / "debug" / "hieratic"
CHECK = [sys.executable, "-I", HERE / "check.py"]


def passes(task, answer, folder):
    """Whether an answer passes, and what the check says."""
    subprocess.run([*CHECK, "prepare", folder, task], check=True)
    place = folder / task
    given = [f"--file={f}" for f in sorted(place.glob("*.docx"))]
    command = [PROGRAM, "render", "-", "-o", place / "result.docx", *given]
    made = subprocess.run(command, input=json.dumps(answer).encode(), capture_output=True)
    if made.returncode:
        sys.exit(f"{task}: an answer cannot be written: {made.stderr.decode()}")
    seen = subprocess.run([*CHECK, "check", folder, task], capture_output=True)
    return seen.returncode == 0, seen.stdout.decode()


def main():
    tasks = [t["id"] for t in json.loads((HERE / "tasks.json").read_text(encoding="utf-8"))["tasks"]]
    bad = count = 0
    with tempfile.TemporaryDirectory() as folder:
        for task in tasks:
            answers = json.loads((HERE / "answers" / f"{task}.json").read_text(encoding="utf-8"))
            if not answers["right"] or not answers["wrong"]:
                sys.exit(f"{task} needs right and wrong answers")
            for kind, some in answers.items():
                for what, answer in some.items():
                    count += 1
                    good, said = passes(task, answer, Path(folder) / str(count))
                    if good != (kind == "right"):
                        bad += 1
                        print(f"{task}, {kind}, {what}: {'passes' if good else said}")
    print(f"{count} answers, {bad} judged wrongly")
    sys.exit(bad != 0)


main()
