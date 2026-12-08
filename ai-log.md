# AI usage log (running notes, feeds NOTES.md)

Tool: Claude Code (Claude Opus 5.5).

| When | What it did | Wrong? How caught |
|------|-------------|-------------------|
| Setup | Proposed `[export] exclude = ["VERSION"]` in cbindgen.toml to silence a warning about a Rust-only `const VERSION = env!(...)` | Wrong: cbindgen still parsed the item and warned (exclude only affects output). Caught by re-running cbindgen. Fixed by removing the item instead. |
