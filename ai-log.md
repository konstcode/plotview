# AI usage log (running notes, feeds NOTES.md)

Tool: Claude Code (Claude Opus 5.5).

| When | What it did | Wrong? How caught |
|------|-------------|-------------------|
| Setup | Proposed `[export] exclude = ["VERSION"]` in cbindgen.toml to silence a warning about a Rust-only `const VERSION = env!(...)` | Wrong: cbindgen still parsed the item and warned (exclude only affects output). Caught by re-running cbindgen. Fixed by removing the item instead. |
| C ABI | Generated header exported every `pub const` in the crate (`COORD_MIN`, `MAX_CHUNK`, ...) as unprefixed `#define`s, polluting the C++ namespace | Caught by reading the regenerated header. Fixed with an `[export] exclude` list in cbindgen.toml and `usize_is_size_t`. |
| C ABI tests | A test began with a leftover parse call whose result was never checked, so it tested nothing | Caught by an `unused variable` compiler warning. Removed. |
