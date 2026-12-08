//! C ABI for the Qt app. Every function here is `extern "C"` and prefixed `pv_`.
//! The header `include/plotview_core.h` is generated from this file by cbindgen.

use std::ffi::{CStr, c_char};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_cargo() {
        let v = unsafe { CStr::from_ptr(pv_version()) };
        assert_eq!(v.to_str().unwrap(), env!("CARGO_PKG_VERSION"));
    }
}
