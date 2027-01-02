//! Map measurements live outside the terrain builder. Changes to its
//! source invalidate saved mountain data and change the multiplayer world ID.
use crate::Mountain;

impl Mountain {
    /// Half width of a shaped floor at a distance down its centre line.
    /// An itinerary can follow several different floors without cutting one.
    pub fn floor_half_width(&self, index: usize, metres: f64) -> Option<f64> {
        let drop = self.drops.get(index)?;
        if let Some(entry) = &drop.entry
            && metres <= entry.profile[entry.profile.len() - 2].0
        {
            return Some(entry.width);
        }
        // Freefall's bank comes from generate/freefall.rs, outside Run.
        if self.id == crate::HOME && index == 17 && drop.name == "Freefall" {
            return Some(48.);
        }
        let run = drop.run.as_ref()?;
        // On Fall Line the race has its own wider floor. The graded
        // return to the chair only takes over below the finish nets.
        if let Some(c) = self.courses.iter().find(|c| c.plan.drop == index)
            && run.aprons.0 >= c.finish
            && metres <= c.finish + crate::course::RUNOUT
        {
            return Some(c.plan.half);
        }
        Some(run.floor(metres).0)
    }

    /// As above for graded branches, in the order of Mountain::connections.
    /// Park links cut directly into the terrain have only a trail mask.
    pub fn branch_half_width(&self, index: usize, metres: f64) -> Option<f64> {
        self.ways.get(index).map(|way| way.run.floor(metres).0)
    }
}
