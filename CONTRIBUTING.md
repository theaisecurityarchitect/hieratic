# Contributing

Help is welcome: issues for mistakes, for Word files Hieratic reads wrongly and
for what is missing, and pull requests that fix them. A vulnerability goes the
private way described in [SECURITY.md](SECURITY.md).

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo deny check
```

- No C or C++ dependencies. A new dependency needs a reason.
- Every feature has a test that looks at the result: the file is read
  back, and shown as a picture where that is possible.
- Every limit has a test that reaches it.
- Code adapted from another project keeps its licence notice and is listed in
  `NOTICE`.
- A roadmap item is ticked when it works, is tested and is documented.

## Looking at the result

```sh
tools/word-check.sh out/pdf out/letter.docx out/report.docx
```

opens the files in Microsoft Word for Mac, lets Word save them as PDF and
turns the pages into pictures. A file that Word has to repair, or does not
open, is reported as failed. `out/` is not part of the repository.

```sh
sh tools/picture-check.sh /tmp/pages
python3 -I tools/size-check.py target/debug/hieratic
```

The first compares the pages of the examples with pictures that were looked at
before. The second checks that text made larger is larger by the same factor
wherever it stands, over some thousand combinations.
