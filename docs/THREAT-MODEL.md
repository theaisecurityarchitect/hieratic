# Threat model

Hieratic writes Word documents from JSON, and changes Word files. The JSON is
often written by an AI agent, and the agent may have been talked into
something by a web page or a mail it read. The Word files may come from
anybody. So both are assumed to come from an attacker who knows this code. The
worst they may reach is an ugly document or an error.

## What is to be protected

- The machine and the process Hieratic runs in: memory, time, files, network.
- Whoever opens the document in Word.
- Whoever reads the messages: a person at a terminal, a log, an agent.
- What the author did not mean to give away, such as the place of a photo.
- The content of a file that is changed: nothing gets lost without a word.

## Who is trusted

| Party | Trust |
|---|---|
| Author of the JSON | **None.** |
| Data for the placeholders, tables in CSV | **None**, and less than the JSON: they bring values, never parts of a document. |
| Files handed over: pictures, templates, files to change, styles for citations | **None.** |
| Caller of the library, or whoever types the command | Full trust: chooses the files, the limits, the password and the output. |
| Crates Hieratic is built from | Trusted once checked, see T16. |
| Word and other programs that open the result | Not under our control. They get nothing that runs or loads by itself. |

## The ways in and out

- **In:** the JSON; its data; files under the names the caller gave them;
  `data:` addresses in the JSON. The library opens no file and no address. The
  program opens the files on its command line.
- **Taken from the host:** nothing but the clock, to keep to the time limit.
  The library reads no environment variables and starts no thread of its own;
  with the feature `pdf-pages`, Medu draws a page of a PDF file on one thread
  with a large stack and waits for it. How a host calls it is said in
  [LIBRARY.md](LIBRARY.md).
- **Out:** one Word file; messages; for `inspect` and `accessibility` a JSON
  list of what a file holds.

## Threats

✅ controlled and tested, ◐ partly, ☐ open.

| ID | Threat | Control | Tests | Status |
|---|---|---|---|---|
| T1 | **The document runs something** when it is opened: macros, controls, embedded programs | Nothing in the JSON becomes a program. Files and templates with macros, ActiveX or embedded objects are refused, by what they say they are and not by their names; a workbook in a chart may hold nothing but cells | `macros_are_found_by_what_the_file_says_they_are`, `a_part_with_another_ending_is_looked_at_all_the_same`, `a_workbook_that_is_more_than_numbers_is_refused` | ✅ |
| T2 | **The document loads something** from the network or the disk when it is opened: pictures, templates, fields such as `INCLUDETEXT`, `DDE` | Pictures are always inside the file. Files that reach outside by anything but a link to click on are refused, and so are fields that load, run or ask, also when their name is put together by other fields | `files_that_reach_outside_are_refused`, `files_that_take_in_other_files_or_objects_are_refused`, `fields_that_load_or_run_are_refused`, `nothing_reaches_outside_the_file` | ✅ |
| T3 | Script or foreign parts in an SVG | Only elements and properties that draw are let through, and no address but a picture inside the SVG | `svg_lets_only_drawing_through`, `the_fourth_review_of_svg` | ✅ |
| T4 | A link leads the reader to a trap | Only `http`, `https`, `mailto` and `tel`, with a host in plain letters. The text of a link is the author's. Links in diagrams go the same way | `addresses_of_links`, `links_keep_the_rules_of_all_links`, `links_that_cannot_stay_are_reported`, `web_addresses_name_a_host_in_ascii`, `links_are_checked` | ◐ the author decides where a link leads and what it is called |
| T5 | The JSON reads a file it should not: `"src": "/etc/passwd"` | A name finds only what the caller handed over under it. The library has no access to files at all | `a_web_address_is_no_picture`, `pictures_are_handed_over_by_name` | ✅ |
| T6 | **Data slips parts into the document**, or is read as a placeholder | A value with a `type` is an error where an element could stand. What comes from the data is never searched for placeholders and is plain text in formulas | `tests/data_hostile.rs`, `data_brings_sources_but_no_elements`, `data_is_plain_in_formulas` | ✅ |
| T7 | Using up memory or time: size, number, nesting, parts repeated by data, expressions, styles that call themselves | [Limits](FORMAT.md#limits) on all of them, counted while reading, before compression and for every copy; one clock for reading and writing, which the layout of diagrams shares. Work that leaves nothing behind is counted as well: entities of an SVG that stand for nothing, a name that is looked for and not found, the address of a namespace however long it is, a part of a file that names its languages over and over | `limit_*` in `tests/errors.rs`, `hostile_sources_end_in_an_answer`, `tests/hostile.rs`, `rounds_without_content_are_work_as_well`, `macros_that_grow_without_end_stop`, `tests/review_twentieth.rs`, `a_sign_without_an_end_is_not_read_to_the_end`, `the_address_of_a_namespace_is_not_copied`, `the_sign_behind_a_name_is_looked_for_once`, `a_long_address_is_not_said_again_at_every_element`, `languages_in_force_have_a_number` | ◐ the clock is looked at between the steps and not inside one: how long one picture, one part of a file or one list of sources takes is bounded by the limits of size and number alone. Each review has found slow corners so far; they are kept as tests |
| T8 | A small file that unpacks to a huge one, or claims sizes it does not have | The sizes in a ZIP are checked while unpacking, for each part and in all. A picture is decoded only where it has to be written anew (WebP, TIFF, a page of a PDF file, dots that stay square), within a limit of dots for each and for all; the sides it claims are limited. The strips and tiles of a TIFF may not name more bytes than the file has, and one that is a JPEG counts with the size the JPEG has itself. The workbooks of charts share one limit of bytes, in a file that is changed and in a template, whether they are taken or not; one that stays behind is unpacked once | `the_size_before_compression_is_limited`, `pictures_have_limits`, `workbooks_share_one_limit`, `strips_of_a_tiff_do_not_share_their_bytes`, `a_jpeg_in_a_tiff_counts_with_its_own_size`, `what_workbooks_unpack_to_is_counted`, `a_workbook_that_stays_behind_is_looked_into_once` | ✅ |
| T9 | A crash: stack, overflow, damaged input | Depth is bounded before anything goes down; expressions fit a stack of 2 MiB; no `unsafe`; overflow ends the program in release builds too | `mutated_documents`, `damaged_bytes`, `every_nasty_value_everywhere`, `long_and_deep_expressions_fit_a_small_stack`, `a_deep_style_is_an_error_and_no_crash` | ✅ random damage in the tests, and [fuzzing](#fuzzing) with an address sanitizer |
| T10 | **A picture gives away where, when and with what it was taken** | The notes of cameras and programs are left out of PNG, JPEG and GIF, with small copies and whatever stands behind the end. Only which way up it is stays. An SVG loses comments, `metadata`, titles, descriptions, what drawing programs add, and the notes of its bitmaps. Pictures of a template are cleaned too | `a_photo_loses_its_place_and_keeps_its_look`, `a_png_and_a_gif_lose_their_words`, `an_svg_loses_its_words_and_keeps_its_look`, `notes_do_not_hide_behind_small_faults` | ◐ names of parts, style sheets, stray text and unknown attributes in an SVG, EMF and WMF, and pictures that a changed file holds already stay as they are |
| T11 | A damaged picture or font attacks the program that shows it | Formats are told by their content; a picture that is cut off is refused. Of a font the tables that name and describe it are read, and what stands behind the last one is cut away | `bitmaps_need_their_end`, `damaged_pictures_stay_as_they_are`, `damaged_fonts_are_no_danger` | ◐ the data of a picture or a font is passed on, so Word's decoder sees it |
| T19 | A PDF file that is named as a picture attacks or stalls the program | It is read by the reader of Medu, with its limits: 10 seconds for a page, for measuring and drawing it together, 16 million dots, no scripts, forms, links or other files. Only dots reach the document. What cannot be drawn is told | `a_page_of_a_pdf_file_is_a_picture` | ✅ damaged at many places in the tests |
| T20 | **What is blacked out or hidden is in the file after all** | The words are dropped before anything is written: also names, links, descriptions and notes. A bar and blanks grow in coarse steps | `nothing_hidden_is_anywhere_in_the_file`, `the_length_of_a_bar_gives_nothing_away`, `hidden_words_do_not_tell_their_lengths`, `nothing_is_left_of_what_is_hidden` | ◐ the rough size of what is hidden stays; `reason`, and the text around, are the author's |
| T12 | Messages that steer a terminal, add a line or hide something | Words of others are cut short and shown without control signs, signs that turn the direction and signs that cannot be seen; in JSON they are escaped | `messages_add_no_lines_and_hide_nothing`, `a_damaged_file_is_named_and_the_terminal_is_left_alone`, `messages_name_the_template_and_show_no_hidden_signs`, `no_message_can_steer_a_terminal`, fuzzing | ✅ |
| T13 | Changing a file loses or bends its content, or touches what is locked | What is not understood is kept as it is, or the change is refused. Locked controls are left alone. Changes can be tracked, and rejecting them gives the old text back | `tests/edit.rs`, `tests/track.rs`, `tests/revision.rs`, the reviews | ◐ the documented exceptions in [FORMAT.md](FORMAT.md#changing-a-file) |
| T14 | A password gets known | It is read from a file, never from the command line or the JSON, and stands in no message. What is written is encrypted as current Office does, by `office-lock`; the forms of Office 2007 and 2010, which hash with SHA-1, are only opened, and RC4 not at all | `a_password_encrypts_and_opens` | ◐ it is not wiped from memory. `protect` without a password only stops accidents, as in Word |
| T15 | Text meant for an agent that reads the document, or text that only looks harmless: hidden, tiny, in the colour of the paper, turned around | Not the job of this layer: it is text the author wrote. `accessibility` names letters that are hard to see | | ☐ who lets an agent read documents must treat them as data |
| T16 | A malicious or faulty crate | Few of them, all in Rust, a lock file; crates.io and the repositories of the sister projects under github.com/theaisecurityarchitect, each pinned to one commit; `cargo deny` for advisories, sources and licences, run with every push. The build scripts of Iteru and Medu only pack their bundled fonts | `only_known_sources`, `cargo deny check` | ◐ some of them hold `unsafe` code |
| T17 | Different documents from the same input, so that what was checked is not what is opened | The same input gives the same bytes; the clock and the machine are never asked | `the_same_input_gives_the_same_bytes`, `the_same_input_gives_the_same_file` | ✅ except encrypted files, which need chance |
| T18 | The program overwrites or half-writes a file | The output is written beside its place and moved there when whole; it is never an input | `the_input_is_never_overwritten_and_files_are_whole` | ✅ |

## Assumptions

- **The caller sets limits that fit.** The defaults allow a document of
  128 MiB and 30 seconds. Who works for many people at once bounds how many
  run at a time.
- **Whoever names files may read them.** A service must not pass on paths
  that come from a document.
- **A host bounds memory.** There is no limit of memory of its own: it
  follows from the limits of size and number, and is far more than the input
  has bytes. For a WebP or TIFF picture of 50 million dots Hieratic holds
  about 380 MiB while it is written anew, however small its file is, and no
  more for several of them: each is given back before the next is read. A
  template may unpack to 192 MiB. What a process is seen to use can be more
  than what Hieratic holds, since the allocator of the system may keep what
  was given back: on macOS 27 one such picture was measured at 570 MiB and
  the four a document may hold at 1.9 GiB, and at 380 MiB for one as for
  four with its cache of large blocks turned off (`MallocLargeCache=0`). A
  process that works for strangers has a hard bound on memory, set with
  that in mind, and when it is reached the work of one document ends, not
  the host.
- A process that works for strangers stands in a sandbox all the same, such
  as the locked-in worker of a host that renders documents. This document
  names what is known.

## Fuzzing

`fuzz/` holds targets for [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz),
which needs a nightly Rust. They stand apart from the workspace: libFuzzer
(C++, licence NCSA) is no part of the library or the program.

| Target | Input | What must hold |
| --- | --- | --- |
| `document` | A document as JSON | The file passes the checks of the tests, `inspect` reads it, and it is the same when written twice |
| `package`, `part` | A Word file, or one part of a sound one | `inspect`, `accessibility`, changes and the use as a template end with a file or an error |
| `picture`, `font`, `bibliography` | A file that a document names | The file that comes out passes the checks |
| `formula`, `data` | A formula, and text with placeholders | The same |

For all of them: no crash, no more than 20 seconds and 3 GB, and no message
with signs that steer a terminal.

```sh
cargo build && python3 -I fuzz/seeds.py target/debug/hieratic
cd fuzz && cargo +nightly fuzz run document corpus/document -- \
  -dict=corpus/words.dict -max_len=65536 -timeout=20 -rss_limit_mb=3000
```

On 19 December 2026 each ran for twelve minutes without a fault, after a first
short run had found messages that quoted control signs as they are. On 20
December 2026, on the code as it is now, `document` ran for fifteen minutes and
each of the others for two, again without a fault. `part` is slow (some 12
runs a second), so that its run says least.

## Still to be done

- Longer fuzzing, above all of `part`.
