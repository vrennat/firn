//! The line of a tidy skier, sprayed on the snow in the blue of race pistes.

use super::Course;
use firn_sim::math::{fmin, sqrt};
use glam::DVec2;

/// Dye along the line of a tidy skier, `WIDE` metres to each side of it.
const WIDE: f64 = 0.17;

/// Calls `spray` with places along the line of a course that are to be dyed, a
/// hand's width apart, and with the distance from there to the edge of the dye.
pub(crate) fn line(course: &Course, spray: &mut dyn FnMut(DVec2, f64)) {
    let steps = ((course.finish - course.start) / 0.1) as usize;
    for i in 0..steps {
        let s = course.start + i as f64 * 0.1;
        // Sprayed in long strokes with gaps, as from a pack on the back.
        let stroke = (s / 7.0).fract();
        let thin = fmin(stroke, 0.86 - stroke) * 7.0;
        if thin > 0.0 {
            let (x, z) = course.way.at(s, course.line.at(s).0);
            spray(DVec2::new(x, z), WIDE * fmin(sqrt(thin), 1.0));
        }
    }
}
