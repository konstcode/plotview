//! Sending a job to a (simulated) cutter: HPGL serialization, chunking on
//! command boundaries, throttled writes, progress and cancellation.

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::job::Job;
use crate::parse::Command;

/// Largest chunk the cutter accepts, in bytes.
pub const MAX_CHUNK: usize = 256;
/// Smallest allowed chunk size. Must hold the longest single-point command,
/// `PD-8388608,-8388608;` (20 bytes).
pub const MIN_CHUNK: usize = 32;
/// Sent when a job is cancelled so the knife lifts.
pub(crate) const CANCEL_TAIL: &[u8] = b"PU;";

/// Serialize the job to HPGL and split it into chunks of at most `max_chunk`
/// bytes (clamped to `MIN_CHUNK..=MAX_CHUNK`). Chunks always end on a `;`:
/// a command is never split across chunks. A coordinate list too long for
/// one chunk is re-emitted as several commands of the same kind
/// (`PD a,b,c,d;` -> `PD a,b;PD c,d;`), which plots identically.
pub fn hpgl_chunks(job: &Job, max_chunk: usize) -> Vec<String> {
    let max = max_chunk.clamp(MIN_CHUNK, MAX_CHUNK);
    let mut chunks = Vec::new();
    let mut cur = String::new();
    let mut cmds = Vec::new();
    for cmd in job.commands() {
        cmds.clear();
        encode(cmd, max, &mut cmds);
        for c in cmds.drain(..) {
            if !cur.is_empty() && cur.len() + c.len() > max {
                chunks.push(std::mem::take(&mut cur));
            }
            cur.push_str(&c);
        }
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

/// Encode one command, splitting its coordinate list so each piece is <= max bytes.
fn encode(cmd: &Command, max: usize, out: &mut Vec<String>) {
    let pts = match cmd {
        Command::Initialize => return out.push("IN;".into()),
        Command::SelectPen(n) => return out.push(format!("SP{n};")),
        Command::PenUp(p) | Command::PenDown(p) | Command::PlotAbsolute(p) => p,
    };
    let m = cmd.mnemonic();
    let mut s = String::from(m);
    for p in pts {
        let item = format!("{},{}", p.x, p.y);
        if s.len() > m.len() {
            // "," + item + ";" must still fit.
            if s.len() + 1 + item.len() + 1 > max {
                s.push(';');
                out.push(std::mem::replace(&mut s, String::from(m)));
            } else {
                s.push(',');
            }
        }
        s.push_str(&item);
    }
    s.push(';');
    out.push(s);
}

/// Shared cancel flag. Clone it to the thread that wants to cancel.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendOptions {
    /// Chunk size limit in bytes (clamped to `MIN_CHUNK..=MAX_CHUNK`).
    pub max_chunk: usize,
    /// Pause between chunks, simulating a slow serial port.
    pub delay: Duration,
}

impl Default for SendOptions {
    fn default() -> Self {
        SendOptions {
            max_chunk: MAX_CHUNK,
            delay: Duration::from_millis(10),
        }
    }
}

/// Progress after each chunk. `bytes_total` excludes the `PU;` written on cancel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)] // shared with C as-is, see ffi.rs
pub struct Progress {
    pub bytes_sent: usize,
    pub bytes_total: usize,
    pub chunks_sent: usize,
    pub chunks_total: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOutcome {
    Completed,
    /// Stopped early; the stream ends with `PU;`.
    Cancelled,
}

/// Write the job to `writer` chunk by chunk, sleeping `opts.delay` between
/// chunks and flushing after each one.
///
/// `on_progress` is called once before the first chunk (0 sent) and after
/// every chunk, on the calling thread. `cancel` is checked before each chunk
/// and during the delay; once set, no further job chunks are written and
/// `PU;` is written so the knife lifts. A chunk already being written is
/// always completed. Write errors are returned as-is (nothing more is written).
pub fn send<W: Write + ?Sized>(
    job: &Job,
    writer: &mut W,
    opts: &SendOptions,
    cancel: &CancelToken,
    mut on_progress: impl FnMut(Progress),
) -> io::Result<SendOutcome> {
    let chunks = hpgl_chunks(job, opts.max_chunk);
    let mut progress = Progress {
        bytes_sent: 0,
        bytes_total: chunks.iter().map(String::len).sum(),
        chunks_sent: 0,
        chunks_total: chunks.len(),
    };
    on_progress(progress);
    for (i, chunk) in chunks.iter().enumerate() {
        if i > 0 {
            sleep_unless_cancelled(opts.delay, cancel);
        }
        if cancel.is_cancelled() {
            writer.write_all(CANCEL_TAIL)?;
            writer.flush()?;
            return Ok(SendOutcome::Cancelled);
        }
        writer.write_all(chunk.as_bytes())?;
        writer.flush()?;
        progress.bytes_sent += chunk.len();
        progress.chunks_sent += 1;
        on_progress(progress);
    }
    Ok(SendOutcome::Completed)
}

/// Sleep for `d`, waking early (within a few ms) if cancelled.
fn sleep_unless_cancelled(d: Duration, cancel: &CancelToken) {
    const SLICE: Duration = Duration::from_millis(5);
    let end = Instant::now() + d;
    while !cancel.is_cancelled() {
        let now = Instant::now();
        if now >= end {
            break;
        }
        thread::sleep((end - now).min(SLICE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{COORD_MIN, parse_commands};

    const SQUARE: &str = "IN;SP1;PU0,0;PD4000,0,4000,4000,0,4000,0,0;PU;";

    /// A job with one PD holding `n` points, far longer than one chunk.
    fn long_job(n: i32) -> Job {
        let mut s = String::from("IN;SP1;PU0,0;PD");
        for i in 0..n {
            if i > 0 {
                s.push(',');
            }
            s += &format!("{},{}", i * 37 % 40000, -(i * 91 % 40000));
        }
        s += ";PU0,0;";
        Job::parse(s.as_bytes()).unwrap()
    }

    fn fast() -> SendOptions {
        SendOptions {
            max_chunk: MAX_CHUNK,
            delay: Duration::ZERO,
        }
    }

    #[test]
    fn small_job_is_one_chunk() {
        let job = Job::parse(SQUARE.as_bytes()).unwrap();
        assert_eq!(hpgl_chunks(&job, MAX_CHUNK), vec![SQUARE.to_string()]);
    }

    #[test]
    fn chunks_respect_size_and_command_boundaries() {
        let job = long_job(5000);
        for max in [MIN_CHUNK, 50, 100, MAX_CHUNK] {
            let chunks = hpgl_chunks(&job, max);
            assert!(chunks.len() > 1);
            for c in &chunks {
                assert!(c.len() <= max, "chunk of {} bytes > {max}", c.len());
                assert!(c.ends_with(';'));
                // A chunk on its own parses: no command was cut in half.
                parse_commands(c.as_bytes()).unwrap_or_else(|e| panic!("{e} in {c:?}"));
            }
            // And the whole stream draws exactly the same thing.
            let again = Job::parse(chunks.concat().as_bytes()).unwrap();
            assert_eq!(again.cuts(), job.cuts());
            assert_eq!(again.travels(), job.travels());
        }
    }

    #[test]
    fn widest_coordinates_fit_min_chunk() {
        let s = format!("PD{0},{0},{0},{0};", COORD_MIN);
        let job = Job::parse(s.as_bytes()).unwrap();
        let chunks = hpgl_chunks(&job, 0); // clamped up to MIN_CHUNK
        assert!(chunks.iter().all(|c| c.len() <= MIN_CHUNK));
        assert_eq!(chunks.concat(), "PD-8388608,-8388608;PD-8388608,-8388608;");
    }

    #[test]
    fn completed_send_writes_everything() {
        let job = long_job(2000);
        let mut out = Vec::new();
        let mut reports = Vec::new();
        let r = send(&job, &mut out, &fast(), &CancelToken::new(), |p| {
            reports.push(p)
        })
        .unwrap();
        assert_eq!(r, SendOutcome::Completed);
        assert_eq!(out, hpgl_chunks(&job, MAX_CHUNK).concat().into_bytes());
        let last = *reports.last().unwrap();
        assert_eq!(reports[0].bytes_sent, 0);
        assert_eq!(last.bytes_sent, last.bytes_total);
        assert_eq!(last.chunks_sent, last.chunks_total);
        assert_eq!(reports.len(), last.chunks_total + 1);
    }

    /// Cancels the token once `after` chunks have been written.
    struct CancelAfter {
        out: Vec<u8>,
        writes: usize,
        after: usize,
        token: CancelToken,
    }

    impl Write for CancelAfter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.out.extend_from_slice(buf);
            self.writes += 1;
            if self.writes == self.after {
                self.token.cancel();
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn cancel_stops_after_current_chunk_and_lifts_pen() {
        let job = long_job(2000);
        let chunks = hpgl_chunks(&job, MAX_CHUNK);
        let token = CancelToken::new();
        let mut w = CancelAfter {
            out: Vec::new(),
            writes: 0,
            after: 3,
            token: token.clone(),
        };
        let r = send(&job, &mut w, &fast(), &token, |_| {}).unwrap();
        assert_eq!(r, SendOutcome::Cancelled);
        let expected = chunks[..3].concat() + "PU;";
        assert_eq!(String::from_utf8(w.out).unwrap(), expected);
    }

    #[test]
    fn cancel_before_start_writes_only_pen_up() {
        let job = long_job(100);
        let token = CancelToken::new();
        token.cancel();
        let mut out = Vec::new();
        assert_eq!(
            send(&job, &mut out, &fast(), &token, |_| {}).unwrap(),
            SendOutcome::Cancelled
        );
        assert_eq!(out, b"PU;");
    }

    #[test]
    fn cancel_from_another_thread() {
        let job = long_job(5000); // ~170 chunks x 5 ms: ~1 s if not cancelled
        let opts = SendOptions {
            max_chunk: MAX_CHUNK,
            delay: Duration::from_millis(5),
        };
        let token = CancelToken::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = {
            let token = token.clone();
            thread::spawn(move || {
                let mut out = Vec::new();
                let r = send(&job, &mut out, &opts, &token, |p| {
                    let _ = tx.send(p);
                });
                (r.unwrap(), out)
            })
        };
        // Wait until a few chunks are out, then cancel from this thread.
        while rx.recv().unwrap().chunks_sent < 3 {}
        token.cancel();
        let (r, out) = worker.join().unwrap();
        assert_eq!(r, SendOutcome::Cancelled);
        assert!(out.ends_with(b"PU;"));
        let full_len: usize = hpgl_chunks(&long_job(5000), MAX_CHUNK)
            .iter()
            .map(String::len)
            .sum();
        assert!(out.len() < full_len);
    }

    #[test]
    fn write_error_is_returned() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "unplugged"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let job = Job::parse(SQUARE.as_bytes()).unwrap();
        let e = send(&job, &mut Broken, &fast(), &CancelToken::new(), |_| {}).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::BrokenPipe);
    }
}
