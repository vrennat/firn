//! Parts below and beyond the sliding surface, shared by the mesh and a fall.
use super::{Frame, Rail, Style};
use crate::math::{PI, ceil, cos, sin};
use alloc::vec::Vec;
use glam::DVec3;

impl Rail {
    /// Bent ends of a steel bar, from the top surface down into the snow.
    pub fn hooks(&self) -> [[Frame; 8]; 2] {
        [(0., -1.), (self.length(), 1.)].map(|(s, sign)| {
            let end = self.at(s);
            let ahead = end.along * sign;
            core::array::from_fn(|i| {
                let angle = i.min(6) as f64 * PI / 12.;
                let up = end.up * cos(angle) + ahead * sin(angle);
                let along = ahead * cos(angle) - end.up * sin(angle);
                let p = end.p + (up - end.up) * 0.28;
                Frame {
                    p: if i == 7 { p + along * 1.6 } else { p },
                    along,
                    up,
                    left: end.left * sign,
                    bend: DVec3::ZERO,
                }
            })
        })
    }

    /// Centre line and cross section of every support, in metres.
    pub fn supports(&self, mut bar: impl FnMut(DVec3, DVec3, f64, f64)) {
        let half = self.half();
        for &(s, foot) in &self.posts {
            let f = self.at(s);
            match self.plan.style {
                Style::Wall => return,
                Style::Log => {
                    if s != self.posts[0].0 && s != self.posts[self.posts.len() - 1].0 {
                        continue;
                    }
                    for out in [-1., 1.] {
                        let high = f.p + f.left * (out * half * 1.25) - f.up * 0.12;
                        let low = foot - f.left * (out * 0.22) - DVec3::Y * 0.5;
                        bar(low, high, 0.10, 0.10);
                    }
                }
                Style::Table => {
                    let away = self.seat_offset();
                    let beam = |x, y| f.p + f.left * x + f.up * y;
                    let level = -self.seat_height() - 0.09;
                    bar(beam(-away, level), beam(away, level), 0.09, 0.05);
                    for out in [-1., 1.] {
                        let low = foot + f.left * (out * away * 0.8) - DVec3::Y * 0.4;
                        bar(low, beam(out * half * 0.5, -0.05), 0.09, 0.05);
                    }
                }
                Style::Box | Style::Tube | Style::Square => {
                    let deck = self.plan.style == Style::Box;
                    let top = if deck { 0.12 } else { half * 1.2 };
                    let head = f.p - f.up * top;
                    let tall = head.y - foot.y;
                    if tall < 0.03 {
                        continue;
                    }
                    let mut leg = |at: DVec3| bar(at, at.with_y(foot.y - 0.5), 0.055, 0.055);
                    if deck {
                        for side in [-1., 1.] {
                            leg(head + f.left * (side * half * 0.8));
                        }
                    } else {
                        leg(head);
                        if tall > 0.22 {
                            for out in [-1., 1.] {
                                let low =
                                    foot + f.left * (out * (0.16 + 0.42 * tall)) - DVec3::Y * 0.12;
                                bar(head - DVec3::Y * 0.3 * tall, low, 0.035, 0.035);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Width and thickness of each plank seat, in metres.
    pub const SEAT_WIDTH: f64 = 0.26;
    pub const SEAT_THICKNESS: f64 = 0.05;

    /// Distance from the centre of the table to the middle of either seat.
    pub fn seat_offset(&self) -> f64 {
        self.half() + 0.30
    }

    /// Top of a bench below the table.
    pub fn seat_height(&self) -> f64 {
        0.34 * self.plan.height / 0.72
    }

    /// Cache capsules once, outside the body and substep loops. Broad decks
    /// still use the closest point across the top in Rail::near.
    pub(super) fn structure(&self) -> Vec<([DVec3; 2], f64)> {
        let mut bars = Vec::new();
        self.supports(|a, b, w, d| bars.push(([a, b], 0.5 * w.max(d))));
        let radius = self.half();
        let centre = |f: Frame| f.p - f.up * radius;
        if matches!(self.plan.style, Style::Tube | Style::Square) {
            for hook in self.hooks() {
                for pair in hook.windows(2) {
                    bars.push(([centre(pair[0]), centre(pair[1])], radius));
                }
            }
        }
        if self.has_beam() {
            let n = ceil(self.length() / 0.25) as usize;
            let mut a = centre(self.at(0.));
            for i in 1..=n {
                let b = centre(self.at(self.length() * i as f64 / n as f64));
                bars.push(([a, b], radius));
                a = b;
            }
        }
        bars
    }

    pub(crate) fn has_beam(&self) -> bool {
        matches!(self.plan.style, Style::Tube | Style::Square | Style::Log)
    }
}
