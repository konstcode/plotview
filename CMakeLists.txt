cmake_minimum_required(VERSION 3.22)
project(plotview VERSION 0.1.0 LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# --- Rust core via Corrosion ------------------------------------------------
include(FetchContent)
FetchContent_Declare(
    Corrosion
    GIT_REPOSITORY https://github.com/corrosion-rs/corrosion.git
    GIT_TAG v0.6.1
)
FetchContent_MakeAvailable(Corrosion)

# Builds core/ as a static library and exposes it as the CMake target
# `plotview_core`. Corrosion also links the native libs Rust's std needs
# (ws2_32, userenv, ntdll, ... on Windows).
corrosion_import_crate(MANIFEST_PATH core/Cargo.toml CRATE_TYPES staticlib)
target_include_directories(plotview_core INTERFACE ${CMAKE_CURRENT_SOURCE_DIR}/core/include)


# --- Tests ----------------------------------------------------------------
# `ctest` is the single entry point: the Rust unit tests via cargo, the C ABI
# smoke test, and the headless app smoke test (app/tests).
enable_testing()
add_test(
    NAME core_cargo_test
    COMMAND cargo test --manifest-path ${CMAKE_CURRENT_SOURCE_DIR}/core/Cargo.toml
            --target-dir ${CMAKE_CURRENT_BINARY_DIR}/cargo-test
)

# The C ABI exercised from C++ with this platform's compiler: the header
# compiles as C++, and parse, errors, progress and cross-thread cancel work.
find_package(Threads REQUIRED)
add_executable(plotview_ffi_smoke core/ffi-test/smoke.cpp)
target_link_libraries(plotview_ffi_smoke PRIVATE plotview_core Threads::Threads)
add_test(
    NAME core_ffi_smoke
    COMMAND plotview_ffi_smoke ${CMAKE_CURRENT_SOURCE_DIR}/samples
            ${CMAKE_CURRENT_BINARY_DIR}/ffi-smoke-out.plt
)

# --- Qt app ---------------------------------------------------------------
add_subdirectory(app)
