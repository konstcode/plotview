//! HPGL tokenizer/parser: raw bytes -> `Vec<Command>`.
//!
//! Supported subset: `IN`, `PU`, `PD`, `PA`, `SP`. Mnemonics are
//! case-insensitive. Whitespace (including newlines) is allowed between
//! commands, after a mnemonic and around parameter separators; parameters are
//! separated by `,` or by whitespace. Every command must end with `;`.
//! Empty commands (`;;`) are skipped.
//!
//! The parser never panics on any input; errors carry the byte offset of the
//! offending token.

use std::fmt;

/// Plotter units per millimetre.
pub const UNITS_PER_MM: f64 = 40.0;
/// Smallest accepted coordinate (HP-GL/2 integer range).
pub const COORD_MIN: i64 = -(1 << 23);
/// Largest accepted coordinate (HP-GL/2 integer range).
pub const COORD_MAX: i64 = (1 << 23) - 1;
/// Largest accepted pen/tool number for `SP`.
pub const PEN_MAX: i64 = 255;

/// A point in plotter units (1/40 mm).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct PlotPoint {
    pub x: i32,
    pub y: i32,
}

/// One parsed HPGL command, with coordinates in plotter units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `IN;` initialise: pen up, position 0,0.
    Initialize,
    /// `PU[x,y...];` pen up, then move to each point.
    PenUp(Vec<PlotPoint>),
    /// `PD[x,y...];` pen down, then draw to each point.
    PenDown(Vec<PlotPoint>),
    /// `PA[x,y...];` move to each point with the current pen state.
    PlotAbsolute(Vec<PlotPoint>),
    /// `SP[n];` select pen/tool `n` (`SP;` means pen 0).
    SelectPen(u8),
}

impl Command {
    /// The two-letter mnemonic, upper case.
    pub fn mnemonic(&self) -> &'static str {
        match self {
            Command::Initialize => "IN",
            Command::PenUp(_) => "PU",
            Command::PenDown(_) => "PD",
            Command::PlotAbsolute(_) => "PA",
            Command::SelectPen(_) => "SP",
        }
    }
}

/// Why parsing failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseErrorKind {
    /// A byte that cannot start a command (not a letter or `;`).
    ExpectedCommand,
    /// A mnemonic outside the supported subset. Holds the mnemonic as read.
    UnknownCommand(String),
    /// A parameter list contained something other than a number.
    ExpectedNumber,
    /// A number with a fractional part; coordinates must be integers.
    NotAnInteger,
    /// A number outside the allowed range for its command.
    NumberOutOfRange,
    /// `PU`/`PD`/`PA` with an x but no matching y.
    OddCoordinateCount,
    /// More parameters than the command accepts (e.g. `IN5;`).
    TooManyParameters,
    /// The command was not terminated with `;` (including at end of input).
    MissingTerminator,
}

impl fmt::Display for ParseErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExpectedCommand => f.write_str("expected a command"),
            Self::UnknownCommand(m) => write!(f, "unknown command '{m}'"),
            Self::ExpectedNumber => f.write_str("expected a number or ';'"),
            Self::NotAnInteger => f.write_str("number is not an integer"),
            Self::NumberOutOfRange => f.write_str("number out of range"),
            Self::OddCoordinateCount => f.write_str("odd number of coordinates"),
            Self::TooManyParameters => f.write_str("too many parameters"),
            Self::MissingTerminator => f.write_str("missing ';'"),
        }
    }
}

/// A parse failure at a byte offset into the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// Byte offset of the offending token (may equal the input length when
    /// the input ends too early).
    pub offset: usize,
    pub kind: ParseErrorKind,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.kind, self.offset)
    }
}

impl std::error::Error for ParseError {}

/// Parse HPGL text into commands.
pub fn parse_commands(input: &[u8]) -> Result<Vec<Command>, ParseError> {
    let mut p = Parser { s: input, pos: 0 };
    let mut out = Vec::new();
    loop {
        p.skip_ws();
        let Some(c) = p.peek() else { break };
        if c == b';' {
            p.pos += 1;
            continue;
        }
        let start = p.pos;
        if !c.is_ascii_alphabetic() {
            return Err(err(start, ParseErrorKind::ExpectedCommand));
        }
        let mut name = String::with_capacity(2);
        while name.len() < 2 {
            match p.peek() {
                Some(b) if b.is_ascii_alphabetic() => {
                    name.push(b.to_ascii_uppercase() as char);
                    p.pos += 1;
                }
                _ => break,
            }
        }
        let kind = match name.as_str() {
            "IN" => Kind::In,
            "PU" => Kind::Pu,
            "PD" => Kind::Pd,
            "PA" => Kind::Pa,
            "SP" => Kind::Sp,
            _ => return Err(err(start, ParseErrorKind::UnknownCommand(name))),
        };
        let params = p.params()?;
        out.push(build(kind, &params)?);
    }
    Ok(out)
}

#[derive(Clone, Copy)]
enum Kind {
    In,
    Pu,
    Pd,
    Pa,
    Sp,
}

/// A raw numeric parameter. Values too large for i64 are saturated, which
/// still fails every range check.
struct Param {
    value: i64,
    offset: usize,
}

fn err(offset: usize, kind: ParseErrorKind) -> ParseError {
    ParseError { offset, kind }
}

fn build(kind: Kind, params: &[Param]) -> Result<Command, ParseError> {
    match kind {
        Kind::In => match params.first() {
            Some(p) => Err(err(p.offset, ParseErrorKind::TooManyParameters)),
            None => Ok(Command::Initialize),
        },
        Kind::Sp => match params {
            [] => Ok(Command::SelectPen(0)),
            [p] if (0..=PEN_MAX).contains(&p.value) => Ok(Command::SelectPen(p.value as u8)),
            [p] => Err(err(p.offset, ParseErrorKind::NumberOutOfRange)),
            [_, extra, ..] => Err(err(extra.offset, ParseErrorKind::TooManyParameters)),
        },
        Kind::Pu | Kind::Pd | Kind::Pa => {
            if let Some(p) = params
                .iter()
                .find(|p| !(COORD_MIN..=COORD_MAX).contains(&p.value))
            {
                return Err(err(p.offset, ParseErrorKind::NumberOutOfRange));
            }
            if !params.len().is_multiple_of(2) {
                let last = &params[params.len() - 1];
                return Err(err(last.offset, ParseErrorKind::OddCoordinateCount));
            }
            // Range-checked above, so the casts are lossless.
            let pts: Vec<PlotPoint> = params
                .chunks_exact(2)
                .map(|xy| PlotPoint {
                    x: xy[0].value as i32,
                    y: xy[1].value as i32,
                })
                .collect();
            Ok(match kind {
                Kind::Pu => Command::PenUp(pts),
                Kind::Pd => Command::PenDown(pts),
                _ => Command::PlotAbsolute(pts),
            })
        }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
            self.pos += 1;
        }
    }

    /// Parameters after a mnemonic, up to and including the `;`.
    fn params(&mut self) -> Result<Vec<Param>, ParseError> {
        let mut v = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b';') {
            self.pos += 1;
            return Ok(v);
        }
        loop {
            self.skip_ws();
            v.push(self.number()?);
            let after_number = self.pos;
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b';') => {
                    self.pos += 1;
                    return Ok(v);
                }
                // Whitespace also separates parameters: "PD 10 20;".
                Some(b) if self.pos > after_number && is_number_start(b) => {}
                _ => return Err(err(self.pos, ParseErrorKind::MissingTerminator)),
            }
        }
    }

    fn number(&mut self) -> Result<Param, ParseError> {
        let start = self.pos;
        let neg = match self.peek() {
            Some(b'-') => {
                self.pos += 1;
                true
            }
            Some(b'+') => {
                self.pos += 1;
                false
            }
            _ => false,
        };
        let digits_start = self.pos;
        let mut value: i64 = 0;
        while let Some(b) = self.peek().filter(u8::is_ascii_digit) {
            // Saturate instead of overflowing; anything this big is out of range anyway.
            value = value.saturating_mul(10).saturating_add(i64::from(b - b'0'));
            self.pos += 1;
        }
        if self.pos == digits_start {
            let kind = if self.peek().is_none() {
                ParseErrorKind::MissingTerminator
            } else {
                ParseErrorKind::ExpectedNumber
            };
            return Err(err(self.pos, kind));
        }
        if self.peek() == Some(b'.') {
            return Err(err(start, ParseErrorKind::NotAnInteger));
        }
        Ok(Param {
            value: if neg { -value } else { value },
            offset: start,
        })
    }
}

fn is_number_start(b: u8) -> bool {
    b.is_ascii_digit() || b == b'-' || b == b'+'
}

#[cfg(test)]
mod tests {
    use super::*;
    use ParseErrorKind::*;

    fn pts(v: &[(i32, i32)]) -> Vec<PlotPoint> {
        v.iter().map(|&(x, y)| PlotPoint { x, y }).collect()
    }

    fn fail(input: &str) -> ParseError {
        parse_commands(input.as_bytes()).expect_err("expected a parse error")
    }

    #[test]
    fn parses_square() {
        let cmds = parse_commands(b"IN;SP1;PU0,0;PD4000,0,4000,4000,0,4000,0,0;PU;").unwrap();
        assert_eq!(
            cmds,
            vec![
                Command::Initialize,
                Command::SelectPen(1),
                Command::PenUp(pts(&[(0, 0)])),
                Command::PenDown(pts(&[(4000, 0), (4000, 4000), (0, 4000), (0, 0)])),
                Command::PenUp(vec![]),
            ]
        );
    }

    #[test]
    fn whitespace_case_and_separators() {
        let cmds = parse_commands(b"  in ;\r\n sp 2;\n\tpa 1 , -2 ,+3 4 ;;pd;\n").unwrap();
        assert_eq!(
            cmds,
            vec![
                Command::Initialize,
                Command::SelectPen(2),
                Command::PlotAbsolute(pts(&[(1, -2), (3, 4)])),
                Command::PenDown(vec![]),
            ]
        );
    }

    #[test]
    fn empty_input_is_ok() {
        assert_eq!(parse_commands(b"").unwrap(), vec![]);
        assert_eq!(parse_commands(b" \n ; ").unwrap(), vec![]);
    }

    #[test]
    fn sp_without_number_is_pen_zero() {
        assert_eq!(parse_commands(b"SP;").unwrap(), vec![Command::SelectPen(0)]);
    }

    #[test]
    fn coordinate_range_limits() {
        let ok = format!("PA{COORD_MIN},{COORD_MAX};");
        assert!(parse_commands(ok.as_bytes()).is_ok());
        let e = fail(&format!("PA0,{};", COORD_MAX + 1));
        assert_eq!(e, err(4, NumberOutOfRange));
    }

    #[test]
    fn broken_sample_reports_odd_coordinates() {
        // The dangling "4000" starts at byte 18.
        assert_eq!(
            fail("IN;PU0,0;PD4000,0,4000;ZZ12;"),
            err(18, OddCoordinateCount)
        );
    }

    #[test]
    fn unknown_command() {
        assert_eq!(fail("IN;ZZ12;"), err(3, UnknownCommand("ZZ".into())));
        assert_eq!(fail("IN;P;"), err(3, UnknownCommand("P".into())));
        assert_eq!(fail("IN;pr1,1;"), err(3, UnknownCommand("PR".into())));
    }

    #[test]
    fn missing_terminator() {
        assert_eq!(fail("PU0,0"), err(5, MissingTerminator));
        assert_eq!(fail("PU0,0PD1,1;"), err(5, MissingTerminator));
        assert_eq!(fail("IN"), err(2, MissingTerminator));
        assert_eq!(fail("PD1,"), err(4, MissingTerminator));
    }

    #[test]
    fn bad_numbers() {
        assert_eq!(fail("PD1.5,2;"), err(2, NotAnInteger));
        assert_eq!(fail("PD1,;"), err(4, ExpectedNumber));
        assert_eq!(fail("PD,1;"), err(2, ExpectedNumber));
        assert_eq!(fail("PD-;"), err(3, ExpectedNumber));
        assert_eq!(fail("PDX;"), err(2, ExpectedNumber));
        // Far beyond i64: must saturate, not panic.
        assert_eq!(
            fail("PD99999999999999999999999999,0;"),
            err(2, NumberOutOfRange)
        );
        assert_eq!(
            fail("PD-99999999999999999999999999,0;"),
            err(2, NumberOutOfRange)
        );
    }

    #[test]
    fn pen_number_checks() {
        assert_eq!(fail("SP256;"), err(2, NumberOutOfRange));
        assert_eq!(fail("SP-1;"), err(2, NumberOutOfRange));
        assert_eq!(fail("SP1,2;"), err(4, TooManyParameters));
        assert_eq!(fail("IN5;"), err(2, TooManyParameters));
    }

    #[test]
    fn garbage_bytes() {
        assert_eq!(fail("IN;\u{00e9}"), err(3, ExpectedCommand));
        assert_eq!(
            parse_commands(&[0xff, 0x00]).unwrap_err(),
            err(0, ExpectedCommand)
        );
        assert_eq!(fail("12;"), err(0, ExpectedCommand));
    }

    #[test]
    fn error_display_has_offset_and_reason() {
        assert_eq!(
            fail("IN;ZZ12;").to_string(),
            "unknown command 'ZZ' at byte 3"
        );
    }

    #[test]
    fn never_panics_on_random_or_truncated_input() {
        let valid = b"IN;SP1;PU400,400;PD2400,400,1400,2132,400,400;PA -5 , 6;PU;";
        for end in 0..=valid.len() {
            let _ = parse_commands(&valid[..end]);
        }
        // Deterministic xorshift so failures are reproducible.
        let alphabet = b"INPUDASZ0123456789+-,.; \n";
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..20_000 {
            let len = (next() % 40) as usize;
            let buf: Vec<u8> = (0..len)
                .map(|_| {
                    let r = next();
                    if r % 8 == 0 {
                        r as u8
                    } else {
                        alphabet[(r % alphabet.len() as u64) as usize]
                    }
                })
                .collect();
            if let Err(e) = parse_commands(&buf) {
                assert!(e.offset <= buf.len());
            }
        }
    }
}
