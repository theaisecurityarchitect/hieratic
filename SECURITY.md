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

Report a vulnerability privately, never in a public issue: on GitHub, open
**Security** and choose **Report a vulnerability**. Say which input shows it
and what happens. A document or a Word file that makes Hieratic crash, run too
long, use too much memory, write a file that runs or loads something, or keep
what was meant to be hidden all count. A fix comes with a test that uses that
input, and the threat model is brought up to date.
