//! C ABI for the Qt app. Every function here is `extern "C"` and prefixed `pv_`.
//! The header `include/plotview_core.h` is generated from this file by cbindgen.
//!
//! Rules (repeated at the top of the header):
//! - Every function catches Rust panics; none unwinds into C.
//! - Every pointer argument is checked for null.
//! - Handles (`PvJob`, `PvCancel`) are created and freed only by the `pv_` functions.
//! - Arrays returned by `pv_job_*` are borrowed from the job and stay valid
//!   until `pv_job_free`. The caller never frees them.
//! - Caller-provided buffers (input bytes, paths, error structs, message
//!   buffers) are only used during the call.

use std::ffi::{CStr, c_char, c_void};
use std::fs::File;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::time::Duration;

use crate::job::{BBox, Job, PointMm, Segment};
use crate::parse::ParseErrorKind;
use crate::send::{CancelToken, Progress, SendOptions, SendOutcome, send};

/// Result of a `pv_` call.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PvStatus {
    Ok = 0,
    /// Input is not valid HPGL; details are in the `PvParseError`.
    ParseError = 1,
    /// The output file could not be created or written; details are in `err_buf`.
    IoError = 2,
    /// The send was cancelled. The output ends with `PU;`.
    Cancelled = 3,
    /// A required pointer argument was null.
    NullArgument = 4,
    /// A bug in the core (a Rust panic was caught). Nothing was returned.
    Panic = 5,
}

/// Why parsing failed. Mirrors the Rust `ParseErrorKind`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PvParseErrorKind {
    /// No error (the struct is cleared on success).
    None = 0,
    ExpectedCommand,
    UnknownCommand,
    ExpectedNumber,
    NotAnInteger,
    NumberOutOfRange,
    OddCoordinateCount,
    TooManyParameters,
    MissingTerminator,
}

/// Size of `PvParseError::message`, including the terminating NUL.
pub const PV_MESSAGE_LEN: usize = 128;

/// Parse error details. Owned by the caller (e.g. a stack variable); Rust
/// only fills it in, so there is nothing to free.
#[repr(C)]
pub struct PvParseError {
    /// Byte offset into the input where the error was found.
    pub offset: usize,
    pub kind: PvParseErrorKind,
    /// Human-readable reason and offset, UTF-8, NUL-terminated,
    /// e.g. "odd number of coordinates at byte 18".
    pub message: [c_char; PV_MESSAGE_LEN],
}

/// A parsed job. Opaque: create with `pv_job_parse`, free with `pv_job_free`.
/// Immutable once created, so it may be read from several threads at once
/// (e.g. drawn on the UI thread while it is being sent on a worker).
pub struct PvJob {
    job: Job,
}

/// A cancel flag shared between the thread that sends and the thread that
/// cancels. Create with `pv_cancel_new`, free with `pv_cancel_free` only
/// after the send using it has returned.
pub struct PvCancel {
    token: CancelToken,
}

/// Progress callback. Called on the thread running `pv_job_send_to_file`:
/// once before the first chunk and after every chunk. `progress` is only
/// valid during the call. The callback must return quickly and must not
/// throw (C++ exceptions must not cross into Rust).
pub type PvProgressFn = Option<unsafe extern "C" fn(user: *mut c_void, progress: *const Progress)>;

/// Runs `f`, turning a panic into `on_panic` so it never unwinds into C.
fn guard<T>(on_panic: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(on_panic)
}

/// Copies `s` into a C buffer of `len` bytes, truncating on a UTF-8 boundary
/// and always NUL-terminating. Does nothing if `buf` is null or `len` is 0.
///
/// # Safety
/// `buf` must be null or point to at least `len` writable bytes.
unsafe fn write_message(buf: *mut c_char, len: usize, s: &str) {
    if buf.is_null() || len == 0 {
        return;
    }
    let mut n = s.len().min(len - 1);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    unsafe {
        ptr::copy_nonoverlapping(s.as_ptr().cast::<c_char>(), buf, n);
        *buf.add(n) = 0;
    }
}

fn kind_to_c(k: &ParseErrorKind) -> PvParseErrorKind {
    match k {
        ParseErrorKind::ExpectedCommand => PvParseErrorKind::ExpectedCommand,
        ParseErrorKind::UnknownCommand(_) => PvParseErrorKind::UnknownCommand,
        ParseErrorKind::ExpectedNumber => PvParseErrorKind::ExpectedNumber,
        ParseErrorKind::NotAnInteger => PvParseErrorKind::NotAnInteger,
        ParseErrorKind::NumberOutOfRange => PvParseErrorKind::NumberOutOfRange,
        ParseErrorKind::OddCoordinateCount => PvParseErrorKind::OddCoordinateCount,
        ParseErrorKind::TooManyParameters => PvParseErrorKind::TooManyParameters,
        ParseErrorKind::MissingTerminator => PvParseErrorKind::MissingTerminator,
    }
}

/// Returns the job behind a handle, or `None` if it is null.
///
/// # Safety
/// `job` must be null or a live handle from `pv_job_parse`.
unsafe fn job_ref<'a>(job: *const PvJob) -> Option<&'a Job> {
    unsafe { job.as_ref() }.map(|j| &j.job)
}

/// Version of the core library, e.g. "0.1.0".
///
/// Ownership: the string is static. The caller must NOT free it.
#[unsafe(no_mangle)]
pub extern "C" fn pv_version() -> *const c_char {
    const V: &CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(s) => s,
            Err(_) => panic!("version contains a NUL byte"),
        };
    V.as_ptr()
}

/// Parses `len` bytes of HPGL.
///
/// On `PV_STATUS_OK`, `*out_job` receives a new job that the caller owns and
/// must release with `pv_job_free`. On any other status `*out_job` is set to
/// NULL. On `PV_STATUS_PARSE_ERROR`, `*out_error` (if not NULL) describes the
/// error; on success its kind is `PV_PARSE_ERROR_KIND_NONE`.
///
/// `data` may be NULL only if `len` is 0. `out_error` may be NULL.
/// The input is not kept: it can be freed as soon as this returns.
///
/// # Safety
/// `data` must point to `len` readable bytes; `out_job` must be writable;
/// `out_error` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pv_job_parse(
    data: *const u8,
    len: usize,
    out_job: *mut *mut PvJob,
    out_error: *mut PvParseError,
) -> PvStatus {
    guard(PvStatus::Panic, || {
        if out_job.is_null() || (data.is_null() && len != 0) {
            return PvStatus::NullArgument;
        }
        unsafe { *out_job = ptr::null_mut() };
        let bytes = if len == 0 {
            &[][..]
        } else {
            unsafe { std::slice::from_raw_parts(data, len) }
        };
        let (status, err) = match Job::parse(bytes) {
            Ok(job) => {
                unsafe { *out_job = Box::into_raw(Box::new(PvJob { job })) };
                (PvStatus::Ok, None)
            }
            Err(e) => (PvStatus::ParseError, Some(e)),
        };
        if !out_error.is_null() {
            let mut out = PvParseError {
                offset: 0,
                kind: PvParseErrorKind::None,
                message: [0; PV_MESSAGE_LEN],
            };
            if let Some(e) = err {
                out.offset = e.offset;
                out.kind = kind_to_c(&e.kind);
                unsafe { write_message(out.message.as_mut_ptr(), PV_MESSAGE_LEN, &e.to_string()) };
            }
            // `write`, not assignment: the caller's struct may be uninitialised.
            unsafe { out_error.write(out) };
        }
        status
    })
}

/// Frees a job from `pv_job_parse`. NULL is ignored. Every array borrowed
/// from the job becomes invalid. Must not be called while a send that uses
/// the job is still running.
///
/// # Safety
/// `job` must be null or a live handle, and is invalid afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pv_job_free(job: *mut PvJob) {
    guard((), || {
        if !job.is_null() {
            drop(unsafe { Box::from_raw(job) });
        }
    })
}

/// Number of cut paths (pen-down polylines). 0 if `job` is NULL.
///
/// # Safety
/// `job` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pv_job_cut_count(job: *const PvJob) -> usize {
    guard(0, || unsafe { job_ref(job) }.map_or(0, |j| j.cuts().len()))
}

/// Total number of pen-down segments over all cut paths. 0 if `job` is NULL.
///
/// # Safety
/// `job` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pv_job_cut_segment_count(job: *const PvJob) -> usize {
    guard(0, || {
        unsafe { job_ref(job) }.map_or(0, Job::cut_segment_count)
    })
}

/// Points of cut path `index`, in millimetres (+y up).
///
/// Returns a pointer to `*out_len` points (always at least 2), BORROWED from
/// the job: valid until `pv_job_free`, never freed by the caller. `*out_tool`
/// (if not NULL) receives the `SP` tool number the path was cut with.
/// Returns NULL and sets `*out_len` to 0 if `job` is NULL or `index` is out
/// of range.
///
/// # Safety
/// `job` must be null or a live handle; `out_len` must be writable;
/// `out_tool` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pv_job_cut(
    job: *const PvJob,
    index: usize,
    out_len: *mut usize,
    out_tool: *mut u8,
) -> *const PointMm {
    guard(ptr::null(), || {
        if out_len.is_null() {
            return ptr::null();
        }
        let cut = unsafe { job_ref(job) }.and_then(|j| j.cuts().get(index));
        unsafe { *out_len = cut.map_or(0, |c| c.points.len()) };
        let Some(cut) = cut else { return ptr::null() };
        if !out_tool.is_null() {
            unsafe { *out_tool = cut.tool };
        }
        cut.points.as_ptr()
    })
}

/// All travel (pen-up) moves, in millimetres.
///
/// Returns a pointer to `*out_len` segments, BORROWED from the job: valid
/// until `pv_job_free`, never freed by the caller. Returns NULL and sets
/// `*out_len` to 0 if there are none or `job` is NULL.
///
/// # Safety
/// `job` must be null or a live handle; `out_len` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pv_job_travels(job: *const PvJob, out_len: *mut usize) -> *const Segment {
    guard(ptr::null(), || {
        if out_len.is_null() {
            return ptr::null();
        }
        let travels = unsafe { job_ref(job) }.map_or(&[][..], Job::travels);
        unsafe { *out_len = travels.len() };
        if travels.is_empty() {
            ptr::null()
        } else {
            travels.as_ptr()
        }
    })
}

/// Bounding box of the cut paths, in millimetres. Writes `*out` and returns
/// true; returns false (and leaves `*out` untouched) if the job has no cuts
/// or an argument is NULL.
///
/// # Safety
/// `job` must be null or a live handle; `out` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pv_job_bbox(job: *const PvJob, out: *mut BBox) -> bool {
    guard(false, || {
        match (unsafe { job_ref(job) }.and_then(Job::bbox), out.is_null()) {
            (Some(b), false) => {
                unsafe { out.write(b) };
                true
            }
            _ => false,
        }
    })
}

/// Creates a cancel flag (initially not set). Free with `pv_cancel_free`.
#[unsafe(no_mangle)]
pub extern "C" fn pv_cancel_new() -> *mut PvCancel {
    guard(ptr::null_mut(), || {
        Box::into_raw(Box::new(PvCancel {
            token: CancelToken::new(),
        }))
    })
}

/// Sets the flag. Safe to call from any thread, any number of times. A send
/// using it stops after its current chunk and writes `PU;`. NULL is ignored.
///
/// # Safety
/// `cancel` must be null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pv_cancel_request(cancel: *const PvCancel) {
    guard((), || {
        if let Some(c) = unsafe { cancel.as_ref() } {
            c.token.cancel();
        }
    })
}

/// Frees a cancel flag. NULL is ignored. Must not be called while a send
/// using it is still running.
///
/// # Safety
/// `cancel` must be null or a live handle, and is invalid afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pv_cancel_free(cancel: *mut PvCancel) {
    guard((), || {
        if !cancel.is_null() {
            drop(unsafe { Box::from_raw(cancel) });
        }
    })
}

/// Sends the job to a file standing in for the cutter's serial port.
///
/// BLOCKS until the job is written, cancelled or fails: run it on a worker
/// thread. The file at `utf8_path` is created or truncated. The HPGL is
/// written in chunks of at most 256 bytes, each ending on a command
/// boundary, with `delay_ms` between chunks.
///
/// - `cancel` (may be NULL): checked before every chunk; see `pv_cancel_request`.
/// - `on_progress` (may be NULL) is called with `user` on this thread.
/// - `err_buf` (may be NULL): on `PV_STATUS_IO_ERROR`, receives a UTF-8,
///   NUL-terminated message truncated to `err_len` bytes; set to "" otherwise.
///
/// Returns `PV_STATUS_OK`, `PV_STATUS_CANCELLED` (the file then ends with
/// `PU;`), `PV_STATUS_IO_ERROR` or `PV_STATUS_NULL_ARGUMENT`.
///
/// # Safety
/// `job` must be a live handle and `cancel` null or a live handle, both
/// staying alive until this returns. `utf8_path` must be NUL-terminated.
/// `err_buf` must be null or point to `err_len` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pv_job_send_to_file(
    job: *const PvJob,
    utf8_path: *const c_char,
    delay_ms: u32,
    cancel: *const PvCancel,
    on_progress: PvProgressFn,
    user: *mut c_void,
    err_buf: *mut c_char,
    err_len: usize,
) -> PvStatus {
    guard(PvStatus::Panic, || {
        let fail = |msg: &str| {
            unsafe { write_message(err_buf, err_len, msg) };
            PvStatus::IoError
        };
        unsafe { write_message(err_buf, err_len, "") };
        let Some(job) = (unsafe { job_ref(job) }) else {
            return PvStatus::NullArgument;
        };
        if utf8_path.is_null() {
            return PvStatus::NullArgument;
        }
        let Ok(path) = unsafe { CStr::from_ptr(utf8_path) }.to_str() else {
            return fail("output path is not valid UTF-8");
        };
        let mut file = match File::create(path) {
            Ok(f) => f,
            Err(e) => return fail(&format!("cannot create {path}: {e}")),
        };
        let no_cancel = CancelToken::new();
        let token = unsafe { cancel.as_ref() }.map_or(&no_cancel, |c| &c.token);
        let opts = SendOptions {
            delay: Duration::from_millis(u64::from(delay_ms)),
            ..SendOptions::default()
        };
        let report = |p: Progress| {
            if let Some(cb) = on_progress {
                unsafe { cb(user, &p) };
            }
        };
        match send(job, &mut file, &opts, token, report) {
            Ok(SendOutcome::Completed) => PvStatus::Ok,
            Ok(SendOutcome::Cancelled) => PvStatus::Cancelled,
            Err(e) => fail(&format!("write to {path} failed: {e}")),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const TWO_SHAPES: &[u8] = b"IN;SP1;\nPU400,400;PD2400,400,1400,2132,400,400;\n\
        PU3000,400;PD5000,400,5000,2400,3000,2400,3000,400;PU0,0;\n";

    fn parse(input: &[u8]) -> (PvStatus, *mut PvJob, PvParseError) {
        let mut job = ptr::null_mut();
        let mut err = PvParseError {
            offset: 99,
            kind: PvParseErrorKind::None,
            message: [1; PV_MESSAGE_LEN],
        };
        let st = unsafe { pv_job_parse(input.as_ptr(), input.len(), &mut job, &mut err) };
        (st, job, err)
    }

    fn message(e: &PvParseError) -> String {
        unsafe { CStr::from_ptr(e.message.as_ptr()) }
            .to_str()
            .unwrap()
            .to_owned()
    }

    /// A unique path in the system temp dir, removed on drop.
    struct TempPath(std::path::PathBuf);
    impl TempPath {
        fn new(tag: &str) -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            Self(
                std::env::temp_dir()
                    .join(format!("plotview-ffi-{}-{tag}-{n}.plt", std::process::id())),
            )
        }
        fn c(&self) -> CString {
            CString::new(self.0.to_str().unwrap()).unwrap()
        }
    }
    impl Drop for TempPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn version_matches_cargo() {
        let v = unsafe { CStr::from_ptr(pv_version()) };
        assert_eq!(v.to_str().unwrap(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn parse_and_read_geometry() {
        let (st, job, err) = parse(TWO_SHAPES);
        assert_eq!(st, PvStatus::Ok);
        assert_eq!(err.kind, PvParseErrorKind::None);
        assert_eq!(message(&err), "");
        unsafe {
            assert_eq!(pv_job_cut_count(job), 2);
            assert_eq!(pv_job_cut_segment_count(job), 7);

            let (mut len, mut tool) = (0usize, 0u8);
            let pts = pv_job_cut(job, 1, &mut len, &mut tool);
            let pts = std::slice::from_raw_parts(pts, len);
            assert_eq!(tool, 1);
            assert_eq!(pts[0], PointMm { x: 75.0, y: 10.0 });
            assert_eq!(pts.len(), 5);

            assert!(pv_job_cut(job, 2, &mut len, ptr::null_mut()).is_null());
            assert_eq!(len, 0);

            let tr = pv_job_travels(job, &mut len);
            assert_eq!(len, 3);
            assert_eq!((*tr).to, PointMm { x: 10.0, y: 10.0 });

            let mut b = BBox {
                min_x: 0.0,
                min_y: 0.0,
                max_x: 0.0,
                max_y: 0.0,
            };
            assert!(pv_job_bbox(job, &mut b));
            assert_eq!((b.max_x - b.min_x, b.max_y - b.min_y), (115.0, 50.0));
            pv_job_free(job);
        }
    }

    #[test]
    fn parse_error_crosses_with_offset_kind_and_message() {
        let (st, job, err) = parse(b"IN;PU0,0;PD4000,0,4000;ZZ12;");
        assert_eq!(st, PvStatus::ParseError);
        assert!(job.is_null());
        assert_eq!(
            (err.offset, err.kind),
            (18, PvParseErrorKind::OddCoordinateCount)
        );
        assert_eq!(message(&err), "odd number of coordinates at byte 18");
    }

    #[test]
    fn long_message_is_truncated_and_terminated() {
        let mut small = [7 as c_char; 8];
        unsafe { write_message(small.as_mut_ptr(), small.len(), "unknown command") };
        assert_eq!(
            unsafe { CStr::from_ptr(small.as_ptr()) }.to_str().unwrap(),
            "unknown"
        );
        let mut tiny = [7 as c_char; 3];
        unsafe { write_message(tiny.as_mut_ptr(), tiny.len(), "é!") }; // 'é' is 2 bytes
        assert_eq!(
            unsafe { CStr::from_ptr(tiny.as_ptr()) }.to_str().unwrap(),
            "é"
        );
        unsafe { write_message(tiny.as_mut_ptr(), 2, "é") }; // no room: cut before 'é'
        assert_eq!(tiny[0], 0);
    }

    #[test]
    fn null_arguments_are_rejected_not_dereferenced() {
        unsafe {
            let mut job = ptr::null_mut();
            assert_eq!(
                pv_job_parse(ptr::null(), 5, &mut job, ptr::null_mut()),
                PvStatus::NullArgument
            );
            assert_eq!(
                pv_job_parse(b"IN;".as_ptr(), 3, ptr::null_mut(), ptr::null_mut()),
                PvStatus::NullArgument
            );
            // Empty input with a null pointer is fine: an empty job.
            assert_eq!(
                pv_job_parse(ptr::null(), 0, &mut job, ptr::null_mut()),
                PvStatus::Ok
            );
            assert_eq!(pv_job_cut_count(job), 0);
            assert!(!pv_job_bbox(
                job,
                &mut BBox {
                    min_x: 0.,
                    min_y: 0.,
                    max_x: 0.,
                    max_y: 0.
                }
            ));
            let mut len = 1;
            assert!(pv_job_travels(job, &mut len).is_null());
            assert_eq!(len, 0);
            pv_job_free(job);

            assert_eq!(pv_job_cut_count(ptr::null()), 0);
            assert!(pv_job_cut(ptr::null(), 0, ptr::null_mut(), ptr::null_mut()).is_null());
            pv_job_free(ptr::null_mut());
            pv_cancel_request(ptr::null());
            pv_cancel_free(ptr::null_mut());
            let path = CString::new("x").unwrap();
            let st = pv_job_send_to_file(
                ptr::null(),
                path.as_ptr(),
                0,
                ptr::null(),
                None,
                ptr::null_mut(),
                ptr::null_mut(),
                0,
            );
            assert_eq!(st, PvStatus::NullArgument);
        }
    }

    unsafe extern "C" fn count_progress(user: *mut c_void, p: *const Progress) {
        let seen = unsafe { &mut *user.cast::<Vec<Progress>>() };
        seen.push(unsafe { *p });
    }

    #[test]
    fn send_writes_file_and_reports_progress() {
        let (_, job, _) = parse(TWO_SHAPES);
        let out = TempPath::new("ok");
        let mut seen: Vec<Progress> = Vec::new();
        let mut msg = [1 as c_char; 64];
        let st = unsafe {
            pv_job_send_to_file(
                job,
                out.c().as_ptr(),
                0,
                ptr::null(),
                Some(count_progress),
                (&mut seen as *mut Vec<Progress>).cast(),
                msg.as_mut_ptr(),
                msg.len(),
            )
        };
        assert_eq!(st, PvStatus::Ok);
        assert_eq!(msg[0], 0);
        let written = std::fs::read(&out.0).unwrap();
        let reparsed = Job::parse(&written).unwrap();
        assert_eq!(reparsed.cuts(), unsafe { &*job }.job.cuts());
        let last = seen.last().unwrap();
        assert_eq!(
            (last.bytes_sent, last.chunks_sent),
            (written.len(), last.chunks_total)
        );
        unsafe { pv_job_free(job) };
    }

    #[test]
    fn cancelled_send_ends_with_pen_up() {
        let (_, job, _) = parse(TWO_SHAPES);
        let out = TempPath::new("cancel");
        unsafe {
            let cancel = pv_cancel_new();
            pv_cancel_request(cancel);
            let st = pv_job_send_to_file(
                job,
                out.c().as_ptr(),
                0,
                cancel,
                None,
                ptr::null_mut(),
                ptr::null_mut(),
                0,
            );
            assert_eq!(st, PvStatus::Cancelled);
            pv_cancel_free(cancel);
            pv_job_free(job);
        }
        assert_eq!(std::fs::read(&out.0).unwrap(), b"PU;");
    }

    #[test]
    fn unwritable_path_is_an_io_error_with_message() {
        let (_, job, _) = parse(TWO_SHAPES);
        let dir = std::env::temp_dir()
            .join("plotview-no-such-dir")
            .join("out.plt");
        let path = CString::new(dir.to_str().unwrap()).unwrap();
        let mut msg = [0 as c_char; 256];
        let st = unsafe {
            pv_job_send_to_file(
                job,
                path.as_ptr(),
                0,
                ptr::null(),
                None,
                ptr::null_mut(),
                msg.as_mut_ptr(),
                msg.len(),
            )
        };
        assert_eq!(st, PvStatus::IoError);
        let text = unsafe { CStr::from_ptr(msg.as_ptr()) }.to_str().unwrap();
        assert!(text.starts_with("cannot create"), "{text}");
        unsafe { pv_job_free(job) };
    }
}
