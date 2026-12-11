# Notes

1. I finished all points of the task. I spent about 6-8 hours from which 2 of them on prompting and generation code step by step. Rest of that I spent reviewing code and learning domain. To be able to check the code I take some time to check on HPGL to be able to review the parse module. Also some of that time I spent to investigate difference between FFI options and to understand what fit the best.
2. The boundary is small and fits C types. The app needs only a few things from the core:
- parse a buffer and get a job handle or an error
- read the cut paths, travel moves and bounding box
- start a send, receive progress and cancel it
- free the job
All of it can be expressed with integers, doubles, pointers to flat arrays and an opaque handle. cxx's main advantages are sharing String, Vec and std::unique_ptr and calling C++ classes from Rust, and none of those are needed here.
3. To build this app I used Claude Code (Claude Opus 5.5). I generate module by module but explain whole concept before. I did it intentionally to avoid miss some issues, simpler to review code and make model iteratively check previous parts/modules. Most of errors it find itself. In case of critical code I am using another agent(reviewer) to check main agent code from same or different model. 

## AI found issues. 

| When | What it did | Wrong? How caught |
|------|-------------|-------------------|
| Setup | Proposed `[export] exclude = ["VERSION"]` in cbindgen.toml to silence a warning about a Rust-only `const VERSION = env!(...)` | Wrong: cbindgen still parsed the item and warned (exclude only affects output). Caught by re-running cbindgen. Fixed by removing the item instead. |
| C ABI | Generated header exported every `pub const` in the crate (`COORD_MIN`, `MAX_CHUNK`, ...) as unprefixed `#define`s, polluting the C++ namespace | Caught by reading the regenerated header. Fixed with an `[export] exclude` list in cbindgen.toml and `usize_is_size_t`. |
| C ABI tests | A test began with a leftover parse call whose result was never checked, so it tested nothing | Caught by an `unused variable` compiler warning. Removed. |
| Qt app / CI | Wrote the CMake build and Qt app and verified them only on Windows (MSVC, local ctest), then reported them done. The macOS build had been failing on every push: `ld: framework 'AGL' not found`, because Qt 6.8.3's FindWrapOpenGL still links the AGL framework, which current macOS SDKs no longer ship. Clang also warned on a `qCDebug(...) <<` call under `-Wpedantic` that MSVC accepted. | Wrong: "passes locally" was not "builds on both platforms". Caught by the GitHub Actions macOS job; the cause was only visible in the job log (sign-in required). Fixed by removing AGL from `WrapOpenGL::WrapOpenGL`'s link libraries in app/CMakeLists.txt and using the printf form of `qCDebug`. macOS CI green since. |

