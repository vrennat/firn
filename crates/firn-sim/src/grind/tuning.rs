//! Numbers a designer can change.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::math::fmax;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GrindTuning {
    /// Friction of a ski base on steel, plastic and wood.
    pub friction: [f64; 3],
    /// Times as much while the skier holds the slow-down button.
    pub scrub: f64,
    /// Push of the rail on a ski per metre it is pressed in, N/m, and damping,
    /// N·s/m.
    pub contact: [f64; 2],
    /// Sideways hold of a ski that lies across: per metre, N/m, per m/s, and at
    /// most, as a share of the load.
    pub groove: [f64; 3],

    /// The magnet looks this far ahead, s, this far to each side, m, and this
    /// far off the direction of the rail, degrees.
    pub reach: [f64; 3],
    /// Hardest sideways pull on snow and in the air, m/s².
    pub pull: [f64; 2],
    /// Stick that goes with a metre per second squared of it, on snow.
    pub steer: f64,
    /// Highest the skis may be over a rail for it to matter, m.
    pub above: f64,

    /// Half the distance between the feet: straight on a wide top, straight on
    /// a narrow one, and sideways, m.
    pub stance: [f64; 3],
    /// The last of them while the skis spin.
    pub close: f64,
    /// Seconds before skis in the air come straight over a narrow rail that the feet draw
    /// together for it.
    pub gather: f64,
    /// Share of the weight a foot with nothing under it may still take.
    pub lame: f64,
    /// How far a foot beside the top is lifted over the other, m.
    pub over: f64,
    /// The legs in the air over a rail: like `up`.
    pub reaching: [f64; 2],
    /// Half the width of a leg, m, and how hard it can hit a rail before the
    /// skier falls, m/s.
    pub shin: f64,
    pub trip: f64,
    /// What keeps legs out of the side of a rail: stiffness, 1/s², damping, 1/s,
    /// and the most it pushes, m/s².
    pub fend: [f64; 3],
    /// How soon the skier leans for a bend in the rail, s, and how far the knees
    /// come up to get over its start, m.
    pub foresight: f64,
    pub tuck: f64,
    /// How far the body stands ahead of its feet when they are across the rail,
    /// m, and how far the leading edge is lifted, rad.
    pub lead: f64,
    pub tilt: f64,
    /// Share of a turn across the rail taken by hips and chest, and how soon they are
    /// there, 1/s.
    pub follow: [f64; 2],
    pub opens: f64,
    /// Forward bend of hips and chest, rad.
    pub bend: [f64; 2],
    /// Share of that bend given up per rad of leaning back over the heels, where
    /// a bent body would leave the legs no length.
    pub erect: f64,
    /// Share of it given up in a quick spin.
    pub rises: f64,
    /// Share of the distance from body to skis that is kept while the skis are light. The
    /// rest goes to the lean for the bend. All of it lets a small lean grow from turn to
    /// turn until the skier tips over, none of it takes the skis off a bent rail.
    pub keeps: f64,
    /// Height of the body's centre over the ankles: on a rail, ready to land,
    /// and at most, m.
    pub height: [f64; 3],
    /// Turning the skis: how fast it closes, 1/s, how hard it starts and stops,
    /// rad/s², and at most, rad/s.
    pub swing: [f64; 3],
    /// Share of that for a stick that is only just over.
    pub gentle: f64,
    /// A turn held over the end comes down in line: from so far before it, rad, it goes at
    /// least and at most at this share of its pace. One held onto a narrow rail comes down
    /// across it, and is at least at the last share.
    pub rounds: [f64; 4],
    /// Least pace of a turn that was let go so late that it comes into line only with the
    /// snow, rad/s.
    pub trails: f64,
    /// Seconds before the end from which on the plan for it counts how fast the body goes up
    /// or down.
    pub foresees: f64,
    /// Stiffness and damping per kilogram: up, across and along the rail.
    pub up: [f64; 2],
    pub side: [f64; 2],
    pub fore: [f64; 2],
    /// Most load the legs give, in g.
    pub most_up: f64,
    /// Turning skis, hips and chest to where they belong: 1/s², 1/s.
    pub ski: [f64; 2],
    pub body: [f64; 2],
    /// Most torque the hidden hand adds to the skis, and to hips and chest, N·m.
    pub hand: [f64; 2],

    /// Stick that counts as pressed, and as let go.
    pub press: [f64; 2],
    /// Longest tap of the left stick, s. One that may only have steered has to be so far
    /// over on the rail, and for so long, s, to turn the skis on.
    pub hold: [f64; 3],
    /// That is one that is over since before the rail, or comes over within so long after
    /// the first touch, s.
    pub planned: f64,
    /// Upward speed of the body at the end of a pop, m/s, how long the push may last, s,
    /// the least speed it gives to the side, m/s, the least upward one for each metre it
    /// has to go there and 0.3 m more, 1/s, and the most to the side, m/s.
    pub pop: [f64; 5],
    /// The left stick picks the side of a pop if it is over for so long after the flick,
    /// s, and comes over at the latest so long after it.
    pub pick: [f64; 2],
    /// Rail that is left, over the way a pop goes: up to the first it goes straight on,
    /// from the second on all the way to the side.
    pub short: [f64; 2],
    /// Upward speed for getting down from a rail after a stop on it, m/s.
    pub stopped: f64,
    /// Upward speed for swinging past straight on a narrow rail, m/s.
    pub skip: f64,
    /// Longest push of the legs for that, s.
    pub tucks: f64,
    /// Seconds with weight on the rail before that, so that the legs are bent, and how
    /// high the feet are lifted for it, m.
    pub settle: f64,
    pub lifted: f64,
    /// A rail that bends toward that side comes after the skier. Seconds of it
    /// that a hop makes up for.
    pub inside: f64,
    /// Seconds for which a pop asked for in the air is still done after touching
    /// down.
    pub memory: f64,
    /// Seconds after the end of a rail in which a pop still counts, and the
    /// upward speed for one that the end cut short, m/s.
    pub late: [f64; 2],
    /// Seconds before the end at which the skis start to come straight again.
    pub unwind: f64,
    /// A body leaning further than this off the rail has lost it, rad.
    pub lost: f64,
    /// Time over which the rail stance takes over from skiing, and gives way to
    /// it, s.
    pub blend: [f64; 2],
}

impl GrindTuning {
    /// The way ahead of a skier who goes at `v` on or beside a rail, not normalized. One who
    /// has almost stopped has none, or one across the rail, and still looks `along` it. So it
    /// counts at least as much along the rail as the fastest pop to the side.
    pub(super) fn way(&self, v: DVec3, along: DVec3) -> DVec3 {
        v + along * fmax(self.pop[4] - v.dot(along), 0.0)
    }
}

impl Default for GrindTuning {
    fn default() -> Self {
        Self {
            friction: [0.035, 0.05, 0.06],
            scrub: 4.0,
            contact: [3.0e5, 1800.0],
            groove: [1.2e4, 500.0, 1.1],
            reach: [1.4, 1.2, 24.0],
            pull: [3.0, 9.0],
            steer: 0.06,
            above: 1.6,
            stance: [0.16, 0.08, 0.23],
            close: 0.16,
            gather: 0.09,
            lame: 0.2,
            over: 0.08,
            reaching: [320.0, 34.0],
            shin: 0.08,
            trip: 6.0,
            fend: [90.0, 30.0, 80.0],
            foresight: 0.12,
            tuck: 0.25,
            lead: 0.0,
            tilt: 0.05,
            follow: [0.6, 0.35],
            opens: 9.0,
            bend: [0.35, 0.75],
            erect: 1.7,
            rises: 0.6,
            keeps: 0.5,
            height: [0.86, 0.98, 1.10],
            swing: [14.0, 90.0, 8.0],
            gentle: 0.5,
            rounds: [7.0, 0.65, 1.25, 0.45],
            trails: 2.0,
            foresees: 0.2,
            up: [130.0, 22.0],
            side: [60.0, 15.0],
            fore: [70.0, 15.0],
            most_up: 3.6,
            ski: [620.0, 48.0],
            body: [190.0, 26.0],
            hand: [260.0, 600.0],
            press: [0.35, 0.2],
            hold: [0.2, 0.6, 0.45],
            planned: 0.15,
            pop: [3.0, 0.25, 1.5, 3.5, 3.2],
            pick: [0.05, 0.12],
            short: [0.35, 0.6],
            stopped: 1.6,
            skip: 1.6,
            tucks: 0.09,
            settle: 0.05,
            lifted: 0.12,
            inside: 0.35,
            memory: 0.2,
            late: [0.08, 2.2],
            unwind: 0.16,
            lost: 0.75,
            blend: [0.10, 0.10],
        }
    }
}
