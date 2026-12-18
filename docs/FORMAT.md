# The format

A document is one JSON object. This page describes version 1 as it is
implemented today. The exact definition is the JSON Schema, which is
generated from the Rust types and never out of date:

```sh
hieratic schema
```

## A first document

```json
{
  "hieratic": 1,
  "info": {"title": "Minutes"},
  "content": [
    {"type": "heading", "text": "Minutes of the meeting"},
    "A string is a paragraph.",
    ["An array is ", {"type": "strong", "text": "one"}, " paragraph of several pieces."],
    {"type": "list", "items": ["First point", "Second point"]}
  ]
}
```

```sh
hieratic render minutes.json -o minutes.docx
hieratic check minutes.json          # lists what is wrong, writes nothing
```

## Rules that hold everywhere

- **Elements** are objects with a `"type"`. Unknown types and unknown
  properties are errors; the message names the closest known word.
- **Keys** may be written with `-` in place of `_`.
- **Content** (of the document, a cell, a list item, a header) is a string,
  one element, or an array in which **every entry is one block**. Inside
  that array a string is a paragraph and a nested array is one paragraph made
  of pieces. A piece of text standing loose among several blocks is an
  error, because it is nearly always a mistake:

  ```json
  ["A paragraph.", ["Another, with ", {"type": "emph", "text": "pieces"}, "."]]
  ```

- **Text** (the `text` of a paragraph, a heading, a span) is a string, an
  inline element, or an array of these, nested as deep as needed. `"\n"` in
  a string is a line break, a tab character is a tab.
- **Lengths** are numbers (points) or strings with a unit: `"12pt"`,
  `"25mm"`, `"2.5cm"`, `"1in"`, `"96px"`. The largest length is 1584 pt
  (22 inches), which is the largest page Word accepts.
- **Colours** are `"#rgb"`, `"#rrggbb"`, a common name (`"navy"`), a colour of
  the theme (`"accent1"` to `"accent6"`, `"dark1"`, `"light1"`, `"dark2"`,
  `"light2"`, `"hyperlink"`) or `"auto"`. Text in a theme colour follows when
  the theme is changed in Word.
- **Lines** (`stroke`) are `true`, `false` or `"none"`, a thickness, a string
  such as `"1pt navy dashed"`, or an object with `paint`, `thickness` and
  `dash`. Where an element has four sides, an object with `left`, `right`,
  `top`, `bottom`, `x`, `y` or `rest` sets them one by one.
- **Errors** carry the place as a JSON Pointer (`/content/3/rows/0/1`), the
  reason and, where there is one, a suggestion. With `--json` they are
  printed as JSON for programs.

## The document

| Property | Meaning |
| --- | --- |
| `hieratic` | The version of the format. Must be `1`. |
| `info` | `title`, `subject`, `author`, `keywords`, `description`, `category`, `company`, `date`. Stored as document properties. No date is stored unless one is given, so that the same input gives the same bytes. |
| `page` | The page setup, see [Pages](#pages). |
| `theme` | `body_font`, `heading_font`, the colours `dark1`, `light1`, `dark2`, `light2`, `accent1` to `accent6`, `hyperlink`, `followed_hyperlink`, and a `name`. |
| `styles` | Styles by name, see [Styles](#styles). |
| `content` | The content. |
| text and paragraph properties | Set at the document, they are the defaults of the whole document, for example `"font"`, `"size"`, `"lang"`, `"line_spacing"`, `"justify"`. |

## Text properties

They are accepted by the document, styles, paragraphs, headings, code blocks,
table cells, tables, spans and links.

| Property | Meaning |
| --- | --- |
| `font`, `size`, `color` | The font family, its size and colour. |
| `bold`, `italic`, `weight` | `weight` is a number from 100 to 900 or a name; Word shows 600 and more as bold. |
| `underline` | `true`, or `"single"`, `"double"`, `"dotted"`, `"dashed"`, `"dash_dotted"`, `"thick"`, `"wavy"`, `"words"`. |
| `strike`, `double_strike` | Lines through the text. |
| `highlight` | `true` (yellow), one of Word's marker colours (`"yellow"`, `"green"`, `"cyan"`, …), or any colour as a background. |
| `script` | `"super"` or `"sub"`. `baseline_shift` raises or lowers by a length. |
| `smallcaps`, `case` | Small capitals; `"case": "upper"` shows capitals whatever was typed. |
| `tracking` | Extra space between letters; negative values tighten. |
| `lang` | The language, for example `"en-GB"` or `"de-DE"`. Spelling and hyphenation in Word follow it. |
| `dir` | `"ltr"` or `"rtl"`. Right-to-left paragraphs are aligned and numbered from the right. |
| `hidden` | Hidden text. |

## Paragraph properties

They are accepted by the document, paragraph styles, paragraphs, headings and
code blocks.

| Property | Meaning |
| --- | --- |
| `align`, `justify` | `"left"`, `"center"`, `"right"`, `"justify"` (also `"start"`, `"end"`). |
| `indent`, `indent_end` | The indent on the left and on the right. |
| `first_line_indent` | An extra indent of the first line. |
| `hanging_indent` | An indent of every line but the first. The first line stays at `indent`. |
| `above`, `below` | The space before and after the paragraph. |
| `line_spacing` | A factor (`1.5`), an exact length (`"14pt"`), or `{"at_least": "16pt"}`. |
| `tabs` | Tab stops: `{"at": "8cm", "align": "right", "leader": "dots"}`. Alignments: `left`, `center`, `right`, `decimal`, `bar`. Leaders: `dots`, `dashes`, `line`, `middle_dots`. |
| `stroke`, `fill`, `inset` | Lines around the paragraph, a background, and the distance between the lines and the text. |
| `sticky` | Stays on the page of the next paragraph. |
| `breakable` | `false` keeps the lines of the paragraph on one page. |
| `widow_control` | Avoids single lines at the top or bottom of a page. On by default. |
| `page_break_before` | Starts a new page. |
| `hyphenate` | Whether words may be hyphenated. |
| `tight` | Drops the space between paragraphs of the same style. |
| `outline_level` | A level in the outline of the document (1 to 9) for a paragraph that is not a heading. |

## Blocks

| Element | Other spellings | Properties of its own |
| --- | --- | --- |
| `paragraph` | `par`, `p` | `text`, `style`, `label` |
| `heading` | `h` | `text`, `level` (1 to 9), `numbered`, `outlined`, `style`, `label` |
| `list` | `bullets`, `bullet_list` | `items`, `marker` (one, or one for each level), `indent`, `body_indent`, `tight`, `spacing`, text properties |
| `enum` | `numbered_list`, `ordered_list` | `items`, `numbering`, `start`, `full`, `indent`, `body_indent`, `tight`, `spacing`, text properties |
| `table` | | see [Tables](#tables) |
| `quote` | `blockquote` | `content`, `attribution` |
| `code` | `raw` | `text`; spaces and line breaks are kept |
| `toc` | `outline`, `table_of_contents` | `title`, `depth` |
| `divider` | `hr`, `rule` | `stroke`, `above`, `below` |
| `space` | `vspace`, `v` | `amount` |
| `pagebreak` | `page_break` | |
| `colbreak` | `column_break` | |
| `section` | | `page`, `content`; only at the top level of the content |

### Headings

Headings use the built-in heading styles of Word, so the navigation pane,
the outline and the table of contents work. They are numbered when the style
`heading` has a `numbering`:

```json
"styles": {"heading": {"numbering": "1.1"}}
```

The pattern is read sign by sign: `1`, `a`, `A`, `i` and `I` count, everything
else is copied. `"1.1"` gives 1, 1.1, 1.1.1; `"§ 1"` gives § 1, § 2 on the
first level; `"1.a)"` gives 1. and then 1.a). Word does the counting, so the
numbers stay right when headings are moved in Word. `"numbered": false` leaves
one heading out, `"outlined": false` keeps it out of the table of contents.

### Lists

An item is a string, one element, or an array of blocks. A list inside an item
is the next level, up to nine levels; bulleted and numbered lists can be mixed.

```json
{"type": "enum", "numbering": "1.1", "full": true, "items": [
  "First",
  ["Second, with points of its own", {"type": "list", "items": ["a point"]}],
  [["An item of ", {"type": "strong", "text": "several"}, " pieces"]]
]}
```

`numbering` is a pattern as for headings: `"1."`, `"a)"`, `"(i)"`, `"A."`.
`start` sets the first number. Every `enum` starts counting again. `spacing`
sets the space between the entries; text properties such as `size` reach all
entries, also those of lists inside. Lists are
real Word lists: pressing Enter in Word continues them.

### Table of contents

`{"type": "toc", "title": "Contents", "depth": 3}` (`depth` is 1 to 9, 3 by default) writes a real table of
contents field. Hieratic fills in the entries, so the table is there even in
a program that does not update fields. The page numbers are worked out by Word:
the field is marked as out of date, and Word updates it when the file is
opened. Depending on its settings, Word may ask before it does so. At most
16 tables of contents fit in one document.

## Inline elements

| Element | Other spellings | Meaning |
| --- | --- | --- |
| `span` | `text` | Text with text properties of its own, or a character `style`. |
| `strong`, `emph` | `bold`, `b`; `italic`, `em`, `i` | Strong and emphasised text, as the character styles Strong and Emphasis. |
| `underline`, `strike`, `highlight` | `u`; `strikethrough` | |
| `sub`, `super` | `subscript`; `superscript`, `sup` | |
| `smallcaps`, `upper` | `small_caps` | |
| `code` | `raw` | Inline code. |
| `link` | `a`, `hyperlink` | `to`, `text`, `tooltip`. The target starts with `https:`, `http:`, `mailto:` or `tel:`, or is `"#"` and the `label` of an element of this document. Anything else is refused. |
| `linebreak` | `br`, `line_break` | |
| `tab` | | |
| `page_number`, `page_count` | `pagenumber`, `pagecount` | Fields that Word fills in. |

## Tables

```json
{
  "type": "table",
  "columns": ["1fr", "18mm", "26mm"],
  "column_align": ["left", "right", "right"],
  "header": [["Item", "Qty", "Price"]],
  "rows": [
    ["Switch", "2", "£1,240.00"],
    [{"content": "Total", "colspan": 2, "align": "right"}, "£2,480.00"]
  ]
}
```

| Property | Meaning |
| --- | --- |
| `columns` | How many, or the width of each: a length, a share of the table (`"30%"`), a part of what is left (`"1fr"`), or `"auto"`. Worked out from the rows by default. At most 63. |
| `width` | The width of the table: a length, a share of the text width, or `"auto"`. |
| `header` | Header rows: bold, and repeated on every page the table runs over (`"repeat": false` turns that off). |
| `rows` | The rows of the body. A row is an array of cells, or an object with `cells`, `height`, `exact_height` and `breakable`. |
| `column_align`, `align` | The alignment of each column, and of the table on the page. |
| `stroke` | One line for everything, or an object with `outer`, `rows`, `columns`, `header`, `top`, `bottom` and `all`. |
| `fill` | One colour, or an object with `all`, `odd`, `even` and `header` for striped tables. |
| `inset` | The distance from the edge of a cell to its content. |
| `grid` | `true` makes a layout grid: no lines and no bold header. |
| `above`, `below` | The space above and below the table. Word has no such property: the space above is a paragraph of that height, the space below is carried by the paragraph that follows. |
| `breakable` | `false` keeps every row on one page. |
| `style`, `label` | A table style, and a name for links. |

A cell is content, or an object with `content`, `colspan`, `rowspan`, `align`,
`valign`, `fill`, `stroke`, `inset` and text properties. Cells that a row
leaves out are added empty. Tables may stand inside cells.

## Pages

`page` at the document sets the pages of the whole document. A `section`
element has a `page` of its own; what it leaves out is taken from the
document, except the header and footer of the first page, which belong to the
first page of the document alone.

| Property | Meaning |
| --- | --- |
| `paper` | `a3`, `a4` (default), `a5`, `a6`, `b4`, `b5`, `c5`, `dl`, `letter`, `legal`, `tabloid`, `executive`. Or `width` and `height`. |
| `landscape` | The page lies on its long side. |
| `margin` | One length, or an object with `left`, `right`, `top`, `bottom`, `x`, `y`, `rest`. 2.5 cm by default. |
| `gutter`, `two_sided` | Extra space for binding; mirrored margins for left and right pages. |
| `columns`, `column_gutter`, `column_rule` | Text columns, the space between them, and a line between them. |
| `header`, `footer` | Content at the top and bottom of every page. An empty array removes one in a section. |
| `first_header`, `first_footer` | For the first page. |
| `even_header`, `even_footer` | For even pages. Word switches this on for the whole document; a side that is not given repeats the usual header or footer. |
| `header_distance`, `footer_distance` | Their distance from the edge of the page. |
| `numbering`, `number_start`, `number_align` | How pages are numbered (`"1"`, `"i"`, `"I"`, `"a"`, `"A"`) and from which number. Without a footer, the page gets one with the page number. |
| `line_numbers` | `true`, or an object with `every`, `start`, `distance` and `restart` (`"page"`, `"section"`, `"never"`). |
| `stroke` | A border around the page. |
| `valign` | Where the text stands between top and bottom: `"top"`, `"middle"`, `"bottom"`. |
| `start` | For sections: `"page"`, `"continuous"`, `"even"`, `"odd"`, `"column"`. |

The styles `header` and `footer` have a centred tab stop in the middle and a
right tab stop at the right margin, as in Word:

```json
"footer": [["Nordlicht Systems", {"type": "tab"}, {"type": "tab"}, "Page ", {"type": "page_number"}]]
```

## Styles

A style is a named set of text and paragraph properties. It is written as a
real Word style, so it shows up in the style gallery and can be changed there.

```json
"styles": {
  "normal":   {"size": 11, "below": "8pt"},
  "heading":  {"color": "accent1", "numbering": "1.1"},
  "heading1": {"size": 20},
  "note":     {"extends": "normal", "fill": "#fff3cd", "stroke": "0.75pt #d4a700", "inset": "6pt"},
  "term":     {"kind": "character", "italic": true, "color": "#8b1a1a"}
}
```

- A style named like a built-in one changes it: `normal`, `title`, `subtitle`,
  `heading1` to `heading9`, `quote`, `code`, `caption`, `list`, `header`,
  `footer`, `toc_heading`, `toc1` to `toc9`, the character styles `strong`,
  `emph`, `link`, `code_inline`, and the table style `table`.
- `heading` and `toc` set all levels at once; `paragraph` is another word for
  `normal`.
- Any other name makes a new style. `kind` is `"paragraph"` (default),
  `"character"` or `"table"`. `extends` names the style it is based on; `next`
  names the style of the paragraph that follows in Word.
- A style is used with `"style": "note"` on a paragraph, a span or a table. A
  style of the wrong kind, or one that does not exist, is an error.

## Limits

| Limit | Default |
| --- | --- |
| Size of the input | 32 MiB |
| Depth of nesting | 32 |
| Elements, including the cells of tables | 500 000 |
| Size of the document written | 128 MiB |
| Time | 30 seconds |
| Sections | 1000 |
| Tables of contents | 16 |
| Styles | 500 |
| Columns of a table | 63 |
| Levels of a list | 9 |
| Problems reported at once | 100 |

The first five can be set through `Limits` in the library.

## Where the words differ from Medu

Hieratic uses the words of Medu, the PDF sibling, wherever the meaning is the
same: `paragraph`, `heading`, `list`, `enum`, `table`, `link`, `span`, the
text properties, `page`, `info`, lengths, colours and lines. A document that
keeps to these words can be given to both. The differences come from what a
Word document is:

- Headings are numbered through the style `heading` (`"numbering"` there), not
  heading by heading, because in Word the style counts.
- The distance between lines is `line_spacing` and the space around a
  paragraph is `above` and `below`, as in Word; Medu's `leading` and
  `par_spacing` describe the gaps of a typeset page and have no exact
  counterpart.
- The header and footer are placed with `header_distance` and
  `footer_distance`, measured from the edge of the paper as in Word.
- Not there, because Word cannot do them as real features: numbers that count
  down, repeated footer rows of a table, a line over the text, gaps between the
  cells of a table.
- Not there yet: the drawing elements (`rect`, `ellipse`, `line`, `box`,
  `stack`, `pad`, `grid`), `terms`, and the paper colour.
- Only here: `section`, `toc`, `quote`, `code`, `tab`, styles, the theme,
  headers for first and even pages, line numbers.
