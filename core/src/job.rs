//! Interpreting commands into geometry: cut paths, travel moves, bounding box.

use crate::parse::{Command, ParseError, PlotPoint, UNITS_PER_MM, parse_commands};

/// A point in millimetres (plotter coordinates: +y is up).
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)] // shared with C as-is, see ffi.rs
pub struct PointMm {
    pub x: f64,
    pub y: f64,
}

impl From<PlotPoint> for PointMm {
    fn from(p: PlotPoint) -> Self {
        PointMm {
            x: f64::from(p.x) / UNITS_PER_MM,
            y: f64::from(p.y) / UNITS_PER_MM,
        }
    }
}

/// A pen-down polyline (at least two points).
#[derive(Debug, Clone, PartialEq)]
pub struct CutPath {
    /// Pen/tool selected with `SP` when the path was cut (0 if none).
    pub tool: u8,
    pub points: Vec<PointMm>,
}

/// A pen-up move. Zero-length moves are not recorded.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)] // shared with C as-is, see ffi.rs
pub struct Segment {
    pub from: PointMm,
    pub to: PointMm,
}

/// Axis-aligned bounding box in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)] // shared with C as-is, see ffi.rs
pub struct BBox {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl BBox {
    pub fn width(&self) -> f64 {
        self.max_x - self.min_x
    }
    pub fn height(&self) -> f64 {
        self.max_y - self.min_y
    }
}

/// A parsed plot job: the commands (used for sending) and the geometry
/// derived from them (used for drawing).
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    commands: Vec<Command>,
    cuts: Vec<CutPath>,
    travels: Vec<Segment>,
    bbox: Option<BBox>,
}

impl Job {
    /// Parse HPGL bytes into a job.
    pub fn parse(input: &[u8]) -> Result<Job, ParseError> {
        parse_commands(input).map(Job::from_commands)
    }

    /// Build a job by interpreting already-parsed commands.
    pub fn from_commands(commands: Vec<Command>) -> Job {
        let mut st = Interp::default();
        for cmd in &commands {
            match cmd {
                Command::Initialize => {
                    st.finish_cut();
                    st.down = false;
                    st.pos = PlotPoint { x: 0, y: 0 };
                }
                Command::PenUp(pts) => {
                    st.finish_cut();
                    st.down = false;
                    pts.iter().for_each(|&p| st.travel_to(p));
                }
                Command::PenDown(pts) => {
                    st.down = true;
                    pts.iter().for_each(|&p| st.cut_to(p));
                }
                Command::PlotAbsolute(pts) => {
                    for &p in pts {
                        if st.down {
                            st.cut_to(p)
                        } else {
                            st.travel_to(p)
                        }
                    }
                }
                Command::SelectPen(n) => {
                    if *n != st.pen {
                        // A tool change ends the current path; the next cut starts a new one.
                        st.finish_cut();
                        st.pen = *n;
                    }
                }
            }
        }
        st.finish_cut();
        let bbox = bbox_of(&st.cuts);
        Job {
            commands,
            cuts: st.cuts,
            travels: st.travels,
            bbox,
        }
    }

    pub fn commands(&self) -> &[Command] {
        &self.commands
    }
    pub fn cuts(&self) -> &[CutPath] {
        &self.cuts
    }
    pub fn travels(&self) -> &[Segment] {
        &self.travels
    }
    /// Bounding box of the cut paths; `None` if there are none.
    pub fn bbox(&self) -> Option<BBox> {
        self.bbox
    }
    /// Total number of pen-down segments across all cut paths.
    pub fn cut_segment_count(&self) -> usize {
        self.cuts.iter().map(|c| c.points.len() - 1).sum()
    }
}

#[derive(Default)]
struct Interp {
    pos: PlotPoint,
    down: bool,
    pen: u8,
    current: Option<CutPath>,
    cuts: Vec<CutPath>,
    travels: Vec<Segment>,
}

impl Interp {
    fn cut_to(&mut self, p: PlotPoint) {
        let (pen, pos) = (self.pen, self.pos);
        self.current
            .get_or_insert_with(|| CutPath {
                tool: pen,
                points: vec![pos.into()],
            })
            .points
            .push(p.into());
        self.pos = p;
    }

    fn travel_to(&mut self, p: PlotPoint) {
        if p != self.pos {
            self.travels.push(Segment {
                from: self.pos.into(),
                to: p.into(),
            });
        }
        self.pos = p;
    }

    fn finish_cut(&mut self) {
        if let Some(c) = self.current.take() {
            self.cuts.push(c);
        }
    }
}

fn bbox_of(cuts: &[CutPath]) -> Option<BBox> {
    let mut pts = cuts.iter().flat_map(|c| c.points.iter());
    let first = pts.next()?;
    let init = BBox {
        min_x: first.x,
        min_y: first.y,
        max_x: first.x,
        max_y: first.y,
    };
    Some(pts.fold(init, |b, p| BBox {
        min_x: b.min_x.min(p.x),
        min_y: b.min_y.min(p.y),
        max_x: b.max_x.max(p.x),
        max_y: b.max_y.max(p.y),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mm(x: f64, y: f64) -> PointMm {
        PointMm { x, y }
    }

    fn job(s: &str) -> Job {
        Job::parse(s.as_bytes()).unwrap()
    }

    #[test]
    fn square_100mm() {
        let j = job("IN;SP1;PU0,0;PD4000,0,4000,4000,0,4000,0,0;PU;");
        assert_eq!(j.cuts().len(), 1);
        assert_eq!(j.cuts()[0].tool, 1);
        assert_eq!(
            j.cuts()[0].points,
            vec![
                mm(0., 0.),
                mm(100., 0.),
                mm(100., 100.),
                mm(0., 100.),
                mm(0., 0.)
            ]
        );
        assert!(j.travels().is_empty(), "PU0,0 from 0,0 is zero-length");
        assert_eq!(
            j.bbox(),
            Some(BBox {
                min_x: 0.,
                min_y: 0.,
                max_x: 100.,
                max_y: 100.
            })
        );
        assert_eq!(j.cut_segment_count(), 4);
    }

    #[test]
    fn two_shapes() {
        let j = job("IN;SP1;\nPU400,400;PD2400,400,1400,2132,400,400;\n\
             PU3000,400;PD5000,400,5000,2400,3000,2400,3000,400;PU0,0;\n");
        assert_eq!(j.cuts().len(), 2);
        assert_eq!(j.cuts()[0].points.len(), 4);
        assert_eq!(j.cuts()[1].points.len(), 5);
        assert_eq!(
            j.travels(),
            &[
                Segment {
                    from: mm(0., 0.),
                    to: mm(10., 10.)
                },
                Segment {
                    from: mm(10., 10.),
                    to: mm(75., 10.)
                },
                Segment {
                    from: mm(75., 10.),
                    to: mm(0., 0.)
                },
            ]
        );
        let b = j.bbox().unwrap();
        assert_eq!((b.min_x, b.min_y, b.max_x, b.max_y), (10., 10., 125., 60.));
        assert_eq!((b.width(), b.height()), (115., 50.));
    }

    #[test]
    fn pa_follows_pen_state() {
        let j = job("PA40,0;PD;PA80,0,80,40;PU;PA0,0;");
        assert_eq!(j.travels().len(), 2);
        assert_eq!(j.cuts()[0].points, vec![mm(1., 0.), mm(2., 0.), mm(2., 1.)]);
    }

    #[test]
    fn pd_without_moves_makes_no_path() {
        let j = job("PU40,40;PD;PU;");
        assert!(j.cuts().is_empty());
        assert_eq!(j.bbox(), None);
    }

    #[test]
    fn consecutive_pd_continue_the_same_path() {
        let j = job("PD40,0;PD40,40;");
        assert_eq!(j.cuts().len(), 1);
        assert_eq!(j.cuts()[0].points.len(), 3);
    }

    #[test]
    fn tool_change_splits_path() {
        let j = job("SP1;PD40,0;SP2;PD40,40;SP2;PD0,40;");
        let tools: Vec<_> = j.cuts().iter().map(|c| (c.tool, c.points.len())).collect();
        assert_eq!(tools, vec![(1, 2), (2, 3)]);
    }

    #[test]
    fn in_resets_position_and_pen_state() {
        let j = job("PD40,40;IN;PA80,0;");
        assert_eq!(j.cuts().len(), 1);
        assert_eq!(
            j.travels(),
            &[Segment {
                from: mm(0., 0.),
                to: mm(2., 0.)
            }]
        );
    }

    #[test]
    fn negative_coordinates_in_bbox() {
        let j = job("PU-400,-80;PD400,80;");
        let b = j.bbox().unwrap();
        assert_eq!(
            (b.min_x, b.min_y, b.width(), b.height()),
            (-10., -2., 20., 4.)
        );
    }
}
