# Hieratic

Write Word documents from JSON.

Hieratic was the everyday handwriting of Egyptian scribes: the script of
letters, contracts and accounts.

An AI agent, or any other program, describes a document as JSON. Hieratic
checks it, says exactly what is wrong, and writes a DOCX file that looks
professional and that people can go on editing in Word: real styles, real
numbering, real tables of contents.

- **Rust only.** A library and a small command line program. No browser, no
  JavaScript, no external program.
- **Few dependencies.**
- **Safe with hostile input.** Nothing in the input is executed. No network, no
  files beyond those handed over, and limits everywhere.

Hieratic is at its very beginning. What works is ticked in the
[roadmap](docs/ROADMAP.md).
