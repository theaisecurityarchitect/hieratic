# Roadmap

The goal: everything a professional Word document can hold, written from JSON
with real Word features instead of imitations.
An item is ticked when it works, is tested and is documented.

## 1. Foundation
- [ ] JSON format with a version, a JSON Schema generated from the Rust types, and errors with the path, the reason and a suggestion
- [ ] Library API and command line program: `render`, `check`, `schema`
- [ ] Limits for input size, depth, counts, pictures and time; hostile input tests and fuzzing
- [ ] The same input gives the same bytes
- [ ] Files open without a repair message in Word, LibreOffice and Pages; validated against the published schemas
- [ ] The common words for content (heading, paragraph, list, table, picture, footnote) are the same as in Medu where the meaning is the same

## 2. Text and styles
- [ ] Paragraph, character, table and list styles; themes with colours and fonts; inheritance
- [ ] Emphasis, colours, highlighting, sub- and superscript, small capitals, spacing, language, right-to-left text
- [ ] Alignment, indents, spacing, tabs with leaders, borders, shading, keeping together, widow control
- [ ] Headings with numbering in several levels; bulleted, numbered and mixed lists with restarts
- [ ] Code blocks, quotes, text boxes, drop caps

## 3. Page
- [ ] Sections with paper size, orientation, margins, columns
- [ ] Headers and footers: first page, odd and even, page numbers, fields
- [ ] Page and column breaks, line numbers, watermarks, page borders, cover pages

## 4. Elements
- [ ] Tables: widths, merged cells, styles, repeated headers, borders, alignment, nested tables
- [ ] Pictures: inline and floating, wrapping, cropping, alternative text; SVG with a fallback
- [ ] Shapes, groups, charts that can be edited, with their data embedded
- [ ] Footnotes, endnotes, captions, cross-references, bookmarks, links
- [ ] Table of contents, lists of figures and tables, index; filled in when written, and updated by Word
- [ ] Formulas as editable Office math
- [ ] Citations and bibliography

## 5. Working together
- [ ] Comments, tracked changes, document protection
- [ ] Content controls and form fields: text, choice, date, check box
- [ ] Document properties, custom properties, mail merge fields

## 6. Templates and existing files
- [ ] Company templates: start from a given DOCX or DOTX and use its styles, header and logo
- [ ] Fill placeholders, repeat rows and sections over supplied data, within limits
- [ ] Change an existing DOCX by JSON instructions and leave everything else in it untouched
- [ ] Good own templates: letter, offer, contract, report, minutes, CV, invoice

## 7. Quality
- [ ] Accessibility: headings, table headers, alternative text, language
- [ ] Encryption with a password
