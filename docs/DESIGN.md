# Design

Decisions that hold until there is a good reason to change them.

1. **The input is data.** No general programming language. Repetition and
   conditions over supplied data are bounded.
2. **Simple by default, complete on demand.** A few words give a good-looking
   result. Everything can be adjusted.
3. **Real Word features.** A heading is a heading style, a list is a numbering
   definition, a table of contents is a field. Nothing is faked with spaces.
4. **The shared layer.** Drawings and charts that all Office files have in
   common live in the crate `kheru-ooxml` of the sibling project Kheru.
   Hieratic uses its ZIP container, its charts and its list of shapes. XML and
   the relationships are a small layer of our own. The crate is taken from
   the copy of Kheru on the same machine, pinned to one commit, so that work
   there changes nothing here until the commit is moved on purpose. Once
   Kheru has an address of its own, that address takes the place of the
   folder in `Cargo.toml` and in `deny.toml`.
   The notation of formulas (`src/math`) is taken over from Medu, so that a
   formula reads the same in both; what becomes of it in Word is our own.
   So are the reading of sources and the citation styles (`src/bib`), with
   their tests: the same works give the same texts in both.
   Diagrams are read and laid out by Iteru, which hands over a scene of
   shapes and texts; `src/diagram.rs` turns it into the shapes every document
   can have. Iteru is pinned like the others and built without its font for
   formulas, which would take 1.3 MB.
   A page of a PDF file that is named as a picture is drawn by Medu, which has
   a reader and a painter for them; this is the feature `pdf-pages`, which can be
   left out of a build.
5. **Never execute or write macros.**
6. **New content in an old file is a document first.** It is written by the
   same code as any document, with the file as its template, and then taken
   over: what the file lacks is added under names and numbers it does not
   have, and nothing it has is changed but the numbers of captions.
