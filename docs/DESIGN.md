# Design

Decisions that hold until there is a good reason to change them.

1. **The input is data.** No general programming language. Repetition and
   conditions over supplied data are bounded.
2. **Simple by default, complete on demand.** A few words give a good-looking
   result. Everything can be adjusted.
3. **Real Word features.** A heading is a heading style, a list is a numbering
   definition, a table of contents is a field. Nothing is faked with spaces.
4. **The package layer** (ZIP container, relationships, drawings, charts) is
   shared with Kheru, where the crate `kheru-ooxml` lives. Until it is ready,
   start with text, styles and tables on a small layer of our own.
5. **Never execute or write macros.**
