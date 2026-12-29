//! Exact ski marks for drawing.
//!
//! Tiles are 5 cm, which is right for physics but too coarse to show a carved
//! groove a few millimetres wide. Each time a ski presses a slice of snow it
//! also reports the slice at full precision. The renderer draws these into a
//! fine map near the camera. Nothing in the simulation reads them back.

use alloc::vec::Vec;

use glam::DVec3;
use serde::{Deserialize, Serialize};

/// Groomer rib spacing, m. Shared by drawing and sound.
pub const CORDUROY_SPACING: f64 = 0.025;

/// Marks kept when nobody collects them.
const MAX_MARKS: usize = 16_384;

/// One slice of ski base pressed into the snow. A slice covers `length` along
/// the ski and the full base width across it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SkiMark {
    /// Middle of the ski base, world.
    pub position: DVec3,
    /// Unit vectors in world space: along the ski, and across the base to the left.
    pub along: DVec3,
    pub across: DVec3,
    pub half_width: f32,
    pub length: f32,
    /// Depth of the left and right edges below the undisturbed surface, m.
    /// Negative when that edge is clear of the snow.
    pub depth: [f32; 2],
    /// Sideways slip, + left, m/s. Above about 0.5 the ski scrapes, not carves.
    pub slip: f32,
    /// Pressure on the base, Pa. High pressure polishes the groove.
    pub pressure: f32,
    /// How hard the snow is, 0 to 1 for ice. Only for drawing.
    pub hardness: f32,
    /// 0 for the left ski and 1 for the right one. From [`BODY`] on, a part of
    /// a fallen skier: the limbs in the order of `RagdollBone`, then the skis.
    pub ski: u8,
    /// Accumulated weather when this mark was printed. Replays keep it.
    #[serde(default)]
    pub weather: f32,
}

/// [`SkiMark::ski`] of the first part of a body. The numbers between it and the
/// skis are free for what the app draws itself. Such a mark has the speed of
/// the slide as `slip` and the same `depth` twice.
pub const BODY: u8 = 4;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Marks {
    list: Vec<SkiMark>,
}

impl Marks {
    pub fn push(&mut self, mark: SkiMark) {
        if self.list.len() < MAX_MARKS {
            self.list.push(mark);
        }
    }

    /// Number of pending slices. The renderer uses this to timestamp a
    /// tick's prints without draining the queue ahead of a draw.
    pub fn pending(&self) -> usize {
        self.list.len()
    }

    /// Marks since the last call, oldest first. The renderer calls this once a frame.
    pub fn drain(&mut self) -> Vec<SkiMark> {
        core::mem::take(&mut self.list)
    }
}
