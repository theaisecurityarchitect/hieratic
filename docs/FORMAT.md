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
- **Keys** may be written with `-` in place of `_`. A key that stands twice
  in one object is an error, in either spelling: programs disagree on which
  of the two counts.
- **Labels** (`label`) name an element so that a `link`, a `ref` or a list
  can point at it. A label is unique in the document and cannot stand in a
  header or a footer. Pointing at a label that does not exist is an error.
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
  (22 inches), which is the largest page Word accepts. `"1.2em"` is a share
  of the size of the text around, as a `size` there, its style, the template
  or the document says it, and 11 pt otherwise; in a note it is a share of the
  size of notes. Word gets the points.
- **Colours** are `"#rgb"`, `"#rrggbb"`, a common name (`"navy"`), a colour of
  the theme (`"accent1"` to `"accent6"`, `"dark1"`, `"light1"`, `"dark2"`,
  `"light2"`, `"hyperlink"`) or `"auto"`, or a function: `"rgb(20, 40, 60)"`,
  `"luma(40%)"`, `"cmyk(0%, 50%, 100%, 0%)"`, `"hsl(210, 50%, 40%)"`, `"hsv(…)"`,
  `"oklab(…)"`, `"oklch(60% 0.15 250)"`, `"linear-rgb(…)"`. Word keeps red,
  green and blue of them. Text in a theme colour follows when
  the theme is changed in Word.
- **Lines** (`stroke`) are `true`, `false` or `"none"`, a thickness, a string
  such as `"1pt navy dashed"`, or an object with `paint`, `thickness` and
  `dash`. Where an element has four sides, an object with `left`, `right`,
  `top`, `bottom`, `x`, `y` or `rest` sets them one by one.
- **Errors** carry the place as a JSON Pointer (`/content/3/rows/0/1`), the
  reason and, where there is one, a suggestion. With `--json` they are
  printed as JSON for programs.

### Warnings

`check` and `render` also tell what a document says without any effect. It
is valid and is written all the same:

```text
warning: /content/0/numbered: has no effect: the headings of this document are not numbered (…)
```

There is a warning for `"numbered": true` where headings are not numbered, a
table of contents without headings it could list, `column_gutter` and `column_rule` on
a page with one column, and `number_align` without `numbering`. With
`--json` they stand in `warnings`. About what can come from a template nothing
is said.

Two more tell what a reader would stumble over:

- Signs of Markdown in a text, such as `# Title`, `**bold**`, `` `code` ``,
  `[words](https://…)` or a line that starts with `- `. Texts are not read as
  Markdown, so the signs are printed as they stand; the hint names the element
  to write. What is hardly ever Markdown, such as `*` alone or `# of items` in
  a table, is not told, nor are the texts of `code`. These are the only
  warnings about the texts in `changes`.
- A table of contents, a list of figures and an index have no page numbers
  until Word fills them in. Hieratic does not lay out pages, and does not
  guess. References to a page are told as well, all at once at the first, and
  so are new lines in a table of contents of a file that is changed.

## The document

| Property | Meaning |
| --- | --- |
| `hieratic` | The version of the format. Must be `1`. |
| `info` | `title`, `subject`, `author`, `keywords`, `description`, `category`, `company`, `date`. Stored as document properties. No date is stored unless one is given, so that the same input gives the same bytes. `custom` holds properties of your own, see below. |
| `page` | The page setup, see [Pages](#pages). |
| `line_numbers` | Numbers beside the lines of the whole document, as in `page`. |
| `theme` | `body_font`, `heading_font`, the colours `dark1`, `light1`, `dark2`, `light2`, `accent1` to `accent6`, `hyperlink`, `followed_hyperlink`, and a `name`. |
| `fonts` | Font files that travel inside the document, see [Fonts](#fonts). |
| `styles` | Styles by name, see [Styles](#styles). |
| `footnotes`, `endnotes` | How the notes are numbered and where they stand, see [Notes](#notes). |
| `protect` | What readers may still do: `"read_only"`, `"comments"`, `"tracked_changes"` or `"forms"`. `{"allow": "read_only", "password": "…"}` makes Word ask for a password (1 to 15 characters) before it ends the protection. It keeps a reader from changing the document by accident. It is not a way to keep something secret or unchanged: the text stays readable, and other programs can take the protection out, with or without a password. For secrets see [Passwords](#passwords). |
| `smart_quotes` | `true` turns the straight quotation marks `"` and `'` of all texts into those of the language in `lang`, apostrophes, and the signs for feet and inches after a digit; `"alternative"` takes the other marks of languages that have two kinds, such as »…« in German. Code and the texts of changes that exchange words stay as they are. Off by default. |
| `track_changes` | `true` makes Word track every change made from now on. With `edit`, the changes of the request themselves are shown as tracked, see [Changes shown as tracked](#changes-shown-as-tracked). |
| `template` | A Word file to write the document into, see [Templates](#templates). |
| `data`, `let`, `components` | Values for placeholders, values calculated from them, and pieces to use many times, see [Data](#data). |
| `edit`, `changes` | In place of `content`: an existing Word file and what to change in it, see [Changing a file](#changing-a-file). |
| `content` | The content. |
| text and paragraph properties | Set at the document, they are the defaults of the whole document, for example `"font"`, `"size"`, `"lang"`, `"line_spacing"`, `"justify"`. |

Properties of your own are given by name in `custom` of `info`: a text, a
number, `true` or `false`, or a date as `{"date": "2026-01-31"}`.

```json
"info": {"title": "Offer", "custom": {"Project": "Atlas", "Revision": 7, "Due": {"date": "2027-01-31"}}}
```

Word lists them with the properties of the file, and the field `property`
shows one in the text. A document has at most 200 of them; a name and a text
have up to 255 characters, and names that differ only in capital letters are
one name to Word. Very large and very small numbers are written with an
exponent, as `1e300`.

### Fonts

A font is named by its family, `"font": "Arial"`, and has to be installed where
the document is opened. Word takes another one otherwise, and lines and pages
break elsewhere. A font that travels inside the document is there everywhere:

```json
{"hieratic": 1,
 "fonts": ["Example-Regular.ttf", "Example-Bold.ttf"],
 "theme": {"body_font": "Example Sans"},
 "content": ["In the font of the house."]}
```

`fonts` names files that were handed over like a picture. The text goes on
naming the family, as Word shows it. A font no text uses is reported, with the
name its family has.

- All usual kinds are taken: TrueType and OpenType (`.ttf`, `.otf`),
  collections (`.ttc`, `.otc`), fonts for web pages (`.woff`, `.woff2`) and
  variable fonts. Word itself only shows plain TrueType fonts from a document,
  so the others are turned into that. Curves of PostScript outlines are drawn
  anew within a thousandth of the letter's size; hints for coarse screens get
  lost.
- Of a collection, every face a text uses goes in. Of a variable font, the
  regular and the bold weight go in, and their italics if the font has them.
- Word does not find a family again whose name is longer than 31 characters. It
  gets a shorter name in the document; in the JSON it keeps its own.
- What the maker of the font allows stands in the font, and is kept to: one that
  may not be embedded, or only in documents that nobody changes any more, is
  refused. Whether its licence allows passing it on is for you to know.
- A document takes up to 32 fonts, each of them whole. They count towards the
  size of the document.
- Word for Windows shows each face from its own file. Word for Mac shows the
  letters of the regular face, and makes bold and italic ones from it. When
  Word saves the document, it stores the other fonts it uses as well, which can
  make the file larger.

## Text properties

They are accepted by the document, styles, paragraphs, headings, code blocks,
table cells, tables, spans and links.

| Property | Meaning |
| --- | --- |
| `font`, `size`, `color` | The font family, its size and colour. In place of a colour, `{"gradient": "linear", "stops": ["navy", "teal"], "angle": 0}` draws up to ten that go over into each other. Word does that for each line; other programs show the first one. |
| `bold`, `italic`, `weight` | `weight` is a number from 100 to 900 or a name; Word shows 600 and more as bold. |
| `underline` | `true`, or `"single"`, `"double"`, `"dotted"`, `"dashed"`, `"dash_dotted"`, `"thick"`, `"wavy"`, `"words"`, or `{"stroke": "1.5pt #c33 dotted"}`. Word sets the place of the line. |
| `strike`, `double_strike` | Lines through the text. They have its colour. |
| `highlight` | `true` (yellow), one of Word's marker colours (`"yellow"`, `"green"`, `"cyan"`, …), or any colour as a background, or `{"fill": "#dfd", "stroke": "0.5pt #393"}` with a line around the text. |
| `number_type`, `number_width` | Digits that are `"lining"` or `"old_style"`, `"proportional"` or `"tabular"`, where the font has them. |
| `ligatures`, `kerning`, `features` | Joined letters, closer pairs of letters, and features of the font by their tags: `{"ss01": 1}`. Word knows `ss01` to `ss20`, `calt`, `liga`, `clig`, `dlig` and `hlig`. |
| `font_width` | How wide the letters are drawn, such as `"90%"`. |
| `text_stroke` | A line around the letters. |
| `overline` | A line over the text: `true`, or an object with a `stroke`. Word has none of its own, so each word becomes a small formula field that draws one. A bracket without its partner, a comma, a semicolon and a backslash are signs of such fields; there they are drawn with signs that look the same. |
| `word_spacing` | The width of the spaces between words: a share such as `"150%"`, or a length that is added. |
| `script` | `"super"` or `"sub"`. `baseline_shift` raises or lowers by a length. |
| `smallcaps`, `case` | Small capitals; `"case": "upper"` shows capitals whatever was typed, `"lower"` small letters. Word has no small letters of that kind, so they are written small. |
| `tracking` | Extra space between letters; negative values tighten. |
| `lang` | The language, for example `"en-GB"` or `"de-DE"`. Spelling and hyphenation in Word follow it. The decimal sign and the sign between the entries of a list, which the file names for Word, do too, unless a template brings its own. The country can also stand apart, as `region`: `"CH"`. |
| `smart_quotes` | Whether straight quotation marks in the text become those of the language. |
| `dir` | `"ltr"` or `"rtl"`. Right-to-left paragraphs are aligned and numbered from the right. |
| `hidden` | Hidden text. |

Word breaks lines and sets letters by its own rules. `costs`,
`justification_limits`, `linebreaks`, `cjk_latin_spacing`, `overhang`,
`variations`, `top_edge` and `bottom_edge`, which Medu knows, have no
counterpart there. They are passed over, and a warning says so.

### Looks of what is inside

An element that holds others gives them its looks: a `figure`, `quote`,
`columns`, `block`, `pad`, `stack`, `list`, `enum`, `terms` or `table`, a
cell, a note and a shape with text in it take the text properties, and of
those of paragraphs `align`, `justify`, `first_line_indent`,
`hanging_indent`, `line_spacing`, `tabs`, `hyphenate`, `widow_control` and
`line_numbers`.

```json
{"type": "quote", "italic": true, "justify": true, "content": ["…", {"type": "paragraph", "text": "Upright", "italic": false}]}
```

What an element says itself goes first. A heading keeps its size and its
weight, and a formula, a chart and a diagram have looks of their own.

## Paragraph properties

They are accepted by the document, paragraph styles, paragraphs, headings and
code blocks.

| Property | Meaning |
| --- | --- |
| `align`, `justify` | `"left"`, `"center"`, `"right"`, `"justify"` (also `"start"`, `"end"`). |
| `indent`, `indent_end` | The indent on the left and on the right. |
| `first_line_indent` | An extra indent of the first line. |
| `hanging_indent` | An indent of every line but the first. The first line stays at `indent`. |
| `above`, `below` | The space before and after the paragraph. Set at the document or in the style `normal`, they and `line_spacing` hold for the text and not for the cells of tables, which are set tight. |
| `leading`, `par_spacing` | The words of Medu for the two above: the gap between two lines (`0.57em` is single spacing), and the space below a paragraph. |
| `line_spacing` | A factor (`1.5`), an exact length (`"14pt"`), or `{"at_least": "16pt"}`. |
| `tabs` | Tab stops: `{"at": "8cm", "align": "right", "leader": "dots"}`. Alignments: `left`, `center`, `right`, `decimal`, `bar`. Leaders: `dots`, `dashes`, `line`, `middle_dots`. |
| `stroke`, `fill`, `inset` | Lines around the paragraph, a background, and the distance between the lines and the text. With `fill` and `inset` the background reaches as far as the `inset` on sides without a line too. The box grows outwards; an equal `indent` and `indent_end` keep it inside the margins. |
| `sticky` | Stays on the page of the next paragraph. |
| `breakable` | `false` keeps the lines of the paragraph on one page. |
| `widow_control` | Avoids single lines at the top or bottom of a page. On by default. |
| `page_break_before` | Starts a new page. |
| `hyphenate` | Whether words may be hyphenated. |
| `line_numbers` | `false` leaves the paragraph out where lines are numbered. |
| `tight` | Drops the space between paragraphs of the same style. |
| `outline_level` | A level in the outline of the document (1 to 9) for a paragraph that is not a heading. |

## Blocks

| Element | Other spellings | Properties of its own |
| --- | --- | --- |
| `paragraph` | `par`, `p` | `text`, `style`, `label`, `drop_cap` (see [Large first letters](#large-first-letters)) |
| `heading` | `h`, `h1` | `text`, `level` (1 to 9), `numbered`, `numbering`, `outlined`, `bookmarked`, `style`, `label` |
| `list` | `bullets`, `bullet_list` | `items`, `marker` (one, or one for each level), `indent`, `body_indent`, `tight`, `spacing`, text properties |
| `enum` | `numbered_list`, `ordered_list` | `items`, `numbering`, `start`, `reversed`, `full`, `indent`, `body_indent`, `tight`, `spacing`, text properties |
| `table` | | see [Tables](#tables) |
| `grid` | | a table without lines and padding; see [Grids](#grids) |
| `block` | `box` | a box around blocks; see [Boxes and stacks](#boxes-and-stacks) |
| `pad` | `padding` | `content`, `padding`, `align`, `above`, `below`, text properties; see [Boxes and stacks](#boxes-and-stacks) |
| `stack` | | `items`, `dir`, `spacing`, `align`, `above`, `below`, text properties; see [Boxes and stacks](#boxes-and-stacks) |
| `terms` | `term_list`, `description_list` | see [Lists of terms](#lists-of-terms) |
| `quote` | `blockquote` | `content`, `attribution`, `above`, `below`; `"quotes": true` sets it between quotation marks, and with `"block": false` it is a paragraph between them |
| `title` | | `text`, `label`; see [Headings](#headings) |
| `code` | `raw` | see [Code](#code) |
| `toc` | `outline`, `contents`, `table_of_contents` | `title`, `depth`, `target` |
| `index` | | see [Index](#index) |
| `bibliography` | | see [Literature](#literature) |
| `figure` | | see [Figures and captions](#figures-and-captions) |
| `image` | `img`, `picture` | see [Pictures](#pictures); also an inline element |
| `chart` | | see [Charts](#charts); also an inline element |
| `rect`, `ellipse`, `circle`, `shape`, `polygon`, `curve` | | see [Shapes and text boxes](#shapes-and-text-boxes); also inline elements |
| `textbox` | `text_box` | a box of text; see [Shapes and text boxes](#shapes-and-text-boxes) |
| `line` | | a line or an arrow; see [Lines](#lines) |
| `group` | | drawings that belong together; see [Groups](#groups) |
| `equation` | `formula`, `display_math` | see [Formulas](#formulas) |
| `barcode` | | see [Codes to scan](#codes-to-scan); also an inline element |
| `place`, `move`, `rotate`, `scale`, `skew`, `hide`, `redact`, `fit`, `choose`, `flush` | | see [Placed, moved and hidden content](#placed-moved-and-hidden-content) |
| `divider` | `hr`, `rule` | `stroke`, `above`, `below`; or a drawn line with `length`, `angle`, `start`, `end`, as in [Lines](#lines) |
| `space` | `vspace`, `v` | `amount`; with `"weak": true` it goes away at the beginning and the end, beside a page break and beside larger space |
| `pagebreak` | `page_break` | `page`, `number`, `to`, `weak`; see [Pages that change](#pages-that-change) |
| `columns` | | `content`, `count`, `gutter`, `rule`, `above`, `below`; see [Pages that change](#pages-that-change) |
| `colbreak` | `column_break` | `weak`: nothing happens in a column that is still empty |
| `section` | | `page`, `content`, `cover` (see [Covers](#covers)); only at the top level of the content, or in a control there |

### Boxes and stacks

```json
{"type": "block", "fill": "#eef4fb", "stroke": {"left": "3pt #1f5fa8"}, "inset": "10pt",
 "content": [{"type": "paragraph", "text": "In short", "bold": true}, "…"]}
```

| Property of a `block` | Meaning |
| --- | --- |
| `content` | The blocks inside. |
| `width` | A length or a share of the width available; all of it by default. |
| `height` | The least height, a length. With `"clip": true` it is exact, and what does not fit is cut off. The distance to the content is part of it. Without a `height`, `clip` changes nothing. |
| `fill`, `stroke`, `inset` | The background (a colour or any [fill](#fills)), the lines (one for all sides, or one for each) and the distance to the content. |
| `radius` | How round the corners are, at the outer edge of the lines: one length, or an object with `top_left`, `top_right`, `bottom_right`, `bottom_left`, `top`, `bottom`, `left`, `right` and `rest`. |
| `outset` | How far background and lines reach beyond the place of the box, while its content stays where it is. |
| `align` | Where the box stands, and how its content is aligned. |
| `breakable` | `false` keeps the box on one page. |
| `sticky` | Keeps the box on the page of what follows. |
| `above`, `below` | The space above and below, as for a table. |
| `spacing` | The space between the blocks inside, in place of that of their styles. |

A `pad` is only space around content: `padding` is one length, or an object
with `left`, `right`, `top`, `bottom`, `x`, `y` and `rest`.

A `stack` sets its `items` one after the other, with `spacing` between them.
`dir` is `"ttb"` (down, the default), `"btt"`, `"ltr"` or `"rtl"`. Side by
side the entries are as wide as their content. The element `space` between
two entries takes the place of `spacing` there. Side by side, both also take a
share of the room that is left: with `"spacing": "1fr"` the entries reach from
margin to margin. One below the other they are lengths, since only Word knows
how much is left on a page.

Word has none of these elements. They become tables without lines, which run
over pages and can be changed like any other table. A table has no round
corners: for a `radius` a strip with the corners is drawn above and below the
content, in rows of its own, so that the box still grows with what is written
into it and runs over pages. The content begins no higher than the corners end,
whatever the `inset` says. Inside the text of a shape Word draws nothing, so
there a block has no `radius`; the shape can have one. Above and below, an
`outset` takes of the `above` and `below` of the box. What Word does not allow in a table, such as page breaks, has no
place in them.

A `box` in a line of text is a box around a few words, or an empty one:

```json
["Press ", {"type": "box", "stroke": "0.5pt", "inset": {"x": 4, "y": 1}, "radius": 3, "content": "Ctrl+C"}, "."]
["Name: ", {"type": "box", "width": "1fr", "stroke": {"bottom": "0.5pt"}},
  " Date: ", {"type": "box", "width": "3cm", "stroke": {"bottom": "0.5pt"}}]
```

| Property | Meaning |
| --- | --- |
| `content` | The text or blocks inside. More than text needs a `width`. |
| `width` | A length or a share of the line; as wide as the text by default. `"1fr"` makes an empty box with at most a line below: a line to fill in that takes the rest of the line. |
| `height` | A length. As high as the content by default; what does not fit is cut off. |
| `baseline` | How far the box is raised above the line. |
| `fill`, `stroke`, `radius`, `inset`, `outset` | As for a `block`, but the lines of a box all look the same, though not each side needs one. `fill` may be all that fills a shape. An `outset` takes room in the line. |
| the text properties | For the text inside. |

It becomes a text box that stands in the line like a letter, so it has no place
in another drawing, and in a note it can only be empty. Word fits it to its text
when it opens the file.

### Lists of terms

```json
{"type": "terms", "items": [
  {"term": "Latency", "description": "The time a packet takes from one end to the other."},
  {"term": "Jitter", "description": ["How much it varies.", "A second paragraph."]}
]}
```

Each entry is a paragraph in the style `list` that starts with the bold term.
`separator` stands between the term and its description, a wide space by
default. `hanging_indent` is how far everything after the first line is
indented (22pt), and `indent` how far the whole list is. `tight`, `spacing`,
`above`, `below`
and the text properties are those of a `list`. The first paragraph of a
description goes on in the line of the term, so it has no `drop_cap` and no
`first_line_indent`.

### Large first letters

```json
{"type": "paragraph", "drop_cap": true, "text": "Once there was a letter larger than the others."}
{"type": "paragraph", "drop_cap": {"lines": 4, "color": "accent1", "gap": 4}, "text": "…"}
```

`drop_cap` makes the first letter as high as the first lines of the paragraph,
which run around it: `true` for three lines, a number from 2 to 10, or an
object with `lines`, `margin` (the letter stands in the margin), `gap` (the
distance to the text), `font`, `color` and `bold`. A quotation mark before
the letter grows with it. The paragraph begins with text. Such letters
stand in the text of the document, its headers and its footers. In tables, text
boxes and notes Word puts the letter above the text, so they are refused there,
and the first paragraph of a list entry cannot have one.

Word does not fit the letter to its lines; Hieratic does when the file is
written, from the measures of the common fonts. With a font it does not know,
or when the size of the text is changed in Word later, the letter may stand a
little too high or too low.

### Headings

Headings use the built-in heading styles of Word, so the navigation pane,
the outline and the table of contents work. They are numbered when the style
`heading` has a `numbering`:

```json
"styles": {"heading": {"numbering": "1.1"}}
```

The [pattern](#numbering-patterns) is read sign by sign: `1`, `a`, `A`, `i`, `I`
and some others count, everything else is copied. `"1.1"` gives 1, 1.1, 1.1.1; `"§ 1"` gives § 1, § 2 on the
first level; `"1.a)"` gives 1. and then 1.a). Word does the counting, so the
numbers stay right when headings are moved in Word. `"numbered": false` leaves
one heading out, `"outlined": false` keeps it out of the table of contents,
and `"bookmarked": false` out of the navigation pane.

A heading may also say itself that it is numbered: `{"type": "heading", "text":
"Results", "numbering": "1.1"}`. Those that say nothing are then left out.
Word counts all headings in one way, so the longest pattern of them counts for
all.

`{"type": "title"}` is the title of the document, large and bold. Without
`text` it shows the one in `info`, as a field. It is no heading: it has no
number and is not in the table of contents.

### Code

```json
{
  "type": "code", "language": "rust", "line_numbers": true, "marked_lines": [2],
  "text": "fn main() {\n    println!(\"Hello\");\n}"
}
```

In `code` every space and every line counts. `language` gives it colours;
known are Rust, Python, JavaScript and TypeScript, JSON, Java, Kotlin, C and
C++, C#, Go, Swift, PHP, CSS, Ruby, shell scripts, YAML, TOML, SQL, XML and
HTML. `line_numbers` numbers the lines from `first_line` on, `marked_lines`
sets some of them on `marked_fill`, a light yellow. `tab` is the number of
columns a tab reaches to; without it a tab stays a tab of Word. The look is
that of the style `code`, and text and paragraph properties change it. In a
line of text `code` takes `text`, `language` and `tab`.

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

`numbering` is a [pattern](#numbering-patterns) as for headings: `"1."`, `"a)"`,
`"(i)"`, `"A."`.
`start` sets the first number, and an entry may bring its own: `{"number": 7,
"content": "Seventh"}`; those after it count on. With `"reversed": true` the numbers count down, from how
many entries there are or from `start`, which is no smaller; Word has no such lists, so each number is
fixed and does not change when an entry is added there. Every `enum` starts counting again, also a
second one in the same entry; with `full` it goes on showing the numbers of the
entries around it. `spacing`
sets the space between the entries, `above` and `below` that around the list; text properties such as `size` reach all
entries, also those of lists inside. `style` names a [list
style](#list-styles). Lists are real Word lists: pressing Enter in Word
continues them.

### Table of contents

`{"type": "toc", "title": "Contents", "depth": 3}` (`depth` is 1 to 9, 3 by default) writes a real table of
contents field. Hieratic fills in the entries, each a link to its heading, so
the table is there even in a program that does not update fields. They have no
dots and no page numbers at first. The page numbers are worked out by Word:
the field is marked as out of date, so Word asks when the file is opened
whether to update the fields of the document. Its question says that they may
refer to other files; those of a table of contents do not. After "Yes" the dots
and the page numbers are there. After "No" the entries stay as they are, and
their links work; select all (Ctrl+A, on a Mac Cmd+A) and press F9 to get the
numbers later. This was tried in Word for Mac. At most
16 tables of contents fit in one document.

With `"target"` the same element lists the figures of one kind in place of
the headings: `{"type": "toc", "title": "Figures", "target": "figure"}`, and
`"target": "table"` for the tables. These are Word's lists of figures, built from
the captions.

### Index

```json
["The ", {"type": "index_entry", "text": "cooling", "term": ["Server", "cooling"]}, " runs day and night."]

{"type": "index", "title": "Index"}
```

`index_entry` marks a place in the text, and the `index` lists every term that
is marked with the pages it stands on.

| Property of a mark | Meaning |
| --- | --- |
| `text` | The text to show, with text properties if needed. Without it the mark cannot be seen. |
| `term` | The term in the index: a text, or a list that leads from the main term down, up to 9 levels. The shown text by default. |
| `see` | What stands in place of the page, such as `"see Server"`. |
| `main` | This is the main place of the term: its page number is bold. |

| Property of the index | Meaning |
| --- | --- |
| `title` | A title above it. |
| `letters` | Whether each letter has a heading, as by default. |
| `pages` | `"inline"` behind the term, or `"right"` at the margin after a line of dots. |

Both are real fields of Word, which sorts the terms and adds the pages when
the document is opened, as for a table of contents. Until then, and in
programs that do not update fields, the index shows its terms without pages. A document has
one index. For an index in columns, put it into a `section` with `"page":
{"columns": 2, "start": "continuous"}`. Word finds no marks in text boxes,
headers and footers, so they are errors there. The looks are those of the
styles `index_heading` and `index1` to `index9`.

### Literature

Works are cited with `cite`, and one `bibliography` in the document says where
they come from, how they are cited, and where their list stands:

```json
["The method is old ", {"type": "cite", "to": "knuth84", "locator": "94-98"}, "."]

{"type": "bibliography", "citation_style": "author-date", "sources": [
  "works.bib",
  {"key": "knuth84", "type": "book", "title": "The TeXbook",
   "author": "Donald E. Knuth", "publisher": "Addison-Wesley", "issued": "1984"},
  "@book{ct, title={Computers and Typesetting}, author={Knuth, Donald E.}, year=1984}"
]}
```

**Sources.** `sources` is one of these, or a list of them: the name of a
BibTeX/BibLaTeX or CSL-JSON file handed over, a text in BibTeX, or a work as an
object. An object uses the names of CSL variables; persons and dates may be
written as texts, such as `"von der Heide, Anna and Jörg Müller"` and
`"2011-05"`. In a date `"2020/2022"` is a span, `"2020/"` one that goes on, and
`"-44"` the year 44 BC; what is no date, such as `"in press"`, is shown as it
is.

In BibTeX, macros, accents, names with "von" and "Jr", "and others", `\url` and
`\href`, and letters protected by braces are understood. An entry takes what it
lacks from the entries named in `xdata` and `crossref`. Other commands of LaTeX
are not run, and their arguments stay as text. Formulas between `$` or `\(` and
`\)` are written as formulas of Word; in a text of CSL-JSON they stand in
`<math>` and `</math>`. A field longer than 64 KB, and a value in a CSL-JSON
file that cannot be read, are left out with a warning (the first 20 of a
source are named). In a document with `data`, two braces in
a text of `sources` begin a placeholder: write `title={The TeXbook}` instead of
`title={{The TeXbook}}`, or `\\{{`, or hand the BibTeX over as a file, where
nothing is filled in.

**Citations.** `to` is a key or a list of keys; works cited at one place belong
into one list, because only then can the style sort and shorten them. In the
list an entry may be an object with `key`, `locator`, `locator_kind`, `prefix`
and `suffix`; for a single work these stand on the `cite` itself. Text
properties may be added. `locator` goes with `show` `"normal"` and `"prose"`;
the others do not show a place in the work.

| `show` | Result with `"author-date"` |
| --- | --- |
| `"normal"` | (Knuth, 1984) |
| `"prose"` | Knuth (1984) |
| `"author"` | Knuth |
| `"year"` | 1984 |
| `"full"` | the entry as in the list |
| `"none"` | nothing; the work is only listed |

`locator_kind` is `"page"` unless said otherwise: `"chapter"`, `"section"`,
`"figure"`, `"volume"` and so on. The word for it comes from the style and the
language.

**Styles.** `citation_style` is `"numeric"` (the default), `"author-date"`,
`"alphanumeric"`, `"notes"`, or the name of a file in CSL, the Citation Style
Language, handed over like a picture. With `"notes"`, and other styles for
notes, `"normal"` and `"prose"` become footnotes that are numbered together
with the others; the space in front of the mark is taken away. Styles that
refer to an earlier note by its number ("see n. 5") count the footnotes of the
whole document, so do not let them begin anew with `restart`. The public CSL
styles have a licence of their own (CC BY-SA) and do not come with Hieratic.
A style that only refers to another one needs that one handed over too, under
the name it has in the public collection, such as `apa.csl`. The spacing of
entries and lines is that of the style, as far as it says one, and ordinals
follow the gender of what they count ("1ʳᵉ éd.", "1ᵉʳ vol."). An attribute or
term longer than 4096 bytes is refused. Words are built in for English, German,
French, Spanish, Italian, Dutch, Portuguese, Polish, Swedish and Danish.

| Property of the list | Meaning |
| --- | --- |
| `title` | The title; "Bibliography" in the language of the document by default, none with an empty text. It is a heading and stands in the table of contents. |
| `level` | Its level as a heading, 1 by default. |
| `all` | Whether works are listed that are not cited. |
| `spacing` | The space between the entries; that of the citation style by default. |
| `label` | A name by which a `ref` leads to the title. |

Every citation is a link to its entry, and addresses in an entry are links. The
look is that of the style `bibliography`. A key that no source has, a key used
twice, and a citation without a `bibliography` are errors. The list stands in
the content of the document or of a section; citations stand anywhere except in
headers, footers, comments and tracked changes, and with a style for notes not
in shapes.

The citations are text, not the citation fields of Word: Word works its fields
out anew in its own styles when it opens the file, and would replace what the
chosen style wrote. Word's list of sources is filled with the works all the
same, so that more of them can be cited there by hand.

### Figures and captions

```json
{
  "type": "figure",
  "label": "fees",
  "caption": "Monthly fees",
  "content": {"type": "table", "rows": [["Monitoring", "£240"]]}
}
```

A figure is content with a caption that Word numbers: "Table 1: Monthly
fees". The number is a real caption number, so it stays right when figures
are added or moved in Word, and the lists of figures find it.

| Property | Meaning |
| --- | --- |
| `content` | What the figure shows: a table, a piece of code, any blocks. |
| `caption` | The text of the caption. |
| `kind` | What is counted together: `"figure"`, `"table"`, or a word of your own such as `"listing"` (small letters, digits and `_`). A figure that holds nothing but a table is a `"table"`. All figures of a kind share one row of numbers, whatever word stands before them. |
| `supplement` | The word before the number. By default the word for the kind in the language of the document (`lang`); known for English, German, French, Spanish, Italian, Portuguese, Dutch, Polish, Swedish and Danish. A kind of your own is written with a capital: "Listing". |
| `numbering` | A single [counting sign](#numbering-patterns) such as `"1"` (default), `"i"` or `"A"`, or `"none"` for a caption without a number. |
| `within` | How many levels of heading numbers stand before the number, which then starts anew with each of these headings: with 1 the figures of chapter 2 are 2.1, 2.2 and so on. `"styles": {"figure": {"within": 1}}` sets it for all figures. |
| `caption_position` | `"bottom"`, or `"top"`, which is the default for tables. |
| `gap` | The space between content and caption. |
| `above`, `below` | The space around the figure. |
| `outlined` | `false` keeps it out of the lists of figures. It is counted all the same. |
| `placement` | `"top"` or `"bottom"`: the figure stands there on the page, and the text goes on around it. |
| `scope`, `clearance` | Whether it then spans its `"column"` (default) or the `"page"`, and the space to the text (1.5em). |
| `label` | A name for references. |

The caption is kept on the page of its content. A figure without a number
is in no list of figures, because Word builds these lists from the numbers.
With `within` the number of the heading is a field of its own, as Word writes it
for captions with chapter numbers; it needs headings with a
[`numbering`](#headings). Before the first of them, or for levels that have
none yet, it is left out.
A figure stands in the text of the document: not in a header or a footer,
and not inside another figure, which Word would count in the wrong order.

### Pictures

```json
{"type": "image", "src": "logo.png", "width": "4cm", "alt": "The logo of Nordlicht Systems"}
```

`src` is the name of a file that the caller handed over (`--file logo.png` or
`--file logo=path/to/file.png` on the command line, `Files` in the library),
or a `data:` address with base64 content. Hieratic opens no files and no web
addresses by itself; a name that was not handed over is an error. PNG, JPEG,
GIF, BMP, SVG, WebP and TIFF are taken; the kind is told from the content, not
from the name. A picture used many times is stored once.

A page of a PDF file is a picture too: `{"type": "image", "src": "plan.pdf",
"page": 3}`. It is drawn by Medu, the sibling for PDF, and stored as a PNG with
300 dots to the inch, or fewer for a page larger than 16 million dots. What
cannot be drawn is told as a warning. A file that needs a password is refused.

Word does not show WebP, and TIFF not everywhere, so both are written anew: a
photo stored as WebP with losses as JPEG, everything else as PNG, the right
way up, with its resolution and its colour profile. Of a moving WebP the first
picture is taken, of a TIFF the first page; the colours of printing (CMYK)
become those of a screen. Such a picture has at most 50 million pixels, all of
them in a document 200 million. Strips or tiles of a TIFF that are JPEGs count
with the size each JPEG has itself, which may come to twice as much; a TIFF
whose strips or tiles name more bytes together than the file has is refused.

What a camera or a program noted in a PNG, JPEG or GIF — the place and the
time, the camera, names and words, small copies of the picture — is left out
of the document; which way up a photo is stays, and the picture itself is not
touched. A BMP has no such notes. An SVG loses its comments, `metadata`,
`title` and `desc`, the `data-` and `aria-` attributes (unless its style sheet
asks for attributes), what drawing programs add for themselves, and the notes
of the bitmaps inside it. The names of its parts (`id`, `class`) and its style
sheets stay, because the drawing can hang on them. A picture that cannot be
read to its end is refused, since its notes could not be found. The pictures of a template
are treated the same way; EMF and WMF stay as they are. So do the pictures
that a file holds already when it is changed.

As an entry of the content a picture is a block of its own. Inside the text
of a paragraph it stands in the line like a letter.

| Property | Meaning |
| --- | --- |
| `width`, `height` | A length; the width also as a share of the space, such as `"50%"`. Without a size a picture has its own, by the resolution the file states (72 dpi if it states none), and is made smaller if it does not fit. With one of the two the other follows. |
| `fit` | With both: `"cover"` (default) fills the area and cuts off what is too much, `"contain"` shows everything, `"stretch"` distorts. |
| `scaling` | `"smooth"` (default), or `"pixelated"` to keep the dots square when the picture is enlarged, as for pixel art. Word always smooths, so the picture is written anew as a PNG with each dot repeated, up to 3600 dots along its longer side. An SVG stays as it is. |
| `crop` | What is cut off first, in percent of the picture: `{"left": 10, "top": 5}`. Word keeps the whole picture, so the cut can be undone there. |
| `alt` | A description for those who cannot see the picture. `"decorative": true` marks a picture that is passed over when the document is read aloud; such a picture has no `alt`. |
| `name` | The name Word shows for the picture; in a [group](#groups) lines can lead to it. |
| `align`, `above`, `below` | For a picture that is a block and stands in the text: where it stands, and the space around it. |
| `stroke` | A line around the picture. |
| `link` | Where a click on the picture leads: a web address, or `"#"` and a label of this document. |
| `rotate` | A turn clockwise, in degrees. |
| `opacity` | How much of the picture shows, from 0 to 1. Less lets what lies behind shine through. |
| `fallback` | For an SVG: a PNG or JPEG for programs that cannot show SVG (Word before 2016), named like `src`. Without it Hieratic draws one itself, 1600 pixels long, or 512 for a drawing with gradients, masks, filters or pictures. What it cannot draw (patterns, markers, text along a path) is told as a warning, and those programs show nothing in its place. |

A picture floats, with the text around it, when it says how the text meets
it:

| Property | Meaning |
| --- | --- |
| `wrap` | `"square"`, `"tight"`, `"top_bottom"`, `"behind"` (the text runs over it) or `"front"`. `"inline"` is the default. |
| `x`, `y` | The place: a length, or `"left"`, `"center"`, `"right"` and `"top"`, `"middle"`, `"bottom"`. |
| `x_from`, `y_from` | What the place is measured from: `"column"` (default), `"margin"`, `"page"`; and `"paragraph"` (default for a length), `"line"`, `"margin"` (default for a word), `"page"`. |
| `wrap_side` | Where the text flows: `"both"`, `"left"`, `"right"`, `"largest"`. |
| `distance` | The room the text keeps. |

A floating picture hangs on the paragraph it is written in. As a block of its
own it gets a paragraph that takes next to no room. 

A share such as `"50%"` is a share of the room the picture stands in: the
column of its section, less the indents of its paragraph, of a quote and of a
list. For a picture or a chart that floats and has `"x_from"` `"page"` or
`"margin"` it is a share of the paper, or of the width between the margins. A picture without a size is made to fit the width and the height of
the page of its section. Word takes pictures up to 22 inches; a larger one is
made smaller as a whole.

On the command line, `--file logo=path/to/file.png` parts name and path at
the first `=`; `--file=logo=path/to/file.png` in one word says the same. A
name has no `/` in it and at most 255 bytes. If the whole text is the path of
a file, it is taken whole, under its file name. A later `--file` with the same name takes the place of
an earlier one. All files together may have 512 MiB.

An SVG is read before it is taken, and only what draws goes into the document.
Most files need no care: what does not draw is taken out, and a warning says
what.

- Taken out: scripts and event handlers, movements (`set`, `animate`), links
  (what they surround stays), style sheets from elsewhere, fonts of the
  picture's own (`font`, `@font-face`), rules for certain screens, and content
  that Word does not show anyway: web pages inside the picture
  (`foreignObject`) and text that flows into a shape (`flowRoot`). If words
  are missing afterwards, turn the text into outlines before saving.
- Written out or put right, without a warning: a document type and the
  entities it declares, `@media screen` and `print`, a missing `xmlns`, and
  text stored as UTF-16 or in the table for western Europe. Notes that drawing
  programs leave in their own namespaces (Inkscape, Illustrator, Sketch,
  Figma, RDF, XMP) go as well.
- An `image` inside carries its picture as a `data:` address: PNG, JPEG, GIF,
  WebP or TIFF.
- Refused is what would leave a hole or cannot be told to be harmless: a
  picture or a part that lies in another file, an address hidden behind
  backslashes, a filter that covers more than 10 000 units each way, and parts
  that `use` each other to more than five million shapes.

Bitmaps are not decoded, only measured. One that is cut off (a PNG without
its picture data or its end, a JPEG without its last marker) is refused.
Bytes that a camera or a program left behind the end do no harm.

### Shapes and text boxes

```json
{
  "type": "textbox",
  "wrap": "square", "x": "right", "x_from": "margin",
  "width": "5cm",
  "fill": "#eef3fa", "stroke": "0.75pt navy",
  "content": ["This box floats at the right margin. It is as high as its text needs."]
}
```

Shapes are those of Word: they can be moved, coloured and filled with other
text there. As an entry of the content a shape is a block of its own, inside
a paragraph it stands in the line, and with `wrap` it floats like a
[picture](#pictures).

| Element | What it is | Properties of its own |
| --- | --- | --- |
| `rect` | A rectangle | `width`, `height`, `radius` for round corners |
| `ellipse` | An ellipse | `width`, `height`, or `radius` |
| `circle` | A circle | `radius`, or `width` |
| `textbox` | A box of text, without a line around it unless it says so | as `rect` |
| `shape` | A shape by its name | `shape`, `width`, `height`; `radius` for `"rounded"`; `tip` for a callout: the point `[x, y]` it points at, from its top left corner |
| `polygon` | Straight sides | `points`, or `sides` (3 to 100, all equal) and `size`; `width`, `height` |
| `curve` | An outline of your own | `path`, `view`, `width`, `height` |

A `rect` takes an `outset` by which it is larger than its place. Across it needs
a `width` that is a length; in a line of text it takes that room. An outline
that crosses itself is filled as a whole; with `"fill_rule": "even_odd"` what is
enclosed twice stays empty. A point of a polygon or curve is a length or a share of the
drawing, such as `["50%", 0]`, which then needs a `width` and a `height`.

The names of shapes are `"rounded"`, `"pill"`, `"triangle"`, `"diamond"`,
`"arrow_right"`, `"arrow_left"`, `"arrow_up"`, `"arrow_down"`, `"chevron"`,
`"pentagon"`, `"tag"`, `"star"`, `"hexagon"`, `"cloud"`, `"callout"`,
`"heart"` and `"plus"`, and every name that Office files have, such as
`"flowChartDecision"`.

All of them also take:

| Property | Meaning |
| --- | --- |
| `content` | What stands inside: text, lists, tables, pictures. |
| `inset` | The distance from the edge to the content, 5pt by default. |
| `valign` | Where the content stands if it is less high than the shape: `"top"`, `"middle"`, `"bottom"`. |
| `color` | The colour of the text. Without it text on a dark fill is white. |
| `fill` | A colour, `"none"`, a gradient, a pattern or a picture. See below. |
| `stroke` | The line around it. Without `fill` and `stroke` a shape has a thin line. |
| `opacity` | How much of the fill and the line shows, from 0 to 1. |
| `shadow` | `true`, or an object with `paint`, `opacity`, `blur`, `distance`, `angle`. |
| `rotate`, `flip` | A turn clockwise in degrees, with the content; `"horizontal"`, `"vertical"` or `"both"`. |
| `link` | Where a click leads: a web address, or `"#"` and a label of this document. |
| `name` | The name Word shows. Lines in a group find the shape by it. |
| `alt`, `decorative` | A description for those who cannot see the shape, or that it is decoration only. |
| `align`, `above`, `below`, `wrap`, `x`, `y` and so on | As for a [picture](#pictures). |

A `width` is a length or a share such as `"50%"`. A shape with content is as
wide as the space and as high as its content needs, unless it says otherwise.
A share as `height` goes with a drawing that floats and has `"y_from"`
`"page"` or `"margin"`: with `"width": "100%"`, `"height": "100%"` and both
measured from the page, a shape covers the paper.

<a id="fills"></a>A fill as an object is one of these:

```json
{ "gradient": "linear", "stops": ["white", { "color": "accent1", "at": "70%" }], "angle": 90 }
{ "gradient": "radial", "stops": ["white", "red"], "focus": ["35%", "35%"] }
{ "gradient": "conic", "stops": ["red", "yellow", "red"] }
{ "pattern": "stripes", "color": "navy", "background": "white", "gap": "3mm", "angle": 45 }
{ "tile": [{ "type": "paragraph", "text": "DRAFT" }], "gap": "4mm" }
{ "image": "server-room.jpg", "fit": "cover" }
```

| Property of a gradient | Meaning |
| --- | --- |
| `stops` | The colours, each alone or as an object with `color` and the place `at`. |
| `angle` | The direction of a linear gradient, or where a conic one begins. |
| `center`, `radius` | The middle of a radial or conic gradient and how far a radial one reaches, as shares of the shape. |
| `focus`, `focus_radius` | Where a radial gradient begins. |
| `space` | The colour space the colours are mixed in, such as `"oklab"`, `"oklch"`, `"hsl"` or `"linear-rgb"`. |
| `steps` | A number of even colours in place of a smooth change. |
| `repeat`, `mirror` | How often it is repeated, and whether every second time backwards. |

Patterns are `"stripes"`, `"grid"`, `"dots"` and `"checks"`. With only a
`color` and a `background` Word draws them in a size of its own; with a `gap`,
`thickness` or `angle` they look as asked. A `tile` is content that is
repeated over the whole shape, with a `gap` between and an `angle`; it takes
the same drawings and texts as a shape. A picture covers the shape, or is
distorted with `"fit": "stretch"`; it cannot be an SVG.

Word has linear and radial gradients from the middle and a few small patterns.
Everything else is drawn here, as a picture in the size of the shape. Where
Word takes only one colour (cells of a table, the shade behind a paragraph,
lines of boxes), the middle colour is used, and a warning says so. LibreOffice
shows gradients in lines and letters in one colour.

A `stroke` as an object takes `thickness`, `paint` (a colour, or for lines that
are drawn a gradient), `dash`, `cap` (`"butt"`, `"round"`, `"square"`), `join`
(`"miter"`, `"round"`, `"bevel"`) and `miter_limit`. A `dash` is `"solid"`,
`"dotted"`, `"dashed"`, `"dash-dotted"`, each of the last three also with
`densely-` or `loosely-` before it, or a list of lengths, in which `"dot"` is
as long as the line is thick: `{"array": ["6pt", "2pt", "dot", "2pt"],
"phase": "3pt"}`. This holds for drawings, dividers and inline boxes; borders
of tables and paragraphs take the kinds Word has.

The `path` of a `curve` is a text in the notation of SVG paths
(`"M 0 0 L 100 50 Z"`), or a list of steps: `{"move": [x, y]}`,
`{"line": [x, y]}`, `{"quad": [x, y], "control": [x, y]}`,
`{"cubic": [x, y], "from": [x, y], "to": [x, y]}`, where `from` and `to` are
the control points at its beginning and its end, and `{"close": true}`
(`"smooth"` for a way back without a corner). With `"relative": true` the
points are seen from where the last step ended, and `"control": "auto"` goes
on from the step before without a corner. `view` is
the area it was drawn in, such as `[24, 24]` for an icon.

Word has no shapes in notes, and none in the text of another shape; place
them on top of each other in a group instead. Text in a shape takes no table
of contents, no notes and no page or column breaks. A heading in a text box
is listed in the table of contents.

The height of a shape that follows its content is an estimate until Word lays
the text out, which it does when the file is opened. Programs other than Word
may show the estimate. A box that is given a `height` keeps it, and text that
does not fit is cut off there; a rectangle or an ellipse too low or too narrow for text is an error.

### Lines

```json
{ "type": "line", "length": "3cm", "end": "arrow", "stroke": "1.5pt navy" }
```

A `line` has a `length` (all the width by default) and an `angle` (0 to the
right, 90 down), or goes `from` a point `to` another. `start` and `end` say
what stands at its ends: `"arrow"`, `"triangle"`, `"stealth"`, `"circle"` or
`"diamond"`. `route` is `"straight"`, `"elbow"` (right angles) or
`"curved"`. `stroke`, `opacity`, `shadow`, `name`, `alt`, `link` and the
place are as for shapes.

### Groups

A `group` holds `elements` that Word moves and sizes as one: shapes, lines,
pictures and groups. The first lies at the back. `x` and `y` are the place of
each from the top left corner of the group. A line can lead from one
element to another by their names:

```json
{
  "type": "group",
  "alt": "An order is checked and then sent",
  "elements": [
    { "type": "shape", "shape": "rounded", "name": "check", "content": "Check", "width": 100, "height": 40, "fill": "accent1" },
    { "type": "rect", "name": "send", "content": "Send", "x": 180, "width": 100, "height": 40 },
    { "type": "line", "from": "check", "to": "send", "end": "triangle" }
  ]
}
```

A line meets an element at the side that faces the other end, or at the one
it names: `{"shape": "send", "side": "top"}`. The lines hold on
to what they join: move a shape in Word, and they follow. For that Word needs
a drawing canvas, so such a group is written as one, and once more as a group
for programs that know no canvas. In a group with `rotate` the lines stay where
they are drawn, since a canvas cannot be turned.
A line can lead to anything in the group with a `name` except other lines. It
meets the outline of a polygon, a curve and the common named shapes, and other
named shapes at the middle of a side of their box.
In a group sizes are lengths. A shape with content needs a `width` and a
`height`, and a line with an `angle` a `length`.
`width` or `height` of the group brings all of it to size; text keeps
its own. A group also takes `rotate`, `name`, `alt`, `decorative`, `link`,
`align` and the properties of a floating picture. Groups lie in groups up to
8 deep.

### Codes to scan

```json
{"type": "barcode", "value": "https://example.org/pay/42", "width": "3cm"}
{"type": "barcode", "kind": "ean13", "value": "400638133393"}
["Order ", {"type": "barcode", "kind": "code128", "value": "PO-2026-0042", "height": "1cm"}]
```

| Property | Meaning |
| --- | --- |
| `value` | What the code says. |
| `kind` | `"qr"` (default), `"aztec"`, `"datamatrix"` and `"pdf417"` for any text; `"code128"` for letters, digits and simple signs, `"code39"` for capitals, `"itf"` for digits; `"ean13"`, `"ean8"`, `"upca"` and `"itf14"` for the numbers of goods; `"gs1-128"` and `"gs1-datamatrix"` for parts with their identifiers in brackets: `"(01)04012345678901(10)AB1"`. |
| `level` | How much may be covered or damaged: `"low"`, `"medium"`, `"quartile"`, `"high"`; for `qr`, `aztec` and `pdf417`. |
| `shape` | `"square"` or `"rectangle"` for a Data Matrix. |
| `width`, `height` | The size with the free space around. By default large enough to be scanned from close by. |
| `show_value` | Whether the text stands below the bars. |
| `quiet` | `false` leaves out the free space around, which scanners need. |
| `color`, `background` | Dark on light, or scanners fail; a warning says so. |
| `alt`, `name`, `align`, `above`, `below` | As for a [picture](#pictures). |

A check digit is worked out if it is left out, and checked if it is there. The
codes are drawings of Word, not pictures, so they stay sharp in any size. Every
kind was read back from pages of Word with a scanner.

### Placed, moved and hidden content

```json
{"type": "place", "align": "top right", "dy": "5mm", "content": ["DRAFT"]}
{"type": "rotate", "angle": -10, "content": [{"type": "paragraph", "text": "PAID", "size": 28, "color": "red"}]}
["by ", {"type": "redact", "text": "Jane Example", "reason": "Section 7(2)"}]
{"type": "fit", "width": "8cm", "height": "4cm", "content": ["…"]}
{"type": "choose", "height": "5cm", "options": [["The long version"], ["Short"]]}
```

| Element | Meaning |
| --- | --- |
| `place` | `content` that takes no room: at the height the text has come to, or with a vertical part in `align`, as in `"bottom right"`, on the page as a whole. `dx` and `dy` move it, `behind` puts it behind the text. With `"float": true` it stands at the top or bottom of the page and the text makes room; `scope` and `clearance` as for a [figure](#figures-and-captions). |
| `move` | Drawn away from its place by `dx` and `dy`. |
| `rotate` | Turned clockwise by `angle`, in degrees or as `"0.25turn"`, around `origin` (the centre, or such as `"top left"`). |
| `scale` | `x` and `y`: shares such as `"150%"`, or the size to reach. Negative ones mirror. |
| `skew` | Slanted by the angles `ax` and `ay`, each less than 80 degrees. |
| `hide` | Keeps about its room. |
| `redact` | Blacked out: `text` in a line, or `content` for blocks, with a `reason` on the bar. `words` or `height` say how large it is, `fill` its colour, and `"shown": true` shows it after all. |
| `fit` | Made smaller until it fits into `width` and `height`; with `grow` also larger. What does not fit at a tenth of its size stays as it is, with a warning. |
| `choose` | The first of the `options` that fits into `width` and `height`, or else the last. |
| `flush` | Nothing: placed content always comes before what follows. |

`rotate`, `scale`, `skew` and `move` keep the room the content has where it
stands; with `reflow` they take what they cover. They work on text, on whole
blocks, and on one shape, picture, code or group, which stays what it is, also
inside each other, up to 8 deep, and in a `place`. The words and lines of a
drawing grow with it. Where the one drawing says how it stands, with `align`,
`above`, `wrap` and so on, what is made of it stands there. `scale` with a
different `x` and `y` changes the form of a box, but not that of its letters.
Words that were slanted can be slanted once more only by little. Notes keep
their size, as they stand at the end of the page. What is wrong in a version
that `choose` does not take, or under a `hide`, is told as well.

What is under `hide` and `redact` is not in the file, also not its names, links
and descriptions; only its rough size is. The bar of a `redact` and the blanks of
a `hide` grow in coarse steps, so that their length gives little away. A `hide`
takes what a `box` takes, and `columns`; sections and the list of works it does
not take, nor more than some hundred pages.

Hieratic does not lay out pages. How large content is, it works out from tables
of the widths of letters, so `fit` and `choose` leave some room, and a frame of
turned text can be a little larger than the text. The room there is, is that of
the page, the column, the cell or the box it stands in; where Word shares out
the width of a table by what is in it, all its columns count alike.

Word turns and slants only drawings, so such content stands in a text box, where
there is no table of contents, no page break and no note. LibreOffice shows the
text in it without the turn when it is mirrored or slanted, a slanted picture
only turned, and words that run up or down within a line at the start of it. A
drawing that reaches beyond its room is made as small as that room there; with
`reflow` it has the same size in both.

### Charts

A `chart` draws numbers. It stays a chart in Word: its look can be changed
there, and "Edit data" opens its numbers, which travel along in a small
workbook.

```json
{
  "type": "figure",
  "caption": "Revenue by quarter",
  "content": [{
    "type": "chart",
    "kind": "column",
    "labels": ["Q1", "Q2", "Q3", "Q4"],
    "series": [
      { "name": "2025", "values": [120000, 135000, 128000, 160000] },
      { "name": "2026", "values": [140000, 151000, null, 182000] }
    ],
    "format": "currency:EUR",
    "value_axis": { "title": "Revenue" }
  }]
}
```

| Property | Meaning |
| --- | --- |
| `kind` | `"column"`, `"bar"` (lying, good for long names; the first stands at the top), `"line"`, `"area"`, `"pie"`, `"donut"`, `"scatter"`, `"bubble"` or `"radar"`; and `"waterfall"`, `"funnel"`, `"histogram"`, `"box_plot"` and `"pareto"`, see [below](#waterfalls-funnels-histograms-box-plots-and-pareto-charts), and `"sunburst"` and `"treemap"`, see [further below](#sunbursts-and-treemaps). |
| `labels` | What the numbers belong to. `categories` says the same. |
| `series` | The numbers: each with a `name` and `values`, one for each label, `null` where there is none. See below. |
| `stacked`, `stacking` | `"stacked": true` puts columns, bars, areas or lines on each other; `"stacking": "percent"` shows them as shares of 100 percent. |
| `value_axis`, `label_axis` | The axes by what they show. `x_axis` and `y_axis` name them by how they lie: the `x_axis` of a `"bar"` chart is that of the values. `y2_axis` is the second axis. |
| `format` | How numbers are written, in the language of the document: `"number:1"`, `"percent"` (0.25 is 25 %), `"currency:EUR"`, `"currency:EUR:0"`, or a number format of Excel such as `"#,##0.0"`. |
| `show_values` | The numbers stand at their marks. An object as `labels` says more: `category`, `percent` (for pies and rings), `position`, `format`; the names are then given as `categories`. |
| `legend` | `"top"`, `"bottom"`, `"left"`, `"right"`, `"none"`. By default there is one when there is something to tell apart. |
| `title` | A title inside the chart. A figure around it gives it a caption and a number instead. |
| `colors` | Colours for the series, or for the slices of a pie. By default the accent colours of the theme, then darker and lighter ones. |
| `font`, `size`, `color` | The look of the text; by default the font of the theme at 9pt. |
| `smooth`, `markers`, `lines` | Curved lines; marks at the points; for `"scatter"` a line that joins the dots. |
| `gap`, `hole`, `filled` | The gap between columns or bars (0 to 500 percent of their width); the hole of a ring (10 to 90 percent); a filled radar chart. |
| `width`, `height` | All the width there is and 6cm (a sunburst: 10cm) by default. A share such as `"50%"` is one of the width. |
| `alt` | A description for those who cannot see the chart. Without one, its title and numbers are the description, up to 2000 characters. |
| `align`, `above`, `below` | As for a picture that is a block. |
| `wrap`, `x`, `y` and so on | A chart can float like a [picture](#pictures). |

A series can also have:

| Property | Meaning |
| --- | --- |
| `points` | For `"scatter"` the dots as `[x, y]`, for `"bubble"` the circles as `[x, y, size]`. The same can be written as three lists, `x`, `values` and `sizes`. |
| `kind` | Another form than the chart: columns, lines and areas go together. |
| `axis` | `"secondary"` reads the values from a second axis at the right. Use it with care: two scales in one chart are easily misread. |
| `color`, `colors` | Its colour, and colours of single marks in their order. |
| `dash` | The pattern of a line: `"solid"`, `"dotted"`, `"dashed"`, `"dash_dotted"`. |
| `labels` | `true`, `false` or an object, for this series only. |
| `trendline` | `"linear"`, `"exponential"`, `"logarithmic"` or `"moving_average"`. |

An axis takes `title`, `format`, `grid` (or `gridlines`), `hidden` and
`reversed`, and where it has numbers `min`, `max`, `step` and `log` (the
number each step multiplies by). Columns, bars and areas begin at zero unless
`min` or `max` says otherwise, because their length shows the value.

The signs between the digits of a chart (`1.234,5` or `1,234.5`) are those of
the computer it is opened on, as Word always does it; the currency and the
percent sign are placed as the language of the document has them.

A chart can also stand in a header, a footer, a note, a cell and a text box. A chart holds up to 255 series, 4000 labels and 20 000
values; each value counts as an element of the document.

#### Waterfalls, funnels, histograms, box plots and Pareto charts

These show one series. They are made of columns, bars and lines, some of them
without a colour, so that every program shows them, and "Edit data" opens the
numbers as you gave them: formulas work out the rest, and the chart follows
when a number is changed.

```json
{
  "type": "chart",
  "kind": "waterfall",
  "labels": ["Revenue", "Material", "Wages", "Profit"],
  "series": [{ "name": "Million €", "values": [48.6, -20.9, -14.6, null] }],
  "totals": ["Revenue", "Profit"]
}
```

| `kind` | What it shows |
| --- | --- |
| `"waterfall"` | Steps from one sum to the next: what is added and what is taken away. The labels named in `totals` are sums and stand on the axis; a `null` there is worked out, and a sum that does not fit the steps before it gives a warning. `colors` names up to three colours: for what is added, for what is taken away, and for sums. |
| `"funnel"` | Stages that become fewer, centred under each other. `"labels": {"percent": true}` writes shares of the first stage in place of the numbers. |
| `"histogram"` | How many of the `values` fall into each range; it has no labels. `bin_width` says how wide a range is, or `bins` how many there are; by default both are chosen so that the limits are round numbers. A value on a limit belongs to the range above it. |
| `"box_plot"` | How values spread. The series has `samples`, a list of values for each label. The box is the middle half, parted at the median; the whiskers reach to the last value within one and a half heights of the box, and dots show what lies beyond. |
| `"pareto"` | Columns from the largest to the smallest, whichever order you give, and a line of the share they make up together, read from `y2_axis`. |

#### Sunbursts and treemaps

These show parts that are made of parts: a `"sunburst"` as rings, the parts of
the first level inside, a `"treemap"` as rectangles in a rectangle. The size of
each is its share.

```json
{
  "type": "chart",
  "kind": "treemap",
  "title": "Revenue",
  "tree": [
    { "name": "Europe", "children": [
      { "name": "France", "value": 14 },
      { "name": "Spain", "value": 6 } ] },
    { "name": "Asia", "value": 24, "color": "#f2c14e" }
  ]
}
```

| Property of a part | Meaning |
| --- | --- |
| `name` | What it is called. Parts beside each other have different names. |
| `value` | How large it is, above zero. A part with `children` is as large as these are together and needs none. |
| `children` | The parts it is made of, up to 8 levels deep and 500 parts in all. |
| `color` | Its colour. The parts below it follow, paler in a sunburst. Without one each part of the first level takes the next colour of `colors` or of the theme. |

- The largest part comes first, whatever order you give, as Word sorts them too.
- The labels hold the names; `"show_values": true` or `"labels": {"value": true}`
  adds the values, and `"labels": false` leaves all out. A name that finds no room
  is left out, and a warning says so.
- Word writes the numbers by a format of the chart; a format with decimal places
  would be read differently by computers of other languages, so it gives a
  warning.
- Word has known these kinds since 2016. For other programs the same picture
  stands in the file as a group of shapes. A change in "Edit data" of Word does
  not reach that copy.

### Diagrams

A `diagram` is written in the notation of Mermaid and becomes shapes in Word:
each box can be clicked on and changed, and nothing is a picture. Iteru, the
sister project for diagrams, reads and lays it out.

```json
{"type": "diagram",
 "source": "flowchart LR\n  A[Order] --> B{In stock?}\n  B -->|yes| C[Ship]\n  B -->|no| D[Order goods]",
 "alt": "An order is checked and shipped, or the goods are ordered first."}
```

| Property | Meaning |
| --- | --- |
| `source` | The notation of Mermaid, with `\n` between the lines, or an object in the JSON of Iteru. Flowcharts, sequences, classes, states, entities, plans (`gantt`), mind maps, pies, timelines and the other kinds of Mermaid are known. |
| `width`, `height` | By default the letters are as large as those of the document (from 6pt to 40pt), and the diagram is made smaller if it does not fit. With one of them the other follows, but not beyond the page; with both it is made as large as fits into them. It is never bent. |
| `alt` | A description. Without one it is what the source says with `accTitle` and `accDescr`. |
| `name`, `decorative`, `align`, `above`, `below` | As for a [picture](#pictures). |
| `wrap`, `x`, `y` and so on | A diagram can float like a picture. |

It stands as a block, in a line of text, in a cell, a figure, a list and a
header. Word cannot open a file with shapes that hold text in a note, or with
shapes in the text of other shapes, so it is refused there; nor does a `group` hold one.

- The colours are those of the [theme](#the-document), unless the source names a
  `theme` of its own. Colours the source names itself stay as they are. Full
  colours follow when the theme is changed in Word; pale fills, which are mixed
  from them, do not. Letters whose colour the source does not name are dark or
  light, whichever reads better on what lies behind them. On a page or in a cell
  with a dark `fill` the diagram brings a light ground along.
- Of the text around only the font is taken over, not its indents, capitals or
  colours.
- A mistake in the source is reported with its line and column. So is a diagram
  so wide or so high that its letters would be smaller than 4.5pt on the largest
  page of the document: let it run the other way, or split it. With a
  `width` or a `height` it is drawn all the same. In a narrow cell the letters
  get as small as the cell makes them.
- Connections are lines that hold on to their boxes: move a box in Word, and they
  follow. A line stays as it is drawn where no line of Word runs nearly as it
  does (one that goes around other boxes, a second one between the same two, a
  loop) and where its ends are no plain arrows.
- A formula in a text is shown as plain words. Icons are `cloud`, `database`,
  `disk`, `internet`, `server` and those that Iteru knows besides; one it does
  not know is an error.
- Links lead to `http:`, `https:` and `mailto:` and keep the rules of all
  [links](#inline-elements); others are an error. Calls of scripts in the source
  do nothing.
- The source is not searched for [placeholders](#data), because `{{…}}` draws a
  hexagon there. Only a source that is one placeholder and nothing else,
  `"source": "{{plan}}"`, is taken from the data. In the JSON of Iteru braces
  mean nothing else, and placeholders in its texts are filled as everywhere.

### Formulas

Formulas are written in the notation of LaTeX, as in Medu. `math` is a
formula in a line of text, `equation` one on a line of its own. In Word they
are formulas, not pictures: a click on one, and it can be changed.

```json
{
  "hieratic": 1,
  "content": [
    ["The area is ", { "type": "math", "tex": "A = \\pi r^2" }, ", see ",
     { "type": "ref", "to": "gauss" }, "."],
    { "type": "equation", "label": "gauss",
      "tex": "\\int_{-\\infty}^{\\infty} e^{-x^2}\\,dx = \\sqrt{\\pi}" },
    { "type": "equation",
      "tex": "(a+b)^2 &= a^2 + 2ab + b^2 \\\\ &\\ge 4ab" }
  ]
}
```

In JSON every backslash is written twice, so that `\\` at the end of a line of
a formula becomes four. `{{` begins a [placeholder](#data); write `{ {` where
two braces are meant.

| Property | Meaning |
| --- | --- |
| `tex` | The formula. `&` aligns several lines at a sign, also in more than one pair of columns. |
| `formula` | The formula [from parts](#formulas-from-parts), instead of `tex`. |
| `number_lines` | Only `equation`: every line has a number of its own. In a line `\\notag` leaves the number out, `\\label{name}` names the line for a `ref`, and `\\tag{A}` shows (A) instead of a number. |
| `breakable` | Only `equation`: its lines may go on on the next page. A number of the whole then stands at the last line. |
| `font`, `size`, `color` | The font is "Cambria Math", which every Word brings; another one must be a font for formulas. Size and colour are those of the text around. |
| `alt` | The formula in words, for those who cannot see it. Without it Word reads the formula itself aloud. A formula has no place for a description in Word: that of an `equation` stands at the table it is in, that of a `math` is the title of an invisible control around it. |
| `within` | Only `equation`: counts within headings, as for a [figure](#figures); for all with `"styles": {"equation": {"within": 1}}`. |
| `numbering` | Only `equation`: a pattern with one counting sign such as `"(1)"` or `"[a]"`. Word counts the equations. One with a `label` has a number anyway, unless this is `"none"`. |
| `label` | Only `equation`: a name for references. A `ref` shows "Equation 1" in the language of the document. |
| `supplement` | Only `equation`: another word for "Equation" in references. |
| `above`, `below` | Only `equation`: the space around it, 6pt by default. |

What is known: fractions and binomials (`\frac`, `\dfrac`, `\tfrac`, `\cfrac`,
`\binom`), roots, `\left … \middle … \right` and `\big` to `\Bigg`, accents,
lines, braces and arrows above and below, `\overset`, `\underset`, `\substack`,
`\limits`, the alphabets `\mathbf`, `\mathbb`, `\mathcal`, `\mathfrak`,
`\mathsf`, `\mathtt`, `\mathrm` and `\boldsymbol`, `\text`, `\operatorname`,
`\textcolor`, `\cancel`, `\boxed`, `\phantom`, the environments `matrix` and
its kinds, `cases`, `array`, `aligned`, `gathered` and `split`, and the usual
signs and functions. A name that is not known is an error with a suggestion.

Word sets formulas in its own way, and some things are left to it:

- How large a part is (`\displaystyle`, `\dfrac`, `\Big`). A pair such as `\bigl( … \bigr)` grows with what it holds.
- `\mathcal` and `\mathscr` are the same letters.
- A sum and a function hold what they apply to. Hieratic takes what follows,
  up to the next sign such as `+` or `=`; this only matters when the formula
  is changed in Word.
- An `array` may have lines between its columns, and between its rows with
  `\hline`. Where both meet there is a small gap. Two `\hline` in a row are one.
- `\\\\[2mm]` adds room below a line or a row. Less room than usual, as with a
  negative length, is nothing Word knows.
- More than six growing brackets inside one another: the inner ones keep the
  size of the text.

An equation with a number or a description stands in a table without lines, the
number in its last column, because only so every program shows it at the margin; `inspect`
lists it as a table. In a header or footer an equation has no number. A
formula in an existing file is not changed.

With `number_lines` or `breakable` every line is a row of that table, and a
formula of its own for Word. The columns in which the lines meet are placed by
a guess at how wide the parts are; the lines meet exactly, but the whole may
stand a little beside the middle.

#### Formulas from parts

Instead of `tex` a formula may have `formula`, which puts it
together from JSON. This suits formulas with data in them and formulas a
program writes.

```json
{
  "hieratic": 1,
  "data": { "rate": 0.19, "steps": [1, 2, 3] },
  "content": [
    { "type": "equation", "formula": [
      "x", "=",
      { "type": "fraction", "above": ["a", "+", "{{rate}}"], "below": "b" }, "+",
      { "type": "root", "of": [{ "type": "scripts", "of": "y", "above": 2 }, "-", "1"] }, "+",
      { "type": "scripts", "of": "∑", "below": "i=1", "above": "n" }, "i"
    ] },
    { "type": "equation", "formula": [
      { "type": "styled", "of": "v", "bold": true }, "=",
      { "type": "matrix", "rows": [[{ "type": "each", "in": "steps", "as": "s", "content": ["{{s}}"] }]] }
    ] },
    { "type": "equation", "number_lines": true, "formula": { "type": "lines", "rows": [
      ["a", "= b + c"],
      { "cells": ["", "= d"], "label": "result" }
    ] } }
  ]
}
```

A string holds plain signs: every letter is a variable, `*` and `-` become the
signs of mathematics, and LaTeX in it is an error. A number is written out, or
with a power of ten if it is very large or small. An array puts parts one
after the other. Words from the data belong in a `text`. The other parts have a
`type`. Numbers, labels and tags belong to the lines of the whole formula, so
`lines` is then the outermost part.

| `type` | What it has |
| --- | --- |
| `fraction` | `above`, `below`; `line` (on), `brackets` (without a line and with brackets it is a binomial) |
| `root` | `of`, `index` |
| `scripts` | `of`, `above`, `below`; `limits` puts them above and below |
| `fenced` | `of` between `open` and `close`, which grow with it; `null` for none |
| `matrix` | `rows`, `open`, `close`, `align` |
| `cases` | `rows` of what is so and when |
| `lines` | `rows`, each an array of cells that meet at the sign the second one begins with, or an object with `cells`, `label`, `tag` and `number` |
| `accent` | `of`, `mark`: `hat`, `bar`, `vec`, `overbrace`, `underline` and the others of LaTeX |
| `styled` | `of`; `letters` (`double`, `calligraphic`, `script`, `fraktur`, `sans`, `mono`), `bold`, `italic`, `size`, `color` |
| `text`, `operator` | ordinary `text`; the `name` of a function, with `limits` as "lim" has them |
| `cancel`, `boxed` | `of`; `down` turns the line of `cancel` around |
| `tex` | a part in the notation of LaTeX |

## Inline elements

| Element | Other spellings | Meaning |
| --- | --- | --- |
| `span` | `text` | Text with text properties of its own, or a character `style`. |
| `strong`, `emph` | `bold`, `b`; `italic`, `em`, `i` | Strong and emphasised text, as the character styles Strong and Emphasis. |
| `underline`, `strike`, `highlight` | `u`; `strikethrough` | |
| `sub`, `super` | `subscript`; `superscript`, `sup` | |
| `smallcaps`, `upper`, `lower`, `overline` | `small_caps` | |
| `code` | `raw` | Inline code. |
| `quote` | | `content`, the words of others, between the quotation marks of the language; one inside another gets the inner marks, and `"quotes": false` leaves them out. Text properties are allowed. |
| `link` | `a`, `hyperlink` | `to`, `text`, `tooltip`. The target starts with `https:`, `http:`, `mailto:` or `tel:`, or is the `label` of an element of this document, with or without `"#"` before it. Anything else is refused. |
| `linebreak` | `br`, `line_break` | |
| `tab` | | |
| `space` | `vspace`, `v` | Room in the line: `"amount": "2cm"`, or `"1fr"` for all that is left. |
| `repeat` | | Fills the rest of the line with `content`: `"."`, `"·"`, `"-"`, `"_"`, or `" "` for nothing. What follows stands at the end of the line: `["Soup", {"type": "repeat", "content": "."}, "4.50"]`. Word sets the distance between the signs, so there is no `gap`. |
| `page_number`, `page_count` | `pagenumber`, `pagecount` | Fields that Word fills in. `numbering` writes the number in another way, such as `"i"` or `"- 1 -"`; with `"1 / 1"` a `page_number` shows how many pages there are as well. |
| `counter` | | A number that counts something of your own. See [Counters](#counters). |
| `mark`, `running` | | A text remembered for headers and footers, and the place there that shows it. See [Running texts](#running-texts). |
| `footnote`, `endnote` | | `text`, or `content` for a note of several blocks. See [Notes](#notes). |
| `field` | | `name`, `format`, and text properties. See [Fields](#fields). |
| `running_heading` | | `level`, `numbered`, and text properties. See [Fields](#fields). |
| `index_entry` | | A mark for the index. See [Index](#index). |
| `cite` | | A citation. See [Literature](#literature). |
| `ref` | `reference` | `to`, `form`, `supplement`, and text properties. See [References](#references). |
| `image` | `img`, `picture` | A picture in the line. See [Pictures](#pictures). |
| `chart` | | A small chart in the line. See [Charts](#charts). |
| `rect`, `circle`, `shape`, `line`, `group` and the others | | A drawing in the line. See [Shapes and text boxes](#shapes-and-text-boxes). |
| `barcode` | | A code in the line. See [Codes to scan](#codes-to-scan). |
| `move`, `rotate`, `scale`, `skew`, `hide`, `redact`, `fit`, `choose` | | See [Placed, moved and hidden content](#placed-moved-and-hidden-content). |
| `math` | `inline_math` | A formula in the line. See [Formulas](#formulas). |
| `comment` | | Text with a comment in the margin. See [Comments and tracked changes](#comments-and-tracked-changes). |
| `inserted`, `deleted` | | Text marked as a tracked change. |
| `control` | | A place the reader fills in. See [Places to fill in](#places-to-fill-in). |

The address of a link is checked, because it ends up as something a reader
clicks on: no control characters, no characters that hide or reverse text,
no spaces, quotes or angle brackets, and `%` only in front of two hexadecimal
digits. A web address names a host, written in ASCII (an international name
in its `xn--` form). Letters outside ASCII after the host are
percent-encoded.

### Notes

```json
["The room draws 63 kW", {"type": "footnote", "text": "Measured in May."}, "."]
```

Footnotes and endnotes are real notes: Word numbers them, moves them with
the text and keeps them on the right page. A note with `content` holds
several blocks, for example paragraphs, a list or a table. A note cannot
stand in a header, a footer or another note, and it holds no headings, tables
of contents or page breaks: Word keeps those to the text of the document.

`footnotes` and `endnotes` at the document set how they look:

| Property | Meaning |
| --- | --- |
| `numbering` | A single [counting sign](#numbering-patterns) such as `"1"`, `"i"` or `"a"`; `"*"` for the signs *, †, ‡, §. |
| `start` | The number of the first note, 1 to 16383. |
| `restart` | `"never"`, `"section"`, or for footnotes `"page"`. |
| `position` | Footnotes: `"page_bottom"` or `"beneath_text"`. Endnotes: `"document_end"` or `"section_end"`. |

The styles `footnote`, `endnote`, `footnote_ref` and `endnote_ref` set the
text of the notes and the raised numbers.

### Fields

`{"type": "field", "name": "title"}` is text that Word works out and keeps up
to date.

| `name` | Shows |
| --- | --- |
| `date`, `time` | Today's date and the time, whenever the document is opened. |
| `created`, `saved`, `printed` | When the document was created, last saved and last printed in Word. A document that Word has not saved yet has no such date, and Word shows a row of zeros and X. |
| `author`, `title`, `subject`, `keywords`, `company` | The properties of the document (`info`). |
| `file_name` | The name of the file. |
| `section`, `section_pages` | The number of the section, and how many pages it has. |
| `property` | A property of the document's own: `{"type": "field", "name": "property", "property": "Project"}`. The property must stand in `custom` of `info`. |
| `merge` | A column of the list Word's mail merge is run with: `{"type": "field", "name": "merge", "column": "Last Name"}`. `before` and `after` are texts around the value that go if it is empty. |
| `merge_record`, `next_record` | The number of the letter in a mail merge; and the step to the next row of the list, as on a sheet of labels. |

Dates and times take a `format` in Word's own notation, such as
`"d MMMM yyyy"` or `"yyyy-MM-dd HH:mm"`.

`{"type": "running_heading"}` is a field of its own, for headers and
footers: the heading the page belongs to, which is the first heading that
starts on the page, or else the last one before it. `"pick": "last"` takes the
last heading on the page, and `"before"` the last one before the page begins. `level` chooses the level
of the headings (1 by default). Where headings are numbered the number
stands in front; `"numbered": false` leaves it out.

What Hieratic knows is written into the fields, so the text is there in
programs that do not work fields out: the properties, and for a running
heading the first heading of the document. Word replaces it page by page.

One thing seen in Word for Mac 16.118: when a document of up to three pages
is turned into a PDF by a script straight after opening, Word shows the last
heading on every page and can cut the text of the header short. The same
happens with a copy that Word itself has saved, so it does not come from the
file. Documents of four pages and more came out right every time.

### Numbering patterns

A pattern is a text with signs that count; a number of several levels uses one
sign for each, and the last one again for deeper levels.

| Sign | Counts |
| --- | --- |
| `1` | 1, 2, 3; `01` writes at least two digits, up to `00001` |
| `a` `A` | letters: a … z, aa, bb |
| `i` `I` | Roman numbers |
| `*` | `*`, `†`, `‡`, `§` and on |
| `α` `Α` `א` `أ` | Greek, Hebrew and Arabic letters |
| `१` | Hindi digits |
| `一` `壹` | Chinese numbers, and those used on cheques |
| `ア` `イ` | Japanese katakana in both orders |
| `ㄱ` `가` | Korean letters |
| `①` | circled numbers, up to 20 |

Every other character stands as it is. Letters in words would count too, so a
word stands between two apostrophes: `"'Annex' A.1"`. A pattern has at most 100
characters.

The numbers are Word's own, so that they stay right when something is moved.
Two things Word does not know: pages and notes are not counted in Greek letters
or with three digits and more; and captions, equations and counters have no
field for `*`, `α`, `Α` and `壹`. There a hidden field counts and the number is
text, which stays as it is when something is added in Word; in a file that is
changed these signs are refused. Versions of Word before 2010 and other
programs may show 1, 2, 3 for Greek letters and for three digits and more.

### Counters

```json
["Exhibit ", {"type": "counter", "name": "exhibit", "numbering": "A", "label": "plan"},
 " of ", {"type": "counter", "name": "exhibit", "numbering": "A", "total": true}]
```

A `counter` counts something of your own in a line of text and is a field that
Word counts on.

| Property | Meaning |
| --- | --- |
| `name` | What is counted. `"figure"`, `"table"` and `"equation"` are the counters of these elements, and the name of a `kind` is that of its figures, so a hidden counter can change what comes next. |
| `step` | By how much it counts on (1). With 0 it shows the number again. |
| `set` | The number it gets instead. |
| `numbering` | A [pattern](#numbering-patterns), `"1"` by default. |
| `level` | Which level of the number is counted, 1 to 6; deeper levels start anew. |
| `within` | Counts anew under each heading down to that level, whose number stands before it. |
| `hidden` | Counts and shows nothing. |
| `total` | Shows the number at the end of the document and does not count. |
| `label`, `supplement` | A name for references, and the word in front of the number there. |

Counters stand in the text, not in headers, notes and shapes. A `step` other
than 1 and deeper levels are numbers that Word is given, so what is added in
Word before them does not move them. In a file that is changed a counter counts
on by one, shows the number (`"step": 0`) or is `set`. Headings, notes and pages
are not counted this way.

### Running texts

```json
"page": {"header": [[{"type": "running", "name": "sum", "pick": "before", "prefix": "Carried over: "}]]}
```

A `mark` in the text remembers a `text` under a `name` without showing it, and
`running` shows it in a header or a footer: with `pick` the `"first"` mark on
the page or else the last one before it, the `"last"` up to the end of the
page, or the last one `"before"` the page. `prefix` is shown only if there is a
mark. This gives the first word of each page as in a dictionary, or the sum
that is carried to the next page. A mark may hold counters. One that stands
between two blocks, or in a heading, belongs to the paragraph that follows.

Word finds the text page by page and looks for letters that are printed, so
those of a mark are clear and as small as Word allows; whoever copies the text
of the page copies them too. LibreOffice shows the right texts, without the
`prefix`.

### Comments and tracked changes

```json
["The fee is ", {"type": "comment", "text": "£400 a month",
                 "comment": "Is this before tax?", "author": "Eleanor Whitcombe",
                 "date": "2026-12-01", "replies": [{"comment": "Yes."}]}, "."]
```

A `comment` shows `text` in the line, with the comment beside it in the
margin. Without `text` the comment stands at a point.

| Property | Meaning |
| --- | --- |
| `text` | The text the comment is about: any text, also with links and notes, but no other comment. |
| `comment` | What is said: words, spans, tabs and line breaks. |
| `author`, `initials` | Who says it. Without a name, the first author of the document (`info`) signs, or "Author". The initials are the first letters of the name. |
| `date` | When, as `"2026-01-31"` or `"2026-01-31T12:00:00Z"`. No date is stored unless one is given. |
| `resolved` | `true` marks the matter as settled; Word shows the comment greyed. |
| `replies` | Answers in order, each with `comment`, `author`, `initials`, `date`. Up to 100. |

Comments stand in the text of the document: Word takes none in notes,
headers and footers. A document has up to 20 000 comments and answers.

`inserted` and `deleted` mark text as a tracked change, which the reader
accepts or refuses in Word:

```json
["The fee is ", {"type": "deleted", "text": "£400"}, {"type": "inserted", "text": "£420"}, " a month."]
```

Both take `author` and `date` like a comment, and hold words, spans, tabs
and line breaks. Deleted text is not part of the text any more: a heading
is listed in the contents without it. `"track_changes":
true` at the document makes Word track what the reader changes from then on.

With `content` in place of `text` the two mark whole blocks: paragraphs,
headings, lists, tables. What is deleted is not part of the document any more:
it is not counted or listed, cannot have a `label`, and can hold paragraphs,
headings, lists, tables, quotes, code and links only. What is inserted can
hold everything but sections, the bibliography, the index and tables of
contents. Changes do not stand in one another. The end of the last
paragraph of a text, a cell or a note can be neither accepted nor rejected in
Word; if it belongs to a change, the end of the paragraph in front is marked
in its place, as Word does it.

```json
{"type": "inserted", "date": "2026-12-01", "content": [
  {"type": "heading", "level": 2, "text": "Liability"}, "It is limited to the value of the order."]}
{"type": "table", "rows": [["Switch", "2"], {"cells": ["Router", "1"], "change": "inserted"},
  {"cells": ["Hub", "4"], "change": {"kind": "deleted", "author": "Bo Lind"}}]}
```

A row of a table is marked with `change`: `"inserted"`, `"deleted"`, or an
object with `kind`, `author` and `date`. What is said above about blocks
holds for what stands in its cells too. All rows a cell spans have the same
`change`.

`was` marks a change of the look. On a piece of text it is an object with the
text properties it had, on a paragraph or a heading one with `style` and the
paragraph properties it had; `author` and `date` may be added. What is left
out was as in the text around, or as the style has it:
`{"type": "strong", "text": "now bold", "was": {}}` was plain before, and
`{"type": "paragraph", "align": "center", "was": {"align": "left"}, "text": "…"}`
was on the left. The piece of text holds only words, spans, tabs and line
breaks.

### Places to fill in

`{"type": "control"}` is a place the reader fills in; Word calls it a
content control. A document with `"protect": "forms"` can be changed nowhere
else. This part is about controls in a line of text; controls around blocks
follow below.

```json
["Plan: ", {"type": "control", "kind": "choice", "title": "Plan",
            "options": ["Basic", {"text": "Premium (24/7)", "value": "premium"}], "value": "premium"}]
```

| Property | Meaning |
| --- | --- |
| `kind` | `"text"` (default), `"choice"` (one of a list), `"combo"` (one of a list, or the reader's own text), `"date"`, `"checkbox"`. |
| `title`, `tag` | A name shown above the control while it is filled in, and a name for programs that read the document. |
| `value` | What it holds at first: a text, the value of a choice, a date as `"2026-01-31"`. |
| `placeholder` | What is shown in grey while it is empty, also when a reader empties it again. A sentence such as "Click or tap here to enter text." by default, in the language of the document (English, German, French, Spanish, Italian, Dutch, Portuguese, Polish, Swedish, Danish). |
| `options` | For `choice` and `combo`: texts, or objects with the `text` shown and the `value` stored. Up to 500. |
| `checked` | For `checkbox`. |
| `multiline` | For `text`: the text may have several lines. |
| `format` | For `date`: how the date is shown, from the parts `d`, `dd`, `ddd`, `dddd` (the name of the day), `M`, `MM`, `MMM`, `MMMM` (the name of the month), `yy`, `yyyy`, such as `"dd.MM.yyyy"` or `"dddd, d. MMMM yyyy"`; words stand between single quotes: `"d 'de' MMMM"`. `"yyyy-MM-dd"` by default. The names are those of the language of the text, in English, German, French, Spanish, Italian, Dutch, Portuguese, Polish, Swedish, Danish and Norwegian; in other languages Hieratic writes the English ones, until a date is chosen in Word. |
| `lock` | `"control"`: it cannot be removed. `"content"`: it cannot be changed. `"both"`. |
| `bind` | A name in the data of the document, see below. |
| `temporary` | The control goes away as soon as it is filled in, and leaves its text. |
| `frame`, `frame_color` | How the control shows itself while the document is worked on: `"box"` (default: a frame when it is chosen), `"tags"` (marks at both ends, all the time; Word for Mac puts them into a PDF too), `"none"`; and its colour. |
| text properties | The look of what is filled in. |

**Around blocks.** With `content` a control holds blocks: paragraphs, lists,
tables, also other controls. It gives a part of the document a name, locks
it, or is a place for a longer text:

```json
{"type": "control", "title": "Remarks", "placeholder": "Anything else that was agreed", "content": []}
{"type": "control", "title": "Terms", "lock": "text", "content": [
  ["The contract begins on ", {"type": "control", "kind": "date", "bind": "start"}, "."]]}
```

It has `title`, `tag`, `frame` and `frame_color` as above, a `placeholder`
that is shown while `content` is empty, and `lock`, which here can also be
`"text"`: the text is fixed, but the controls in it can be filled in, without
protecting the whole document. At the top level of the content a control may
also hold sections and the bibliography.

**Parts the reader can repeat.** With `items` in place of `content` the
control holds parts of the same kind, each a list of blocks, and Word shows a
plus to add another one, which is a copy of the one before. `item_title` is
what one part is called in Word's menu; `"adding": false` keeps the reader
from adding and removing parts. In a table, `repeat_rows` does the same for
the rows of the body: `true`, or an object with `title`, `tag`, `item_title`,
`adding`, `bind`, `frame` and `frame_color`. Rows that a cell spans are
repeated together, as one part.

**Data.** `bind` connects controls with data the document carries along as
XML. All controls with the same name show the same value, also in headers and
footers: what the reader writes into one of them stands in all. Give the value
at one of them; two different values are an error. And other programs can read
what was filled in from the XML, or write it: Word shows what stands in the
data when it opens the document.

```json
{"type": "table", "header": [["Item", "Number"]],
 "repeat_rows": {"item_title": "Item", "bind": "equipment"},
 "rows": [[[{"type": "control", "bind": "name", "value": "Switch"}], [{"type": "control", "bind": "serial"}]]]}
```

A name has up to 8 parts with points between them, such as `customer.name`; a
part begins with a letter from a to z and goes on with letters, digits, `_`
and `-`. Parts that repeat can be bound too. Then every part has data of its
own, and the names in it begin there: the first row above is
`equipment/item[1]/name`. A part the reader adds gets its data as well; if
the parts themselves are not bound, what is bound in them shows the same value
in every copy. The data stand in `customXml/item2.xml`, in the namespace
`urn:hieratic:form`: dates as `2026-01-31`, ticks as `true`, choices by their
`value`. In [new content](#new-content) for an existing file the controls share
the data the file has.

**Forms in the words of Medu.** A `field` with a `kind`, or with another
property of a form, is filled in by the reader as well:

```json
["Name: ", {"type": "field", "name": "name", "description": "Your full name", "width": "6cm"}],
[{"type": "field", "name": "news", "kind": "checkbox", "checked": true}, " Send me news"],
[{"type": "field", "name": "land", "kind": "choice", "options": ["Germany", "France"], "value": "France"}],
[{"type": "field", "name": "signature", "kind": "signature"}]
```

| Property | Meaning |
| --- | --- |
| `name` | What the field is called. Fields of text and lists of the same name show the same value. |
| `kind` | `"text"` (the default), `"checkbox"`, `"radio"`, `"choice"`, `"list"` or `"signature"`. |
| `description` | What to fill in: shown above the field, and in it while it is empty. |
| `value`, `checked` | What it holds at first. The `value` of a radio button says what it stands for. |
| `options`, `editable` | What there is to choose from, and whether one can write something else. |
| `lines` | More than one lets the reader begin new lines. |
| `read_only` | The field is there to be read. |
| `width`, `height` | The width of an empty field of text, `"1fr"` for the rest of the line; both for a signature, which is a line to sign on by hand. |
| `fill`, `stroke` | The colour behind the field and the line around it. |

It also takes the [text properties](#text-properties). Word does not watch over
`required`, `max_length`, `comb` and `password`, does not let go of the other
radio buttons of a name when one is chosen, and has no list that stays open;
each is said as a warning. `{"type": "field", "name": "date"}` without any of
these properties is a [field of Word](#fields).

### References

```json
["See ", {"type": "ref", "to": "fees"}, " on page ", {"type": "ref", "to": "fees", "form": "page"}, "."]
```

A reference points at an element with a `label`. It is a field as well: Word
keeps it right when numbers and pages change, and a click leads to the
element. Hieratic fills in what it can work out (numbers and texts, long
texts by their first 500 characters); page numbers are filled in by Word when
the document is opened. Until then the name of what is meant stands in place of
the page, such as the text of the heading or "Figure 1", and "…" for what has no
name. A text cannot refer to the element it stands in,
except by its page.

| `form` | Shows |
| --- | --- |
| `"normal"` (default) | The number of a numbered heading ("2.1"), the text of a heading without a number, the name and number of a figure or an equation ("Table 1"), the caption of a figure without a number, and the page for anything else. |
| `"number"` | The number alone, of a heading, a figure or an equation; otherwise as `"normal"`. |
| `"text"` | The text of the heading or the paragraph, or what `"normal"` shows for a figure. For an element without text of its own, such as a table, the page. |
| `"page"` | The page the element is on. |

`supplement` is the word in front: `{"type": "ref", "to": "limits",
"supplement": "Section"}` shows "Section 2.1". For a figure or an equation it
takes the place of its own word, and an empty text leaves that out.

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
| `columns` | How many, or the width of each: a length, a share of the table (`"30%"`), a part of what is left (`"1fr"`), or `"auto"`: beside columns with a part of what is left as wide as the content, otherwise an equal share. Worked out from the rows by default. At most 63. |
| `width` | The width of the table: a length, a share of the text width, or `"auto"`. |
| `header` | Header rows: bold, and repeated on every page the table runs over (`"repeat": false` turns that off). |
| `footer` | Rows at the end, such as a total, with a line above them. Word has no footer rows that come back on every page, so they stand once, at the end. |
| `header_columns` | How many of the first columns name their rows. They are bold, and a screen reader is told of them. |
| `rows` | The rows of the body. A row is an array of cells, or an object with `cells`, `height`, `exact_height`, `breakable`, `fill`, `header` and text properties for all its cells, in `header` and `footer` too. A height is that of the whole row, with the distance from the lines to the content. |
| `column_align`, `align` | The alignment of each column, and of the table on the page. |
| `stroke` | One line for everything, or an object with `outer`, `rows`, `columns`, `header`, `footer`, `top`, `bottom` and `all`. |
| `rules` | Lines at single places, see below. |
| `fill` | One colour, or an object with `all`, `odd`, `even`, `header` and `footer` for striped tables. The stripes count the rows between two headings. |
| `inset` | The distance from the edge of a cell to its content. |
| `grid` | `true` makes a layout grid: no lines and no bold header. |
| `above`, `below` | The space above and below the table. Word has no such property: the space above is a paragraph of that height, the space below is carried by the paragraph that follows, or by a small one in front of a table, a table of contents or an index. If what follows wants a space above it as well, the larger one counts. |
| `breakable` | `false` keeps every row on one page. |
| `row_heights` | The least heights of the rows, with the header rows: one for all, or a list whose last entry holds for all that follow. `"auto"` leaves a row as high as its content. |
| `style`, `label` | A [table style](#table-styles), and a name for links. |
| `parts` | Which parts of the style are shown, see there. |

A cell is content, or an object with `content`, `colspan`, `rowspan`, `column`,
`align`, `valign`, `fill`, `stroke`, `inset`, `breakable` (for the whole row) and
text properties. Cells that a
row leaves out are added empty. Tables may stand inside cells.

Rows, places and lines can be set one by one:

```json
{
  "type": "table",
  "columns": ["1fr", "auto", "auto"],
  "header": [["City", "2025", "2026"]],
  "header_columns": 1,
  "rows": [
    {"header": 1, "fill": "#e8eef4", "cells": [{"colspan": 3, "content": "North"}]},
    ["Kiel", "120", "131"],
    ["Bremen", {"column": 3, "content": "88"}]
  ],
  "footer": [["Together", "120", "219"]],
  "rules": [{"under": 3, "from": 2, "stroke": "1.5pt red"}, {"after": 1, "stroke": "0.5pt #999"}]
}
```

- `header` in a row makes it a heading of the rows after it, at a level from 1
  to 6: bold, and never alone at the end of a page. Word repeats only the rows
  at the top of a table, not these.
- `column` in a cell is the column it begins in, counted from 1. The cells
  after it go on from there.
- `rules` are lines `under` a row or `after` a column, counted from 1 over the
  whole table; 0 is the top or the side where the table begins, and -1 the
  end. `from` and `to` limit them. They replace what `stroke` and the cells say
  there, also with `"none"`, and leave out cells that reach over the line.

### Grids

`grid` is a table without lines and without padding, for things that stand
side by side. Paragraphs in it keep the spacing they have in the text. It
takes all properties of a table, and two more:

| Property | Meaning |
| --- | --- |
| `column_gutter`, `row_gutter` | The room between the columns, and between the rows. |

```json
{"type": "grid", "columns": ["1fr", "1fr"], "column_gutter": "8mm", "rows": [["left", "right"]]}
```

Where nothing is coloured or framed, the room is part of the cells. With
`fill` or `stroke` each cell is a card of its own, and empty columns and rows
stand between them; then a grid has at most 32 columns, `stroke` is one line
for all cells or stands at single cells. A grid with a table `style` has no room between its cells.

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
| `binding` | `"right"` for pages bound on that side, as in Arabic and Japanese books. |
| `columns`, `column_gutter`, `column_rule` | Text columns: how many, or the width of each, such as `["5cm", "1fr"]`; the space between them, and a line between them. |
| `header`, `footer` | Content at the top and bottom of every page. An empty array removes one in a section. |
| `first_header`, `first_footer` | For the first page. If only one of the two is given, the other side keeps the usual header or footer; an empty array leaves it empty. |
| `even_header`, `even_footer` | For even pages. Word switches this on for the whole document; a side that is not given repeats the usual header or footer. |
| `header_distance`, `footer_distance` | Their distance from the edge of the page. |
| `header_ascent`, `footer_descent` | Instead: how far the header ends above the text and the footer begins below it, as a length or a share of the margin. Worked out from an estimate of their height. |
| `numbering`, `number_start`, `number_align` | How pages are numbered (`"1"`, `"i"`, `"I"`, `"a"`, `"A"` and other [counting signs](#numbering-patterns)) and from which number. Without a footer, the page gets one with the page number. A pattern such as `"- 1 -"` sets texts around it there, and `"1 / 1"` adds the number of all pages. |
| `line_numbers` | `true`, or an object with `every`, `start`, `distance` `restart` (`"page"`, `"section"`, `"never"`) or `count` (`"page"`, `"document"`), and `style` with text properties for the numbers of the whole document. Word writes them as 1, 2, 3 before the text, and in the look of the style `normal`: with a `fill` there they cover the words. |
| `stroke` | A border around the page. |
| `fill` | The colour of the paper, or any [fill](#fills); one that is more than a colour is a sheet drawn behind the pages. Word shows that of the document on screen; it prints it, and puts it into a PDF, only when "Print background colors and images" is switched on in Word. A section can have another colour: that one is a sheet drawn behind its pages, which is always printed. |
| `watermark` | What lies behind the text of every page, see below. `false` in a section takes it away there. |
| `background` | What is drawn behind every page, see [Backgrounds](#backgrounds). An empty array in a section takes it away there. |
| `valign` | Where the text stands between top and bottom: `"top"`, `"middle"`, `"bottom"`. |
| `start` | For sections: `"page"`, `"continuous"`, `"even"`, `"odd"`, `"column"`. |
| `template_section` | Which section of the template gives the page setup, headers and footers, counted from 1; see [Templates](#templates). |

The styles `header` and `footer` have a centred tab stop in the middle and a
right tab stop at the right margin, as in Word:

```json
"footer": [["Nordlicht Systems", {"type": "tab"}, {"type": "tab"}, "Page ", {"type": "page_number"}]]
```

### Pages that change

A page break can change the page from there on. What `page` names is different,
the rest stays, also the margins of the sides that are not named, and `null`
takes the header or the footer away. `number` is the number of the new page,
and `to` goes on at the next `"odd"` or `"even"` one.

```json
{"type": "pagebreak", "number": 1, "page": {"numbering": "1", "header": null, "landscape": true}}
```

`columns` sets content in columns on the page, with text over the whole width
before and after it. Word makes the columns equally high; a `colbreak` ends one
earlier.

```json
{"type": "columns", "count": 2, "gutter": "8mm", "rule": true, "content": ["…", "…"]}
```

Both become sections in Word. They stand in the content of the document or of
a `section`, not in tables, boxes and controls, and not on the cover. In a
file that is changed, a `section` does the same.

### Watermarks

```json
"page": {"watermark": "DRAFT"}
"page": {"watermark": {"text": "Confidential", "color": "red", "opacity": 0.25, "rotate": 0}}
"page": {"watermark": {"src": "logo.png", "width": "60%", "opacity": 0.15}}
```

A text is set in the middle between the margins, rising to the right, in
silver, half clear, and as large as fits. An object can say more:

| Property | Meaning |
| --- | --- |
| `text` | The text: one line of up to 200 characters, without signs that cannot be seen or that turn the text around. |
| `font`, `bold`, `italic` | The letters. The font of the document by default. |
| `size` | The height of the letters. Without it the text is as large as fits between the margins. |
| `color`, `opacity` | Silver and 0.5 by default. |
| `rotate` | A turn clockwise, in degrees: -45 by default, 0 sets the text level. |
| `src` | In place of `text`: a picture, named like any picture. It takes `width`, `height`, `fit`, `opacity`, `rotate`, `crop` and `fallback`. |

`"watermark": false` in the page setup of a section takes the watermark away
for that section; a section that says nothing keeps the one of the document.

Word keeps watermarks in the headers. A page without a header gets an empty
one, in every section as soon as one section has a watermark, so that it
cannot show through into a section that has none. Next to a header's own content the watermark hangs on a paragraph
one point high. A text or picture larger than Word allows (22 in) is made
smaller, keeping its shape. Hieratic does not measure letters: the width of the text is
estimated, and Word fits the letters into it, so they can come out a little
wider or narrower than in the font. A text of much more than a hundred
letters is set in two lines by Word for the Mac; a `size` that makes the
text wider than the page lets it run off the paper, as in Word itself.

### Backgrounds

```json
"page": {
  "background": [
    { "type": "rect", "width": "1cm", "height": "100%", "fill": "accent1", "stroke": "none" },
    { "type": "image", "src": "logo.png", "x": "17cm", "y": "1cm", "width": "3cm" }
  ]
}
```

`background` is drawn behind every page, the first at the back. Shapes, lines,
groups and pictures are placed with `x` and `y` from the top left corner of
the paper, and a share of the width or height is one of the paper. (A picture
takes a length as its height; to cover the paper with one, use a `rect` with
the picture as its `fill`.) Other content, such as paragraphs and tables,
stands in one box as large as the paper, on top of what is drawn. Notes
and labels cannot stand there, as in a header.

The background is kept in the headers, like a watermark, and lies behind it.
`foreground` is the same and is drawn after it. It lies above the background,
and still below the text: Word draws all that repeats on every page behind the
text, so that a stamp over the words of every page is not possible. A single
drawing in front of the text has `"wrap": "front"`, or is a [`place`](#placed-moved-and-hidden-content).

### Covers

```json
{
  "type": "section",
  "cover": true,
  "page": { "valign": "bottom", "background": [{ "type": "rect", "width": "100%", "height": "100%", "fill": "navy" }] },
  "content": [{ "type": "paragraph", "text": "Annual report", "size": 40, "color": "white" }]
}
```

The first entry of the content can be a section with `"cover": true`. It takes
the paper and the margins of the document, also the one for binding, but of
columns, `valign`, headers, footers, page numbers, line numbers, the border,
the watermark and the background only what its own `page` says. The pages after it are counted from 1 (or from
`number_start`), and the first of them is the one `first_header` and
`first_footer` belong to. The field `page_count` still counts the cover. In
Word the whole cover can be taken away under "Insert, Cover Page".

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
  `footer`, `toc_heading`, `toc1` to `toc9`, `toc_figures`, `index_heading`, `index1` to `index9`, `bibliography`, `footnote`,
  `endnote`, the character styles `strong`, `emph`, `link`, `code_inline`,
  `footnote_ref`, `endnote_ref`, and the table style `table`.
- `heading` and `toc` set all levels at once; `paragraph` is another word for
  `normal`.
- Any other name makes a new style. `kind` is `"paragraph"` (default),
  `"character"`, `"table"` or `"list"`. `extends` names the style it is based
  on; `next` names the style of the paragraph that follows in Word.
- A style is used with `"style": "note"` on a paragraph, a span, a table or a
  list. A style of the wrong kind, or one that does not exist, is an error.

### Table styles

```json
"styles": {
  "figures": {"kind": "table", "size": 9.5, "table": {
    "stroke": {"all": "none", "bottom": "1pt accent1"},
    "inset": "4pt",
    "header": {"fill": "accent1", "color": "white"},
    "even": {"fill": "#eef3f8"},
    "last_row": {"bold": true, "stroke": {"top": "1pt accent1"}},
    "last_column": {"align": "right"}
  }}
}
```

In `table` stand the `stroke`, `fill` and `inset` of the whole table and the
looks of its parts: `header`, `last_row`, `first_column`, `last_column`, the
stripes `odd` and `even` (as many rows as `stripe` says; if it does not, as many
as the style it builds on has, or one), and
`odd_columns` and `even_columns`. A part takes `fill`, `stroke` (its edges),
`align`, `valign` and text properties. The text properties of the style itself
hold for all cells. A table style builds on `table`, the thin grey lines and
the bold header, unless `extends` names another one.

These are conditional formats of Word: they move along when a row is added or
sorted there, and they can be switched in "Table Design". A table shows every
part its style describes; `parts` switches them, as in `"parts": {"last_row":
false}` for a table without a total, with the names `header`, `last_row`,
`first_column`, `last_column`, `rows` and `columns` (the stripes). For a style
from a template say `true` for the last row, the outer columns and the stripes
of columns, if they are wanted. With a first column that stands out, Word
counts the stripes of columns from the second one. What a table or a cell says
itself wins over its style.

### List styles

```json
"styles": {
  "steps": {"kind": "list", "levels": [
    {"numbering": "1.", "color": "accent1", "bold": true},
    {"numbering": "a)"},
    {"marker": "–"}
  ]}
}
```

```json
{"type": "enum", "style": "steps", "items": ["First", ["Second", {"type": "enum", "items": ["part a", "part b"]}]]}
```

A level has a `marker` or a `numbering`, with `start` and `full`, the indents
`indent` and `body_indent` as in a list, and text properties for the look of
the mark. The last level is repeated for those below it. With a style it makes
no difference whether the element is a `list` or an `enum`. A list inside is
the next level of the style, unless it has a `marker`, a `numbering` or an
`indent` of its own. `start` sets another first number for one list. `marker`,
`numbering`, `full` and the indents cannot stand next to `style`, which says
them already. A list style of a [template](#templates) is named like one of
the document; each list counts for itself, and a paragraph
style it ties to a level is used for the entries of that level.

## Templates

```json
{"hieratic": 1, "template": "letterhead.docx", "content": [
  {"type": "heading", "level": 1, "text": "Offer"},
  {"type": "paragraph", "style": "Company note", "text": "In a style of the template."}
]}
```

`template` names a Word document (`.docx`) or Word template (`.dotx`,
`.dotm`) that was handed over like a picture: `--file
letterhead.docx=path/to/file.dotx` on the command line, `Files` in the
library. The document is written into it:

- **Styles.** All styles of the template are there. The built-in ones are
  found by the name Word gives them in every language, so `heading1`,
  `quote` or `caption` look the way the template says. Its other styles are
  named as Word shows them: `"style": "Company note"`. Where a style has
  several names with commas between them, the first is the one. A built-in
  style the template lacks comes from Hieratic. From the styles only what
  says how text looks is taken; anything else in that part stays behind.
- **Theme and fonts.** The colours and fonts of the theme are the
  template's, so `"color": "accent1"` is the company colour. [Fonts](#fonts)
  stored in the template come along, but for those that hold only some
  letters or that their maker keeps out of documents that are changed.
- **Page.** Paper size, margins, gutter, the number of columns of equal
  width and the space between them, and the distances of header and footer
  come from the last section of the template. What `page` says goes on top.
  So do columns of unequal width, borders around the
  page (not those drawn from a picture), line numbers, the way pages are
  numbered, the grid of lines and the direction of the text. What `page` says
  about one of these takes its place.
- **Headers and footers.** Those of the last section of the template are
  used, with their pictures and web links, wherever the document gives none
  of its own. Where the last section names none, it has those of the
  section before it, as in Word. A header for the first page belongs to the
  first section. A watermark of the document is set into them. A footer of
  the template also stands in the place of the footer that `page.numbering`
  would write by itself.
- **Other sections.** `"template_section": 1` in `page`, at the document or
  at a section, takes the first section of the template in place of the last
  one, and so on up to 100. A section that names one has nothing of the `page`
  of the document but its watermark and background (a cover not even these),
  and starts with the first page of that section if it has one of its own:

  ```json
  {"type": "section", "cover": true, "page": {"template_section": 1}, "content": "Annual report"}
  ```
- **Lists.** The list definitions of the template stay, so that its styles
  can use them, also those whose bullets are pictures (up to 50 such
  pictures); the lists of the document are added behind them. Its list
  styles can be used by their names: `{"type": "enum", "style": "Clauses",
  "items": […]}`.
- **Settings.** Only what says how text is set: tab stops, hyphenation,
  the compatibility mode, the language of the theme fonts, decimal sign.

What stays behind: the text of the template, its macros, comments, document
properties, protection, and everything else that is not named above. A
template with an object of another program embedded in a header or footer of a
section that is used is refused; the other sections are not read.

With a template the looks are the template's. `theme`, text and paragraph
properties at the document (all but `lang`), and `styles` that would change
a style the template has are refused, each with a message. `styles` may
add styles of your own, and these may build on a style of the template
with `extends`.

A template is read as carefully as any other input, since it may come from
anywhere:

- Only pictures stored in the file and links to web addresses (`http`,
  `https`, `mailto`, `tel`) are taken over, and a web address only as a
  link to click on, never as the place a picture is loaded from. A template
  whose theme, or a header or footer that is used, loads anything from outside, or holds an
  embedded object or a film from the web, is refused.
- Charts and diagrams (SmartArt) in headers and footers come along, a chart
  with the workbook of its numbers. A workbook that lies in another file, or
  holds macros or links, stays behind; the chart still shows its numbers, but
  Word cannot open them.
  Pictures may be PNG, JPEG, GIF, BMP, SVG, WebP or TIFF, and here also EMF and WMF,
  which older templates hold; each is looked at before it is passed on.
- Fields in headers and footers may show something about the document: page
  numbers, dates, properties, references, links to web addresses. A field
  that loads a file, runs a program or asks the reader (`INCLUDETEXT`,
  `INCLUDEPICTURE`, `DDE`, `LINK`, `MACROBUTTON`, `FILLIN` and the like)
  makes Hieratic refuse the template, and so does a field whose name is made
  up by another field, a link or a property field that takes its words from
  another field, and a field such as `AUTHOR "somebody"` that would change a
  property instead of showing it. The packed copy an old drawing carries of
  itself is left behind.
- Tracked changes in headers and footers count as accepted, and comments in
  them stay behind. Their bookmarks and drawings get numbers of their own, apart from those of the document.
- A file saved as "Strict Open XML", with other short names for Word's XML
  languages (`w:`, `r:`, `a:` and so on) or as UTF-16 is put into the usual form
  first and checked then, so that nothing can hide behind an unusual name. One
  that gives the short name of one of these languages to another is refused, and
  so is an old `.doc`.
- Of two styles with one identifier or one name the first counts, and a
  style without an identifier is left behind. A style of the template that
  has the name of a style Hieratic writes, but is of another kind, gets
  "(template)" behind its name.

## Data

A document may carry `data`, and its strings may hold placeholders. The
layout is written once, the data changes. This is the same small language
as in Medu, read by the same code (the crate `medu-template`), so one set of
data serves a PDF and a Word file alike. A
document without `data`, `let` or `components`, and without data handed
over from outside, is never searched for placeholders.

```json
{
  "hieratic": 1,
  "lang": "en-GB",
  "data": {
    "customer": "Example Ltd",
    "date": "2026-12-18",
    "rate": 0.2,
    "items": [
      { "text": "Consulting", "hours": 6.5, "price": 96 },
      { "text": "Travel", "hours": 1, "price": 120, "note": "Flat fee" }
    ]
  },
  "let": {
    "net": "sum(round(items.*.hours * items.*.price, 2))",
    "tax": "round(net * rate, 2)",
    "total": "net + tax"
  },
  "content": [
    "Invoice for {{customer}}, {{ date | date:long }}",
    { "type": "table", "columns": ["1fr", "25mm", "30mm"],
      "header": [["Item", "Hours", "Amount"]],
      "rows": [
        { "type": "each", "in": "items", "as": "it",
          "let": { "amount": "it.hours * it.price" },
          "content": [[
            ["{{it.text}}", { "type": "if", "test": "it.note", "content": [" ({{it.note}})"] }],
            "{{it.hours | number:1}}",
            "{{amount | currency:GBP}}"
          ]] },
        ["Net", "", "{{net | currency:GBP}}"],
        ["VAT {{rate | percent}}", "", "{{tax | currency:GBP}}"],
        ["Total", "", "{{total | currency:GBP}}"]
      ] },
    { "type": "if", "test": "total > 500", "content": ["Payable within 14 days."],
      "else": ["Payable on receipt."] }
  ]
}
```

**Placeholders.** `{{ name }}` is replaced by a value of the data; a path
such as `order.customer.name` or `items.0.price` leads into objects and
lists. A string that is nothing but one placeholder keeps the kind of the
value: `"columns": "{{cols}}"` may give a list, `"level": "{{n}}"` a number.
Write `\\{{` for two braces that are meant as text. A value that does not
exist is an error, unless a default stands in: `{{ note | default:'' }}`.
What the data contains is
never read as a placeholder, and in a text it is text: it cannot bring an
element or a field into the document. A value from the data that looks like
one, an object with a `type`, is an error where it would stand as content;
only the `sources` of a bibliography may be such objects. What the document
itself hands to a component with `with` may hold elements.

In a formula a text from the data stays a text as well: in
`"tex": "x = {{name}}"` signs like `\` and `_` in the data are shown as
they are, and a number such as 12 in `x^{{n}}` stays together. Only where the
placeholder is the whole formula (`"tex": "{{formula}}"`) is the data read as
one.

**Calculating.** `+ - * /`, brackets, comparisons (`== != < <= > >=`),
`and`, `or`, `not`. Numbers are decimal: `0.1 + 0.2` is `0.3`, and rounding
is commercial. `items.*.price` is the list of all prices; lists can be
calculated with entry by entry (`items.*.qty * items.*.price`). Functions:
`sum`, `avg`, `min`, `max`, `count`, `round(value, places)`, `abs`,
`join(list, ', ')`. `+` also joins two texts. `round` works on a list entry by
entry, dividing by zero is an error, and an entry that lacks the field asked
for is one too, so that no price is forgotten in a sum; in a test, in `count`
and before a `default` it is left out instead. A number is kept with 12
decimal places; one that is too large to calculate with (more than 24
digits) is an error and can be given as a text.

**Formats**, by the language of the document (`lang`, such as `en-GB` or
`de-DE`):

| Format | `en-US` | `de-DE` |
|---|---|---|
| `{{ 1234.5 \| number:2 }}` | 1,234.50 | 1.234,50 |
| `{{ 1234.5 \| currency:EUR }}` | €1,234.50 | 1.234,50 € |
| `{{ 0.19 \| percent }}` | 19% | 19 % |
| `{{ d \| date }}` (also `date:short`, `medium`, `long`, `full`, `iso`, `date:'DD.MM.YYYY'`) | December 18, 2026 | 18. Dezember 2026 |
| `upper`, `lower`, `default:value` | | |

`currency:EUR:0` and `percent:1` say how many decimal places there are;
`currency:EUR:auto` writes more than the two usual ones where an amount has
them, at most six. A pattern for dates is made of `D` `DD`, `M` `MM` `MMM`
`MMMM`, `YY` `YYYY` and `ddd` `dddd` for the day of the week; words in it stand
between apostrophes. Languages known for this are `de`, `en`, `fr`, `es`, `it`,
`nl`, `pt`, `pl`, `sv`, `da` and `nb`; others are written as in English.
Countries with ways of their own, such as Austria, Switzerland, Britain,
Canada or Brazil, are known as well.

**`let`** names values that are calculated once, at the top of the document
or for every round of an `each`. They may build on each other in any order.

**`each`** repeats its `content` for every entry of the list `in`. The
entry is called `item`, or what `as` says; `index` names a counter that
starts at 1. `empty` is used when the list has no entries. It may stand
wherever a list is written: among the blocks, in the `text` of a paragraph,
among the `items` of a list. In the `rows` of a table its content is a list
of rows.

**`if`** keeps `content` when `test` is true, and `else` otherwise. A value
that does not exist, an empty text, an empty list and zero count as false.

**Components** are pieces that are written once and used many times:

```json
{
  "hieratic": 1,
  "components": {
    "note": {
      "params": { "title": "Note", "body": "" },
      "content": [
        { "type": "paragraph", "fill": "#f4f6f8", "inset": "6pt",
          "text": [{ "type": "strong", "text": "{{title}}: " }, "{{body}}"] }
      ]
    }
  },
  "data": { "company": "Example Ltd" },
  "content": [
    { "type": "use", "component": "note", "with": { "body": "Prices are net." } },
    { "type": "use", "component": "note", "with": { "title": "Warning", "body": "Draft for {{company}}." } }
  ]
}
```

A component sees its parameters and the data, not the loop variables of the
place it is used in; hand those over with `with`.

**Ready templates.** `examples/templates` holds a letter, an offer, an
invoice, a contract, a report, minutes and a CV, in German, each with sample
data beside it:

```sh
hieratic render examples/templates/invoice.json --data examples/templates/invoice-data.json -o invoice.docx
```

The data of the invoice has the shape of Medu's, so one file gives the PDF
and the Word document.

**Data from outside.** `--data values.json` on the command line (`data` in
`Options` in the library) lays values over the document's own `data`, key
by key. `--csv items=table.csv` adds a table as a list of objects under a
name; its first line names the columns, and `--decimal ,` says that its
numbers are written with a comma. `hieratic expand` prints the document
with its data filled in, without writing a file: the places named in
problems are places in that document.

Filling in data is bounded: the filled document may consist of 2 000 000
values and hold 64 MiB of text, what `let` calculates may hold as much, one
calculated text is at most 1 MiB long, and looking up and calculating may
take 50 000 000 steps. It is then checked like any other document, and held to
all other limits as well.

## Changing a file

Say `order.docx` was written in Word and reads:

```text
Dear {{ customer.name }}, we confirm your order.
{{#each items as it}}{{ it.quantity }} x {{ it.name }}, {{ it.quantity * it.price | currency:GBP }}. {{/each}}
Total: {{ total | currency:GBP }}
Kind regards
```

This request fills it in and changes the closing:

```json
{"hieratic": 1, "edit": "order.docx", "lang": "en-GB",
 "data": {
   "customer": {"name": "Harbour Bakery Ltd"},
   "items": [{"name": "Till", "quantity": 3, "price": 800},
             {"name": "Training", "quantity": 1, "price": 900}]
 },
 "let": {"total": "sum(items.*.quantity * items.*.price)"},
 "changes": [
   {"fill": true},
   {"replace": {"Kind regards": "Yours sincerely"}}
 ]}
```

`edit` names a Word document (`.docx`) that was handed over like a picture.
`changes` says what to do with it. Whatever the changes do not name stays
as it is: parts of the file that nothing changes are copied byte for byte,
and in the others only the text that is named changes. Besides `edit` and
`changes` the request holds only [data](#data) (`data`, `let`,
`components`), `lang`, which says how numbers and dates are written,
`styles` for [new content](#new-content), and `track_changes`. A template (`.dotx`) that is changed
becomes a document (`.docx`).

| In a change | Meaning |
| --- | --- |
| `fill` | `true` fills the placeholders that stand in the text of the file with the data of the request. It is done first and once, however many changes ask for it. |
| `replace` | Texts to exchange, old to new, wherever they stand in the text of the file. |
| `bookmark`, `text` | New text between the two ends of a bookmark. |
| `control`, with `text` or `checked` | New text for a content control, or the tick of a checkbox. |
| `table`, with `row` and `cells`, `row` and `remove`, or `add` | New texts for the cells of a row, a row taken out, or new rows. |
| `block`, with `text` or `remove` | New text for a paragraph, or a paragraph or table taken out. |
| `add`, `after` | New paragraphs. |
| `image`, `src` | [Another file](#other-pictures) for a picture. |
| `content`, with `after`, `block`, `bookmark`, `control` or a cell | [New content](#new-content): headings, lists, tables, pictures, charts and so on, as in a new document. |
| `accept`, `reject` | `true` [accepts or rejects](#accepting-and-rejecting) the tracked changes of the file. |

A change says one thing: it names one place and what to do there. After the
placeholders are filled, the changes are made in the order they stand in, so
a later change sees what an earlier one wrote. See [Places in the
file](#places-in-the-file) for the changes that name a place.

The changes themselves may use the data as well: `{"replace": {"DRAFT":
"Final, {{ date | date:long }}"}}`.

### Placeholders in the file

They are written in Word, into the text, and say the same as in a document
written as JSON: paths, calculating and formats.

| In the file | Meaning |
| --- | --- |
| `{{ name }}`, `{{ customer.name }}`, `{{ total \| currency:EUR }}`, `{{ quantity * price }}` | A value. A line break in a text is a line break in the file. A value that does not exist is an error, unless a default stands in: `{{ note \| default:'' }}`. |
| `{{#each items}}` … `{{/each}}` | A part that is written once for every entry of the list, and left out if the list is empty. The entry is called `item`, or what `as` says: `{{#each items as it}}` … `{{it.name}}`. `index` names a counter that starts at 1: `{{#each items as it index n}}`. |
| `{{#if total > 500}}` … `{{/if}}` | A part that is kept when the test is true, and left out otherwise. A value that does not exist, an empty text, an empty list and zero count as false; `{{#if not paid}}` turns a test round. |
| `\{{` | Two braces that are meant as text. |

Where a part starts and ends decides what it holds:

- **In one paragraph:** the text between the two.
- **In a table:** whole rows. The start is the first placeholder of the
  first row and the end the last placeholder of the last row, usually in
  one row: `{{#each items as it}}{{it.name}}` in its first cell and
  `{{it.price}}{{/each}}` in its last. The start and the end may also have
  rows of their own, which go with them if they hold nothing else.
- **Each in a paragraph of its own:** everything between the two
  paragraphs, tables and headings included. The two paragraphs themselves
  go.

A paragraph that holds nothing but parts, all of which are left out, is
left out with them, so that no empty line stays behind. (The last paragraph
of a table cell or of the document stays, empty: Word needs it.)

Parts can stand inside parts. Word may store a placeholder in several
pieces, for example after a spelling correction; Hieratic puts the pieces
together, and the value takes the format of the piece the placeholder
starts in. A value is always text: braces or anything else in it are not
read again. Placeholders are filled in the text of the document, its
headers, footers, footnotes, endnotes, comments and text boxes. A file in which
`fill` finds no placeholder at all is an error.

**Pictures** come from the data as well. Put any picture where it is to be, as
large as it may get, and write the placeholder into its alternative text:
`{{ person.photo | picture }}Portrait of {{ person.name }}`. The value is the
name of a file handed over with the request, or a `data:` address. The picture
is shown whole inside the old frame, and the rest of the text becomes its
alternative text. If the value is empty, the picture goes. This works in parts
that repeat too, so every row of a table can have a picture of its own.

A paragraph that is the start or the end of a part goes with it, so it must
hold nothing else: no picture, no bookmark, no field, no end of a section.
A table cell, a text box, a header, a footer and a note always keep one
paragraph, and a table whose rows are all left out goes with them.

Bookmarks, pictures, tracked changes and content controls in a part that is
written several times get names and numbers of their own in every further
copy; a field that refers to a bookmark by its name still means the first
copy. Footnotes, endnotes and comments in it are written anew for each copy, and
so are charts and SmartArt with placeholders: what stands in them knows the
entry, so `{{ item.name }}` can stand in a footnote or stand for a number of a
chart. A comment takes its answers along. The numbers of equations are those of
the template until Word updates the fields.

Placeholders are not filled in text that a tracked change has deleted: they
stay as they are. A placeholder in the code of a field or
in a formula is an error, since nothing could fill it safely there.

### Exchanging texts

`replace` looks for each old text in the document, its headers, footers,
footnotes and endnotes, also in tables and text boxes, and puts the new one
in its place. The format stays: the new text takes the format of the place
the old one started at.

- A text is found within one paragraph, with the same upper and lower
  case, also if Word has stored it in several pieces. It is not found
  across a line break, a tab, a picture or a field, and not in text that a
  tracked change has deleted.
- All texts of one change are exchanged side by side: `{"A": "B", "B":
  "C"}` swaps them through, it does not turn A into C. Where two start at
  the same place, the longer one is taken. Changes are made one after the
  other, so a second change sees what the first one wrote.
- A text that is found nowhere is an error that names it, so nothing is
  missed silently. Neither text holds a line end or a tab.
- Text in a content control that is locked against changes is left alone.
  `fill` does fill in placeholders there: the lock is for the reader.
- Texts are exchanged after the placeholders are filled, so what the data
  brings is exchanged too. What an exchange brings is never read as a
  placeholder.

One request may hold 2000 changes, each with up to 500 texts; texts are
exchanged at up to 200 000 places.

### Places in the file

```json
{"hieratic": 1, "edit": "offer.docx", "changes": [
  {"bookmark": "customer", "text": "Harbour Bakery Ltd"},
  {"control": "plan", "text": "Premium"},
  {"control": "newsletter", "checked": true},
  {"table": 1, "row": 2, "cells": ["Desk", null, "330.00"]},
  {"table": 1, "row": 5, "remove": true},
  {"table": 1, "after_row": 3, "add": [["Lamp", "2", "90.00"]]},
  {"block": 4, "text": "Valid until 31 March."},
  {"block": 9, "remove": true},
  {"after": 4, "add": ["Prices are net.", {"text": "Terms", "like": 1}]}
]}
```

`hieratic inspect offer.docx` (in the library: `inspect`) prints what a file
holds, as JSON: its paragraphs and tables with their numbers and the start
of their text, the rows of its tables, its headers and footers with the pages
they stand on and what they hold, its bookmarks, its content controls and old
form fields with their kind and choices, its tracked changes with their
authors, its pictures, its charts with their numbers, and its placeholders. A program reads this before it writes its
changes.

**Numbers** of blocks, tables and rows count from 1 in the file as it was
handed over. They keep their meaning while the changes are made: taking out
block 3 does not make block 4 the third, and what is added has no number. A
block is a paragraph or a table of the text itself; the paragraphs inside a
table or a note have no number. A place that the placeholders leave out or repeat cannot be named by its number: let the data
fill such a part.

**Headers and footers** are named with `in`, as `inspect` calls them:
`{"in": "header 2", "block": 1, "text": "…"}`. Their blocks and tables are
numbered on their own, each part from 1, and every change that names a block, a
table or `after` can be made there. `"header"` without a number will do where
the file has only one. A header that several sections show changes on the pages
of all of them.

**A new text** takes the look of what it replaces: the paragraph keeps its
style, and the text the format of the first text that stood there. A line
end in the text is a line break, a tab a tab. The text is always text: it
is not read as a placeholder or as markup. A paragraph, a cell, a bookmark
or a content control that holds more than text, such as a picture, a link, a
field, a formula, a symbol, a footnote, a comment, a tracked change, a
section break or a content control inside it, is not given a new text,
because the new text would wipe that out: the change is an error that says
what is in the way. Use `replace` to exchange only the words.

| Change | What it does |
| --- | --- |
| `bookmark`, `text` | Puts the text between the two ends of the bookmark, in place of what stands there. The bookmark stays, so the place can be changed again. Its two ends must lie in one paragraph. An empty bookmark gets the look of the text beside it. |
| `control`, `text` | Puts the text into every content control that has this tag, or, if none has, this title. A control with a list of choices takes one of them, named by what is shown or by what is stored; a list that also takes other text takes any. If it held several paragraphs, one is left, which looks like the first. The words that ask for input go, and the text looks as text put in by a reader. |
| `control`, `checked` | Ticks a checkbox, or takes the tick away. |
| `table`, `row`, `cells` | Gives the cells of the row new texts, in their order; `null` leaves a cell as it is, and cells behind the last text are left alone. Cells that are joined count as one; downwards only the first of them takes a text. |
| `table`, `row`, `cell`, `text` | The same for one cell, named by its number. With `content` it takes [new content](#new-content). |
| `table`, `row`, `remove` | Takes the row out. A table keeps at least one row; cells that were joined with a cell of the row downwards stay joined, and keep its text. |
| `table`, `add`, `after_row` | New rows, each a list of texts. They go behind row `after_row`, at the start with 0, and at the end without it, and look like the row they follow; behind a heading row, like the row below it. Rows added behind the same row stand in the order of the changes. Where cells are joined downwards over the place, they are joined over the new row too, and its text for them is `null`. |
| `block`, `text` | Gives a paragraph a new text. A table is changed through its rows. |
| `block`, `remove` | Takes a paragraph or a table out. A paragraph that ends a section, or that keeps two tables apart, or that holds only a part of a field or of the text a comment is about (as the first and the last line of a table of contents do), stays: give it an empty text instead. |
| `add`, `after` | New paragraphs: texts, or `{"text": …, "like": n}`. They go behind block `after`, at the start with 0, and at the end without it. A new paragraph looks like the paragraph it follows, or like block `like`: a heading is added by naming a heading. |

The list in `add` may be empty, as it can come from data, and a number may
stand where a text is meant.

Bookmarks and content controls are found in the text, the headers, the
footers and the notes. A content control that is locked against changes is
not changed. A date control takes the text as it is given;
`{{ date | date:long }}` in the change writes a date as the reader expects.

The form fields that Word had before content controls are filled in with
`control` too, by their name (the bookmark name in their options): a text, a
choice of a list, or the tick of a checkbox. A content control with the same tag
or title goes first. A field that is not open for filling in is left alone, and
so is one that takes fewer characters than the text has: both are errors.

Some controls show a value that the file stores apart from its text: the
title on a cover page, or data that came with a form. Word puts the stored
value into them whenever it opens the file. So whatever changes the text of
such a control, be it `control`, `fill`, `replace` or a tracked change that
is rejected, changes the stored value too, and with it all other places that
show it. Where that cannot be done, as with a new text for a stored date, or
with copies in a repeated part that now show different texts, the control
goes on without the stored value, and keeps its text. A control that shows
its prompt is an empty one: a text put into it is stored, and the prompt
never is.

**Mail merge fields** of a file are filled by `fill` as well, if the data has
a value for at least one of them: `Last_Name` or `last_name` stands for the
column "Last Name", and `item.price` for a value of a repeated part. Then all
of them must be there. If the data knows none of them and the file has
placeholders too, the fields stay for Word. `inspect` lists the columns as
`merge_fields`.

The fields show what Word would show:

- The texts in front and behind that Word leaves out with an empty value (the
  number 0 is not empty). A line with nothing but empty fields goes, unless
  the file says that such lines stay.
- The looks of numbers (`\# "#.##0,00 €"`), of dates
  (`\@ "dddd, d. MMMM yyyy"`) and of letters (`\* Upper`, `Caps`, `Roman`,
  `CardText` …). Numbers are written in words in English, German, French,
  Spanish, Italian and Dutch, up to 999999. Word reads the signs in
  the look of a number by the settings of the computer; here the look itself
  says which sign stands in front of the decimal places, and `lang` where it
  does not. A text that is no number or date stays as it is.
- `IF`, with fields inside one another, with looks, paragraphs and tables in
  its texts. It compares as Word does: numbers as numbers, what stands in
  quotes on the left as text, large and small letters as different ones, `*`
  and `?` for any signs.
- Formulas such as `= { MERGEFIELD Price } * 1,19`, with brackets, `SUM`,
  `ROUND`, `MIN`, `MAX`, `AVERAGE`, `ABS`, `INT`, `MOD`, `IF` and others; `QUOTE`,
  `COMPARE`, `MERGEREC` and `MERGESEQ`.
- Address blocks and greeting lines, by the pattern in the field. The columns
  are those the file itself names for the parts of an address, or else the
  usual names, such as "First Name", "Vorname" or "Prénom".
- A field that only Word can work out, such as a link, a barcode or an `IF`
  with the number of the page in it, stays, with the values in its code. An
  address from the data must be one a link may have.

**For a whole list**, `records` names a list of the data, and the text of the
file is written once for each of its entries:

```json
{"hieratic": 1, "edit": "letter.docx", "lang": "en",
 "data": {"offer": 17, "people": [{"Last Name": "Byron", "City": "London"},
                                  {"Last Name": "Euler", "City": "Basel"}]},
 "changes": [{"fill": true, "records": "people"}]}
```

Merge fields and placeholders name the values of the entry; what it does not
have is looked for in the data. Each copy begins on a new page with page 1, has
notes, charts, headers and footers of its own, and "page 1 of 2" counts its own
pages if the file has one section. A value an entry lacks is empty. The fields
`NEXT` and `NEXTIF` go on to the next entry within a copy, as on a sheet of
labels, and `SKIPIF` leaves one out. In a file that was set up in Word as a
directory the copies follow one another without a new page. A list holds at
most 10000 entries.

### Other pictures

```json
{"hieratic": 1, "edit": "offer.docx", "changes": [
  {"image": "Logo", "src": "new-logo.svg"},
  {"image": 2, "src": "desk.jpg", "alt": "An oak desk", "fit": "cover"},
  {"in": "header 1", "image": 1, "src": "new-logo.svg"}
]}
```

A picture of the file shows another file and keeps its place, its frame, its
border and its effects. `image` says which one: by its number, counted in the
text or, with `in`, in a header or a footer, or by its alternative text, its
title or its name; every picture that is called so is exchanged, wherever it
stands. `hieratic inspect` lists them. A picture in a
note has no number and is called by its texts. `src` and `fallback` are those
of a [picture](#pictures) in a new document. A picture written by an old
program shows the bitmap of an SVG: the `fallback`, or the one Hieratic draws.

A picture in a text box is exchanged in both copies Word keeps of it. One in a
picture control that is locked is left alone with an error; if the control
takes its picture from data stored in the file, it lets go of that data.

`fit` says what happens if the new picture has another shape: `contain` (the
default) shows all of it, as large as fits into the old frame; `cover` fills the
frame and cuts off the rest; `stretch` distorts. What was cut off from the old
picture does not count. `alt` gives a new alternative text; without it the old
one stays. If nothing shows the old file any more, it is taken out.

### Charts of the file

```json
{"hieratic": 1, "edit": "report.docx", "changes": [
  {"chart": "Revenue by quarter", "title": "Revenue by quarter, 2027",
   "labels": ["Q1", "Q2", "Q3"],
   "series": [
     {"values": [140000, 151000, 149000]},
     {"name": "Plan", "values": [145000, 150000, null]}
   ]},
  {"chart": 2, "series": [{"points": [[1, 2.5], [2, 3.1]]}]}
]}
```

A chart of the file shows other numbers and keeps its form, its colours and
its place. `chart` says which one: by its number in the text, or by its title,
its alternative text or its name. `hieratic inspect` lists the charts with
their labels and numbers in the same words, so what it prints can be changed
and handed back.

| Property | Meaning |
| --- | --- |
| `labels` | What the numbers belong to, all of it anew; `categories` says the same. Where the chart counts in days, dates such as `"2027-01-31"`. Without it the labels stay. |
| `series` | All series anew, in their order, each with `values` (one for each label, `null` where there is none) or, for dots and circles, `points`. Each takes the look of the one that stood in its place, and its name if it has no `name`. A plain list of numbers will do. More series than there were look like the last one, in another colour of the theme; fewer take the last ones away. |
| `title` | The title in the chart; `""` takes it out. |
| `alt` | Another alternative text. Without it the old one stays, unless it told the numbers as Hieratic writes them: then it tells the new ones. |

The small workbook behind "Edit data" is written anew and holds what the chart
shows, nothing else: formulas or notes that somebody kept in it are gone. An
axis whose end was fixed and lies before a new number finds its end by itself.
With `track_changes` the old chart stands beside the new one until somebody
decides.

A change of the `title` or the `alt` alone leaves the numbers and the workbook
as they are. Labels on several levels stay if `labels` is left out; new ones
stand on one level.

A chart in a header or a footer is named with `in`, as a
[picture](#other-pictures) is; one in a note by its title, its alternative text
or its name. In a chart of dots and columns each series takes `points` or
`values`, whichever its form needs.

Where error bars or labels hold values of their own, the new numbers need new
ones, or they go, with a warning. A series can have:

| Property | Meaning |
| --- | --- |
| `errors` | How far the error bars reach from each value: a list for both sides, or `{"plus": […], "minus": […]}`; `null` takes them out. A series that had none gets some. |
| `x_errors` | The same for the bars that lie, where the marks are dots. |
| `label_texts` | The texts of labels that stand in cells of the workbook, `null` for a mark without one. |

A chart that took its numbers from a pivot table has numbers of its own
afterwards.

Waterfalls, funnels, histograms, Pareto charts, box plots, sunbursts, treemaps
and maps, whether Word made them or Hieratic, take:

| Property | Meaning |
| --- | --- |
| `labels`, `series` | As above, in one series. A histogram has no labels. A label that stays keeps its colour, wherever it stands now. |
| `samples` | In the series of a box plot, in place of `values`: a list of numbers for each label. A box plot of Word takes several series. One that Hieratic made does not keep the numbers it was made from, so they are always given. |
| `totals` | The labels of a waterfall that are sums. Without it those that were stay; `[]` for none. |
| `tree` | All parts of a [sunburst or a treemap](#sunbursts-and-treemaps) anew. Parts that stay keep their colour. |

A Pareto chart or a histogram that Hieratic made is changed like the columns it
is made of. Word finds places on a map that it does not know yet on the web,
when the file is opened; Hieratic itself never asks the web and says so in a
warning. The picture that stands beside each of these charts for other programs
is drawn anew: for a map it is a chart of bars.

Refused are a chart with more than 200,000 labels and numbers in all, and a
chart in a content control that is locked against changes.

A chart and a diagram (SmartArt) can also hold placeholders such as
`{{ year }}`: in titles, names and labels of a chart and in the texts of a
diagram. `fill` writes the values there; `{{#each}}` and `{{#if}}` have no
place in them. In the place of a number has to come a number, or an empty text
for a gap. In a chart that a repeated part repeats they mean the same each
time.

### New content

```json
{"hieratic": 1, "edit": "offer.docx",
 "styles": {"Prices": {"kind": "table", "table": {"header": {"fill": "accent1", "color": "white"}}}},
 "changes": [
  {"after": 4, "content": [
    {"type": "heading", "level": 2, "text": "Delivery"},
    ["We deliver within ", {"type": "strong", "text": "two weeks"}, "."],
    {"type": "table", "style": "Prices", "header": [["Item", "Price"]], "rows": [["Desk", "320"]]}
  ]},
  {"content": {"type": "chart", "kind": "column", "categories": ["2025", "2026"],
    "series": [{"name": "Orders", "values": [31, 44]}]}}
]}
```

`content` is written as in a new document, and looks as if it had been written
in the file: headings, tables and captions take the styles of the file, colours
its theme, and widths in `fr` and percent the page around the place. A style of
the file is used by its name; `styles` of the request adds styles of its own,
also for tables and lists, as with a [template](#templates). Notes, comments,
lists, bookmarks and captions are fitted in: numbered captions are counted
through the whole file, so "Table 1" becomes "Table 2" if a new table stands
before it, and Word works the references to them out again when it opens the
file, also those in notes, headers and footers. The same holds for references to
pages, notes and the numbers of headings whenever a change adds or removes
blocks. Captions whose numbers depend on more than their order, as with a
chapter number in front, are left to Word altogether.

| Place | Where the content goes |
| --- | --- |
| `after` | Behind this block, at the start with 0, and at the end of the text without it. |
| `block` | In place of this paragraph or table. |
| `bookmark` | In place of the paragraphs the bookmark is around, which must hold nothing else. The bookmark stays, around what is new, so that the place can be filled again. |
| `control` | Into a rich text content control around paragraphs, in place of what stands there. |
| `table`, `row`, `cell` | Into this cell, in place of what stands there. Plain paragraphs take the style of the one that stood in the cell. Where cells are joined downwards, it is the first of them that holds the content. |

With `in`, the place is in that header or footer. A bookmark or a content control
is found wherever it stands: in the text, in a cell, a header, a footer, a note
or a text box. Word takes no shapes, notes and sections in notes and text boxes,
and no comments in text boxes. Widths in `fr` and percent are those of the cell or
the header then. Word takes no notes, comments and numbered captions in headers and
footers. A content control around it that is locked, or that shows a value stored
elsewhere, is not written into; behind its last paragraph, or that of a control
that holds no more than a text, a date or a choice, the content goes behind the
control. Nothing goes into a table of contents or another field either: Word
would write over it. If `content` comes out empty, for example an `each` over an
empty list, what stood there is gone, and an empty paragraph stays only where
Word needs one, as between two tables. A later change sees the new content: `replace` finds texts in it, and
what is added behind the same block stands behind it. It has no block numbers.

What is about the whole file works in new content too:

- **Tables of contents, lists of figures and the index.** New ones list what
  the whole file holds, not only what is new. Those the file has take up new
  headings, captions and terms, with the numbers of the headings and without
  losing their looks. Page numbers are worked out by Word when it opens the
  file and its question whether to update the fields is answered with "Yes".
  A table of contents that says something Hieratic does not write itself,
  such as entries from styles by name, is only marked for Word, which asks
  the same question.
- **Sections.** A `section` has its own page, header and footer. What stands in
  front of it and behind it keeps the page setup of the file. What a new
  section does not say is as in the section around. `template_section` and
  `two_sided` are not possible here, and a `watermark` or `background`
  needs a `header` of its own.
- **Literature.** One `bibliography` in the request lists the works that the
  new content cites. Citations that stand in the file stay as they are: they
  are text. If the file has a numbered list that Hieratic wrote, the new
  numbers go on behind it, and with a style for notes the notes of the file are
  counted.
- **Controls with `bind`.** They share the data of the file: if it has a value
  under that name by now, the new control shows it, and changes with the
  others.
- **Fields of properties**, if the file has the property, and **references**
  to bookmarks of the file, by their names, as well as to labels in the new
  content.

These lists, sections and bibliographies stand in the text only, not in cells,
headers and footers.

With [`track_changes`](#changes-shown-as-tracked) all of this is shown as new,
also the new entries of a table of contents. Word cannot track one thing: which
headers and footers a section has. If a new section at the very end of the file
is rejected, its page setup goes back to what it was, but a header it brought
stays.

### Changes shown as tracked

```json
{"hieratic": 1, "edit": "offer.docx",
 "track_changes": {"author": "Ada Lovelace", "date": "2026-12-19"},
 "changes": [
   {"replace": {"two weeks": "three weeks"}},
   {"block": 9, "remove": true},
   {"after": 4, "content": ["Prices are net."]}
 ]}
```

With `track_changes` the file keeps its old text beside the new one, and a
reader accepts or rejects each change in Word. `true` signs them with
"Author" and no date; an object names the `author` and a `date`. Any change
can be made this way. Within a paragraph only the words that differ are
marked, and a paragraph, a list, a table or a row that is new or gone is
marked as a whole. Accepting all of them gives the same text as the request
without `track_changes`, rejecting all of them the text of the file before.

Some things are not shown as tracked:

- what `fill` puts in: a filled form is a new document, not a correction;
- the new number of a caption or a reference, which follows from the text;
- a tracked change somebody else made stays theirs. Text of theirs that the
  request takes out is marked as deleted inside it;
- the look of the paragraph sign at the very end of a text, as Word cannot
  settle a change of it: it stays as it was, also where a new table at the end
  would get a small one behind it;
- the day behind a date control: after rejecting a new text the old one is
  back, and the control opens its calendar on today.

A field that Word stores in one piece is written as a full one when it is
marked, which shows and does the same.

A field that goes over several paragraphs, such as a table of contents that
was written by hand, is taken out by taking out all of its blocks; the same is
true of a bookmark or a comment that goes over several. What such a field shows
can be changed like any other text.

A row whose cells start a join downwards and that is taken out leaves a copy of
their text in the row below, as without tracking. Bookmarks, comments and the
changes of others stay in the old row, and go with it when that is accepted.

Changes that the new content of the request brings along (`inserted`,
`deleted`) are signed like the rest if they name nobody.

### Accepting and rejecting

`{"accept": true}` makes the tracked changes of the file final, and
`{"reject": true}` takes them back, in the text, the headers, the footers and
the notes: inserted, deleted and moved text, paragraphs and rows, and changes
of the look. Two more properties choose among them:

| Property | Meaning |
| --- | --- |
| `author` | Only the changes of this person, named as `inspect` shows it; `""` for changes that do not say who made them. An unknown name is an error that lists those there are. |
| `block` | Only the changes in this block, and the one at its end. That a control around whole blocks was added or taken out belongs to no block; `inspect` lists it without a number. Text that was moved is settled at both of its places. |

Notes, comments, pictures and charts whose place in the text goes with a
change go too, here as with every other change, so nothing of them is left in
the file. In a request with `track_changes`,
`accept` and `reject` come before the other changes: they settle what the
file held, not what the request adds. The last paragraph of a text always
stays. Where a section break or a content control stands in front of it, an
empty one can be left at the end.

### What is refused

The file is read as carefully as any other input, and because it is passed
on as it is, some files are refused, each with a message that says what to
do:

- a file with macros, a signed file, an old `.doc`, a file with a password,
  whatever the names of its parts say: the file is taken at its word about
  what it holds;
- a file that loads pictures or objects from outside itself, or that takes
  in another file when it is opened;
- a file with a chart whose numbers come from another file, or whose workbook
  holds more than numbers: macros, controls, other files, or a connection or
  link to something outside. A chart with a plain workbook of its own is
  passed on as it is. Formulas in it may calculate, but call nothing that
  reaches out of the workbook;
- a file with an embedded object or a control, or with a link that goes
  anywhere but to a web address (`http`, `https`), an e-mail address, a
  telephone number or a place in the file itself;
- a file that gives the short name of one of Word's XML languages to another
  language, since that could hide a field from the check below. Other short
  names, "Strict Open XML" and UTF-16 are put into the usual form first, and
  the changed file is written that way;
- a file with a field that is not one of the fields that show something
  about the document, point at a place in it or take a value of a mail
  merge. So every field that loads a file, runs a program or asks the
  reader is refused (`INCLUDETEXT`, `INCLUDEPICTURE`, `DDE`, `LINK`,
  `MACROBUTTON`, `FILLIN`, `ASK` and the like), wherever it stands: in the
  text, a header, a footer, a note, a comment, or the texts Word keeps ready
  for inserting. A field is read as Word reads it, with a tab or a line
  break as a space and with and without what a tracked change deleted; a
  field whose name is worked out by another field is refused, and so are
  fields that stand more than 32 deep, and fields whose pieces stand in
  different surroundings, some of which Word may leave out. Fields are known by the English
  names Word usually writes; a field stored under a translated name is
  refused as unknown.

These checks cover every part of the file that holds Word's text language,
also parts that nothing points at.

A few things are taken out, in every file that is changed: the name of the
template the file was made from, which Word stores as a path on the machine
of its author; the data source of a mail merge, which is a path or a
connection to a database (its fields stay); and the packed copy that an old
drawing carries of itself, which nothing here looks into. A warning tells of
the first two, without the path, which can name a person or a machine.

A part that is changed is written anew from what was read: its text and
order are the same, but remarks in its XML are not kept, and the way it
quotes and spaces may differ. A part nothing changes stays byte for byte.

## Accessibility

`hieratic accessibility offer.docx` (in the library: `accessibility`) reports
what keeps people from reading a Word file who use a screen reader or do not
see well. It takes any Word file that `inspect` takes, whoever wrote it, and
changes nothing. The answer is a list as JSON, empty if nothing was found:

```json
[{"kind": "picture", "in": "document", "block": 4,
  "message": "the picture \"Image 3\" has no description",
  "hint": "say with \"alt\" what it shows, or with \"decorative\" that it is only decoration"}]
```

`in` and `block` name the place as `inspect` does; what concerns the whole
file has no `block`. At most 500 findings are listed.

| `kind` | What is reported |
|---|---|
| `title`, `language` | The file does not say its title, or its language. |
| `heading` | A heading is empty or leaves out a level, or a text of more than 25 paragraphs has no heading. |
| `picture` | A picture, a chart, a diagram or a shape without text has neither a description nor the mark of decoration. |
| `table` | A table of several rows and columns does not mark its first row as a header. One without any lines is taken for a layout and left alone; the lines may come from the table, its cells or its style. So is a table that says itself that it has no lines, even if single cells have a frame: a `grid` of cards. |
| `link` | A link has no text, or is only called "here", "more" or the like (in English, German, and the words for "here" in French, Spanish and Italian). Links that are `HYPERLINK` fields count as well. |
| `contrast` | Letters and what is behind them are less than 4.5 to 1 apart, or 3 to 1 for letters from 18 points, or 14 points in bold (WCAG 2.2, AA). Each pair of colours is reported once. |

Not judged is what cannot be known from the file alone: whether a description
says the right thing, the contrast in text boxes, over patterns, in tables with
a style that colours them, with Word's highlighter, and on pages with a
colour or something behind the text. Deleted text that is still tracked is
passed over.

## Passwords

`hieratic render`, `check`, `inspect` and `accessibility` take `--password-file <file>`, a text
file with the password on its only line. `render` encrypts the document with
it, and a template, a file to change or one to inspect that is encrypted is
opened with it; files that are not encrypted are read as ever. The password is
not part of the JSON, and not an argument others could see in a list of
running programs.

The form is that of a current Office: AES with 256 bits, the password hashed
100,000 times with SHA-512, and a seal that shows changes. Files encrypted by
Office 2007 and 2010, which hash with SHA-1, are opened as well, but none is
written that way; one encrypted with RC4 is not opened. A lost password
cannot be recovered. An encrypted file is different each time it is written,
because its key is made of random numbers. This is done by the crate
`office-lock` of Heseb, which programs that use Hieratic as a library call
themselves, before or after Hieratic.

`"protect"` with a password is something else: it only makes Word ask before
it ends the protection, see [The document](#the-document).

## Limits

| Limit | Default |
| --- | --- |
| Size of the input | 32 MiB |
| Depth of nesting | 32 |
| Elements, including the cells of tables | 500 000 |
| Size of the document written, pictures included | 128 MiB |
| Time | 30 seconds |
| Size of one picture | 32 MiB |
| Pixels along one side of a picture | 20 000 |
| Pictures placed, those in diagrams included | 5 000 |
| Length of a formula; depth of its parts | 100 000 bytes; 40 |
| Columns of a matrix in a formula | 64 |
| Works of a bibliography; works in one citation | 20 000; 1 000 |
| Pieces of an outline | 5 000 |
| Shapes and lines of text of one diagram; each counts as an element | 10 000 |
| A side of a drawing | 1584pt (22 inches) |
| Size of letters; a larger size of a template counts as this where content grows or moves | 1584pt |
| Groups inside one another | 8 |
| Files handed over | 1 000 |
| Sections | 1000 |
| Tables of contents | 16 |
| Styles | 500 |
| Size of a template, packed | 32 MiB |
| Relationships of one header, footer or theme of a template | 500 |
| Values of a document after its data is filled in | 2 000 000 |
| Text of a document after its data is filled in | 64 MiB |
| Steps of looking up and calculating | 50 000 000 |
| Changes to a file; texts exchanged by one change | 2 000; 500 |
| Places at which texts are exchanged | 200 000 |
| Elements written while the placeholders of a file are filled | 2 000 000 |
| Text put into a file that is changed | 64 MiB |
| Elements of the text parts of a file that is changed | 2 000 000 |
| Size of a file to change, unpacked; of one of its parts | 128 MiB; 64 MiB |
| Rows or paragraphs added by one change; cells of a row | 500; 63 |
| Characters of a text a change puts in | 10 000 |
| Fields inside one another, in a file or a template | 32 |
| Problems reported by a file that is changed | 50 |
| Styles of a template | 5 000 |
| Pictures in the headers, footers and theme of a template | 200 |
| Workbooks of the charts of a template, unpacked to be looked at | 256 MiB |
| Entities of an SVG that are written out; the name of one | 100 000; 256 bytes |
| Namespaces in force at one place of a part that is not written the usual way | 200 |
| Sections of a template that can be named | the first 100 |
| Headers and footers of the sections of a template that are used | 60, 32 MiB unpacked |
| Fonts taken from a template | 32 |
| Columns of a table | 63 |
| Levels of a list | 9 |
| Problems reported at once | 100 |
| Warnings given at once | 50 |

The first eight, and the three for data, can be set through `Limits` in the
library. The size of the
document written is counted before compression, so a small input cannot make
the program build something huge in memory; text that data brings into a
file is counted as it is put in, and parts that are repeated are counted for
every copy. The time covers reading and writing together, and filling and
changing a file as well. A UTF-8 byte order mark at the start of the input is
skipped.

## Other programs than Word

Documents are made for Word. LibreOffice 26.8 opens all examples, with the
same text on the same pages, but shows some things in another way:

- A table of contents has no page numbers until it is updated (Tools,
  Update). A reference to a page in the text shows its number at once.
- `valign` is not known there: text that stands in the middle or at the
  bottom of a page, as on a cover, stands at the top.
- A formula of several lines shows the signs `&` at which Word aligns them.
- LibreOffice puts the text of a `box` in a line at the beginning of the
  paragraph, as of every text box in a line that is fitted to its text.
- A formula with lines between its rows loses the lines.
- A watermark is larger.
- `repeat` does not fill the line where Word's own tab for it has to be
  used. Hieratic writes an ordinary one where that does the same: in plain
  paragraphs, cells, headers and footers without a template, on the left,
  without an indent, tab stops or other tabs. Several such places on a line
  share the room that the words leave; how wide those are is an estimate.

These stay, since mending them would cost something in Word: only Word knows
the numbers of the pages, text placed at the bottom of a page would have to be
a table, a watermark under another name could no longer be taken out with the
command of Word, and a text box that is not fitted would no longer follow its
text. What can be mended without that is: line numbers count only where they
should, a box to tick shows its tick, and the words in groups are there in a
document that begins with a table, behind a paragraph too low to be seen.

Apple Pages 15.4 opens all examples too, and 23 of 27 have as many pages as
in Word. Some things are lost there or look different:

- The rows of a table that people can add to in a form (a repeating section)
  are missing. Do not send such a form to somebody who uses Pages.
- Dates that update themselves and the page number in a reference ("on page
  4") are empty, and a heading repeated in a header is always the first one.
- A table right below a paragraph or heading that begins a page moves to the
  next page. A line of text between the two prevents it.
- Numbers of headings appear as "1." without a space, whatever their pattern:
  "§ 1 Term" becomes "1.Term". The numbers of lists keep their brackets.
- Entries of a list stand further apart, so that a full page can run over.
- Tables in headers and footers become lines of text.
- `valign`, line numbers, the line between columns and the frame around a page
  are not shown, a watermark is smaller, and tables have no stripes.
- The background that a table style gives a part of the table is not shown.
  Where the style also gives the text of the header, the last row, or the
  first or last column a colour, Hieratic writes the background at the cells
  as well, so that the text can be read.
- Charts choose the steps of their axes in another way, and a trend line is
  not in the legend.

## Where the words differ from Medu

Hieratic uses the words of Medu, the PDF sibling, wherever the meaning is the
same, and takes every property of it. A document for one can be given to the
other. What Word has no counterpart for has no effect, and a warning says so.
The differences come from what a Word document is:

- `medu` and `pdf` at the document are about PDF files: encryption is
  [here](#passwords) a matter of the command line, and electronic invoices,
  attachments and the PDF standards have no counterpart.
- Word lays the pages out, when the file is opened. So page numbers in a table
  of contents are right only after Word has updated it, and what depends on
  the room that is left on a page cannot be known: `"1fr"` downwards in a
  `stack` or as the height of a row.
- A quotation between paragraphs is set apart unless it says `"block": false`,
  and straight quotation marks stay unless `smart_quotes` is `true`, since texts
  in Word files are searched and compared.
- Headings are counted by their style, notes by a setting of the document
  (`footnotes`, `endnotes`). `numbering` at a single heading counts for all that
  have one; at a single note it has no effect.
- The numbers of pages and notes are those Word can write: no Greek letters,
  for example. Headings, lists, captions and counters take all
  [patterns](#numbering-patterns).
- A `footer` of a table stands at its end; Word repeats only the rows at the
  top of a table, also not headings between the rows.
- `foreground` lies above the background and below the text.
- A `repeat` fills the line with one of the signs Word can repeat.
- `extent`, `offset`, `evade` and `background` of lines at text have no effect:
  Word sets the place of such lines.
- Gradients are drawn in shapes, letters and the paper; cells of tables and
  shading behind paragraphs have one colour.
- In a form Word has no radio buttons that know of each other, no passwords and no
  check whether a place was filled in.
- Formulas take `font`, `size` and `color` of the text properties.

Only here are: `shape`, `textbox`, `group`, `index`, `index_entry`,
`drop_cap`, the `cover`, `comment`, `inserted`, `deleted`, `control`,
`section`, `tab`, `field`, `endnote`, styles, the theme, headers for first and
even pages, `protect`, `track_changes`, `custom` properties, pictures that
float (`wrap`, `x`, `y`) or are cut (`crop`), and charts with several forms and
a second axis.
