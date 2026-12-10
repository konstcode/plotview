//! Generates `samples/big.plt`: a 20 x 20 grid of circles, each drawn as a
//! 128-segment polygon, for 51,200 pen-down segments.
//!
//! Run from the repo root:
//!     cargo run --manifest-path core/Cargo.toml --example gen_big -- samples/big.plt
//! Without an argument it prints to stdout.

use std::f64::consts::TAU;
use std::fmt::Write as _;
use std::io::Write as _;

const GRID: i32 = 20; // circles per row and column
const SIDES: i32 = 128; // segments per circle
const PITCH: f64 = 400.0; // 10 mm between centres, in plotter units
const RADIUS: f64 = 180.0; // 4.5 mm

fn main() -> std::io::Result<()> {
    let mut s = String::from("IN;SP1;\n");
    for row in 0..GRID {
        for col in 0..GRID {
            let (cx, cy) = (
                PITCH * (f64::from(col) + 1.0),
                PITCH * (f64::from(row) + 1.0),
            );
            let pt = |i: i32| {
                let a = TAU * f64::from(i) / f64::from(SIDES);
                (
                    (cx + RADIUS * a.cos()).round() as i32,
                    (cy + RADIUS * a.sin()).round() as i32,
                )
            };
            let (x0, y0) = pt(0);
            write!(s, "PU{x0},{y0};PD").unwrap();
            for i in 1..=SIDES {
                let (x, y) = pt(i % SIDES); // last point closes the circle exactly
                write!(s, "{}{x},{y}", if i > 1 { "," } else { "" }).unwrap();
            }
            s.push_str(";\n");
        }
    }
    s.push_str("PU0,0;\n");

    match std::env::args().nth(1) {
        Some(path) => std::fs::write(&path, &s)?,
        None => std::io::stdout().write_all(s.as_bytes())?,
    }
    eprintln!(
        "{} circles, {} cut segments, {} bytes",
        GRID * GRID,
        GRID * GRID * SIDES,
        s.len()
    );
    Ok(())
}
