# Roadmap

The goal: everything a professional Word document can hold, written from JSON
with real Word features instead of imitations.
An item is ticked when it works, is tested and is documented. "Checked in
Word" means: opened in Microsoft Word for Mac without a repair message,
exported to PDF by Word, and the pages looked at.

## 1. Foundation
- [x] JSON format with a version, a JSON Schema generated from the Rust types, and errors with the path, the reason and a suggestion
- [x] Library API and command line program: `render`, `check`, `schema`
- [x] Limits for input size, depth, counts, output size and time; tests with hostile and randomly damaged input
- [x] Limits for pictures: bytes, pixels along a side, how many, and their share of the size of the document
- [x] A threat model: who is trusted, what could happen, what stands against it and which test shows it (`docs/THREAT-MODEL.md`)
- [x] Coverage-guided fuzzing: eight targets in `fuzz/`, see [THREAT-MODEL.md](THREAT-MODEL.md#fuzzing)
- [x] The same input gives the same bytes
- [x] Files open without a repair message in Word (checked with the six examples)
- [x] An independent critical review of the stage, every finding fixed and kept as a test (done for the foundation, for notes, fields, references and figures, and for pictures; due again for each later stage)
- [x] The same look in LibreOffice (26.8): all examples open with the same pages; what it shows in another way stands in [FORMAT.md](FORMAT.md#other-programs-than-word)
- [x] The same check in Pages (15.4): all examples open, and what is lost or looks different stands there too; white text in table headers and the charts were mended for it
- [x] Validated against the published schemas (ECMA-376, transitional), with `tools/schema-check.py`: the files of all tests, about 900, and what Word saved. Two things are kept that the schemas do not know and Word writes: the version of the sources and their `DOI`. The tests themselves check parts, references and element order
- [x] The common words for content are the same as in Medu where the meaning is the same; the differences are listed in the format reference (compared for everything built so far; to be repeated with pictures and drawing)
- [x] The ZIP layer and the charts shared with Kheru (`kheru-ooxml`, pinned to one commit). The XML reader and writer stay Hieratic's own: they know the namespaces and flags of Word, and everything here is built on them

## 2. Text and styles
- [x] Paragraph, character and table styles as real Word styles; built-in styles changed by name; inheritance
- [x] Themes with colours and fonts
- [x] List styles with the look of their marks; table styles with stripes, header, last row and outer columns as conditional formats
- [x] List styles of a template
- [x] Emphasis, colours, highlighting, sub- and superscript, small capitals, spacing, language, right-to-left text
- [x] Alignment, indents, spacing, tabs with leaders, borders, shading, keeping together, widow control
- [x] Headings with numbering in several levels; bulleted, numbered and mixed lists with restarts
- [x] Code blocks, quotes, dividers
- [x] Boxes, padding, stacks, grids with room between the cells, lists of terms, leaders across a line (the words of Medu; seen in Word)
- [x] Text boxes, in the text and floating
- [x] Large first letters (drop caps)
- [x] Fonts embedded in the document, also those of a template (seen in Word for Mac; not yet in Word for Windows)

## 3. Page
- [x] Sections with paper size, orientation, margins, columns
- [x] Headers and footers: first page, odd and even, page numbers
- [x] More fields: date and time with a format, file name, author, title and the other properties, section and its pages, the heading of the page
- [x] Page and column breaks, line numbers, page borders, vertical alignment
- [x] Watermarks: a text or a picture behind every page, by section
- [x] The colour of the paper (shown on screen; printed only if Word is told to)
- [x] Content behind every page, by section; cover pages (`foreground` lies above the background and below the text, since Word draws all that repeats behind the text)

## 4. Elements
- [x] Tables: widths, merged cells, repeated headers, borders, shading, alignment, nested tables
- [x] Pictures (PNG, JPEG, GIF, BMP): in the line and floating, wrapping, sizing, cropping, turning, a frame, alternative text and decorative pictures; handed over by the caller or carried in the JSON; the notes of cameras and programs, such as the place of a photo, are left out
- [x] SVG with a bitmap for older programs; only elements that draw are let through, and nothing that points outside the file (the bitmap is supplied by the caller; Hieratic does not draw SVG itself)
- [x] Pictures linked to an address; pictures as the fill of shapes
- [x] Charts that can be edited, with their data embedded: columns, bars, lines, areas, pies, rings, dots, circles, radar; forms combined, a second axis, trend lines; in the line and floating (through `kheru-ooxml`)
- [x] Shapes, lines and arrows, outlines of one's own, gradients and patterns; groups with lines that lead from one element to another
- [x] Diagrams in the notation of Mermaid as shapes that can be changed in Word: the element `diagram` with `source`, as in Kheru, drawn by Iteru; all its kinds looked at in Word
- [x] Bookmarks and links, inside the document and to the web
- [x] Footnotes and endnotes with their numbering, restart and place; notes of several blocks
- [x] Figures with captions that Word numbers; cross-references to headings, figures and any labelled element, by number, text or page
- [x] Table of contents: filled in when written, and updated by Word
- [x] Lists of figures and tables
- [x] Index: terms marked in the text, several levels, references to other terms; worked out by Word
- [x] Formulas in the notation of LaTeX, as formulas that can be changed in Word; in the line and on a line of their own, aligned, numbered and referred to
- [x] Citations and bibliography: works from BibTeX, CSL-JSON or the document; four styles and any style in CSL; citations in the text or in footnotes, linked to the list; the works in Word's list of sources

## 5. Working together
- [x] Document protection without a password (read only, comments, tracked changes, forms); tracking switched on
- [x] Comments with authors, dates, answers and "resolved"
- [x] Tracked changes in the text: inserted and deleted words
- [x] Tracked changes of whole paragraphs, lists and tables, of table rows, and of the look of text and paragraphs
- [x] Protection with a password, as Word stores it (not a secret: the text stays readable)
- [x] Content controls in the line: text, choice, combo, date, check box, with title, tag, placeholder and lock
- [x] Content controls around blocks, also with fixed text around places to fill in; parts and table rows the reader can repeat; controls bound to data that the document carries as XML; the words of empty controls in the language of the document
- [x] Document properties
- [x] Custom properties, and a field that shows one
- [x] Mail merge fields, written for Word and filled in existing files

## 6. Templates and existing files
- [x] Company templates: start from a given DOCX or DOTX and use its styles, theme, fonts, lists, page setup, headers and footers with their pictures
- [x] Templates: bullets drawn from pictures
- [x] Templates: every section of the template can be used, with its page setup, headers and footers (`template_section`), such as a cover
- [x] Data in a document written as JSON, in the language of Medu and read by its crate `medu-template`: placeholders, calculating, formats by language, `let`, `each`, `if`, components, data and tables from outside (`--data`, `--csv`), `expand`, within limits
- [x] Change an existing DOCX and leave everything else in it untouched (`edit`, `changes`): fill the placeholders in its text with the same language, repeat rows, paragraphs and whole parts, keep or leave out parts by condition; exchange texts and keep their format
- [x] Changes that name a place in the file: the text of a bookmark, of a content control by its tag or title (text, choice, tick), of the cells of a table row; rows added and taken out; the text of a paragraph, paragraphs added in the look of another, paragraphs and tables taken out
- [x] New content in an existing file, written as in a new document, with its styles, lists, pictures, charts, notes and comments; behind a block, in place of one, at a bookmark or in a content control
- [x] New content in table cells, headers and footers; changes in headers and footers by number; the old form fields of Word (text, checkbox, choice)
- [x] Other pictures in the file, by number or alternative text; pictures as values, in repeated parts as well
- [x] Other numbers, labels and titles for the charts of a file, also tracked; placeholders in its charts and diagrams
- [x] Content controls that show a value the file stores apart from its text, such as the title on a cover page: the stored value is changed with the text
- [x] What is removed leaves nothing behind: its notes, comments, pictures and charts go as well
- [x] Changes that Word shows as tracked, with an author; accepting and rejecting the tracked changes of a file
- [x] Reading a file: `inspect` lists its paragraphs and tables by number, the rows of its tables, its bookmarks, content controls and placeholders, so that changes can be written
- [x] Good own templates with sample data: letter, offer, contract, report, minutes, CV, invoice (`examples/templates`, in German)

## 7. Quality
- [x] The format in pieces, for models that cannot take in the whole schema (700,000 characters): `schema table` (at most 33,000 characters a part), `example table`; an unknown name brings the list
- [x] Ten tasks in plain words with fixed checks (`evals/tasks.json`, `evals/check.py`), tried with right and wrong answers of our own (`evals/selftest.py`) and with hostile files
- [ ] A model has worked on these tasks
- [x] Warnings for what a document says without any effect
- [x] Accessibility: headings, repeated table headers, alternative text and language are written; `accessibility` reports what is missing in any Word file: title, language, headings, descriptions, table headers, names of links, contrast
- [x] Encryption with a password, writing and reading (`--password-file`; AES-256 through the crate `office-lock` of Heseb)
- [x] A picture test: the pages of the examples and templates, made by Word for Mac, compared with the pictures kept in `tools/pages` (`tools/picture-check.sh`, run by hand; it needs Word)

## 8. No gaps
What the stages above left out, refused or did by halves, although it can be done. An entry is ticked when it runs and was seen in Word.

Templates
- [x] Columns of unequal width, borders around the page, line numbers and the way pages are numbered are taken over
- [x] Templates and files written as "Strict Open XML", or with other short names for Word's XML languages, checked with files Word saved that way
- [x] Charts and SmartArt in headers and footers of a template; headers and footers with tracked changes, comments or notes

Fonts and pictures
- [x] Collections, fonts for web pages (WOFF, WOFF2), PostScript outlines, variable fonts, long names of families
- [x] WebP and TIFF; SVG with a document type, links, scripts or `@` rules cleaned instead of refused (tried with 755 SVG and 303 TIFF files found on the machine)
- [x] The bitmap for an SVG drawn by Hieratic itself

Charts and diagrams
- [x] Charts in headers, footers, notes and text boxes; shapes without text in notes; large first letters in headers (shapes with text in notes, and shapes in shapes, make Word fail: tried)
- [x] Waterfall, funnel, histogram, box plot, treemap and sunburst
- [x] New numbers for charts with error bars, labels from cells, dots mixed with other forms, for charts in headers and footers, and for the newer kinds
- [x] Lines that hold on to their boxes, in diagrams and in groups (written as Word writes them and seen in Word, LibreOffice and Pages; a box was not yet moved by hand)

Literature
- [x] CSL: styles that refer to another one, `line-spacing`, `entry-spacing`, ordinals by gender; formulas in titles; a message for every value that is left out

Fields, controls and notes
- [x] Dates with the names of months and days; cells over several rows in rows that repeat; sections and the bibliography in a control

Changing a file
- [x] New content with a table of contents, an index, sections, citations, bound controls, fields of properties, and references to bookmarks of the file
- [x] Notes and comments in parts that repeat; placeholders in comments; charts of their own in repeated parts; bookmarks in text boxes
- [x] Mail merge: address blocks, greeting lines, fields inside `IF`, formulas, the looks of numbers and dates, and a file written once for each entry of a list (letters, labels)
- [x] Fields over several paragraphs changed and taken out as a tracked change

Words of Medu
- [x] `above` and `below` for lists and `terms`, `gap`, `above`, `below` and `outlined` for `figure`, `supplement` for `ref`, `radius` and `outset` for `block`, `alt` for formulas, `within` for figures and formulas, `scaling` for pictures, the paper colour by section
- [x] `quote` in a line of text and `smart_quotes`, with the marks of the language
- [x] A `box` in a line of text, lines to fill in, `"1fr"` between entries side by side, columns that are as wide as their content beside `"1fr"`, `row_gutter` with rows that repeat, `\hline` and `\\[2mm]` in formulas
- [x] Looks that go on from an element to what is in it; `leading`, `par_spacing`, `region`; `overline`, `word_spacing`, `lower`; numbers that count down; heights of rows; space and column breaks that go away; the sizes and the filling of shapes in the words of Medu; pages bound at the right, `header_ascent`, `foreground`; the last heading of a page and the one before it
- [x] Codes to scan, thirteen kinds, as drawings of Word (read back with a scanner from pages of Word)
- [x] Content that is placed, moved, turned, scaled, slanted, hidden, blacked out, made to fit, or chosen by the room there is (sizes are estimates, since only Word lays out); figures at the top or bottom of the page
- [x] A page of a PDF file as a picture (drawn by Medu)
- [x] Every example of the description of Medu is taken, and every property has its effect or a warning why not

Other programs
- [x] More signs that count: Greek, Hebrew, Arabic, Chinese, Japanese and Korean, circles, `001`, words between apostrophes; page numbers in a pattern
- [x] Counters of one's own, with levels, chapters and totals; texts that headers find page by page (`mark`, `running`), such as a sum carried to the next page
- [x] What LibreOffice and Pages show otherwise, mended where Word does not suffer from it: line numbers by section, boxes to tick with data, several places to fill on a line; the rest is named with its reason in [FORMAT.md](FORMAT.md#other-programs-than-word)
