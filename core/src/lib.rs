//! plotview core: HPGL parsing and job sending.
//!
//! The Rust API lives in this crate's modules; `ffi` wraps it in a C ABI
//! for the Qt app (see `include/plotview_core.h`).

pub mod ffi;
