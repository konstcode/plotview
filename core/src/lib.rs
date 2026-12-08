//! plotview core: HPGL parsing and job sending.
//!
//! - [`parse`]: bytes -> HPGL commands, with offset-carrying errors.
//! - [`job`]: commands -> cut paths, travel moves and bounding box in mm.
//! - [`send`]: chunked, throttled, cancellable writing to any `io::Write`.
//!
//! `ffi` wraps this in a C ABI for the Qt app (see `include/plotview_core.h`).

pub mod ffi;
pub mod job;
pub mod parse;
pub mod send;

pub use job::{BBox, CutPath, Job, PointMm, Segment};
pub use parse::{Command, ParseError, ParseErrorKind, PlotPoint};
pub use send::{CancelToken, Progress, SendOptions, SendOutcome, send};
