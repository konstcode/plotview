//! The files in samples/ parse (or fail) exactly as the brief describes.

use std::path::PathBuf;

use plotview_core::{Job, ParseErrorKind};

fn sample(name: &str) -> Vec<u8> {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "..", "samples", name]
        .iter()
        .collect();
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn square_is_100mm() {
    let job = Job::parse(&sample("square.plt")).unwrap();
    let b = job.bbox().unwrap();
    assert_eq!((b.width(), b.height()), (100.0, 100.0));
    assert_eq!(job.cuts().len(), 1);
}

#[test]
fn two_shapes_has_two_cuts_and_three_travels() {
    let job = Job::parse(&sample("two-shapes.plt")).unwrap();
    assert_eq!(job.cuts().len(), 2);
    assert_eq!(job.travels().len(), 3);
    let b = job.bbox().unwrap();
    assert_eq!((b.width(), b.height()), (115.0, 50.0));
}

#[test]
fn broken_reports_offset_and_reason() {
    let e = Job::parse(&sample("broken.plt")).unwrap_err();
    assert_eq!((e.offset, e.kind), (18, ParseErrorKind::OddCoordinateCount));
}

#[test]
fn big_has_50k_segments() {
    let job = Job::parse(&sample("big.plt")).unwrap();
    assert!(
        job.cut_segment_count() >= 50_000,
        "{}",
        job.cut_segment_count()
    );
}
