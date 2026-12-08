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

# --- Qt app ---------------------------------------------------------------
add_subdirectory(app)

# --- Tests ----------------------------------------------------------------
# `ctest` is the single entry point: it runs the Rust unit tests via cargo.
enable_testing()
add_test(
    NAME core_cargo_test
    COMMAND cargo test --manifest-path ${CMAKE_CURRENT_SOURCE_DIR}/core/Cargo.toml
            --target-dir ${CMAKE_CURRENT_BINARY_DIR}/cargo-test
)
