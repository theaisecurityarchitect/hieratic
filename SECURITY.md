# Security

The input, with its pictures, templates and the Word files it changes, is
treated as hostile: it may come from an AI agent that has been taken over. What
that means in detail stands in the [threat model](docs/THREAT-MODEL.md).

- Nothing in a document is executed.
- Hieratic opens no network connection, and no file a document names unless the
  caller handed it over.
- Size, nesting, the number of elements, image dimensions and time are
  limited. Reaching a limit is an error, not a crash.
- No `unsafe` code in Hieratic's own crates.

Report vulnerabilities privately to the maintainer, not in public issues.
