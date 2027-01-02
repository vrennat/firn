//! Run-clock departures. A cabin unloads a party, its riders cross the
//! apron and set off at different times. Looking at another part of the
//! piste only changes which of those riders we need to draw.
use firn_world::World;
use glam::{DVec2, Vec3Swizzles};

// Each uphill cabin carries four riders. The pairs face each other
// across the aisle. Jackets repeat, departure times do not.
pub(crate) const PARTIES: [[usize; 4]; 2] = [[9, 3, 7, 6], [4, 1, 2, 8]];
const DELAYS: [[f64; 4]; 2] = [[1., 3., 5., 7.], [0.5, 2., 4., 6.]];

/// The party in a cabin of a lift, by the place of the lift on the mountain. Two lifts
/// do not bring up the same people at the same time.
pub(crate) fn aboard(lift: usize, cabin: usize) -> usize {
    (cabin + lift) % PARTIES.len()
}

pub(super) struct Laps {
    /// Place of the lift on the mountain.
    pub lift: usize,
    /// Run seconds between successive trips by one cabin.
    ascent: f64,
    /// Gate times for the parties from the uphill cabins, in cable order.
    gates: Vec<f64>,
    approach: f64,
}

#[derive(Clone, Copy)]
pub(super) struct Descent {
    pub start: f64,
    pub along: f64,
}

impl Laps {
    pub fn new(world: &World, gate: DVec2, finish: DVec2) -> Option<Self> {
        // Two lifts can serve a gate from opposite valleys. Prefer the
        // return from this run's finish. On a traverse, take the last
        // lift of the connection from the mid-mountain station.
        let (lift, rope, walk, _) = world
            .ropes()
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let walk = r.posts.last()?.xz().distance(gate);
                let back = r.posts.first()?.xz().distance(finish);
                (walk <= 105.).then_some((i, r, walk, back))
            })
            .min_by(|a, b| a.3.total_cmp(&b.3))?;
        let ride = rope.ascents().next()?;
        let ascent = ride.end - ride.start;
        // Cross the apron on skis at a walking pace. The cabin at the
        // bottom now left another party at the top one circuit earlier.
        let gates = rope.ascents().map(|ride| ride.start + walk / 2.).collect();
        Some(Self {
            lift,
            ascent,
            gates,
            approach: 0.,
        })
    }

    pub fn from_above(world: &World, gate: DVec2, finish: DVec2) -> Option<Self> {
        let m = world.mountain();
        for (i, start) in m.drops.iter().enumerate() {
            if DVec2::from(start.at) == gate
                || start.line.last().copied().map(DVec2::from) != Some(finish)
            {
                continue;
            }
            if let Some(metres) = m.route(i).position(|p| DVec2::from(p).distance(gate) < 8.)
                && let Some(mut laps) = Self::new(world, start.at.into(), finish)
            {
                laps.approach = metres as f64;
                return Some(laps);
            }
        }
        None
    }

    /// What the skier with this place in the timetable wears: the clothes of somebody
    /// who came up in that cabin.
    pub fn jacket(&self, look: usize) -> usize {
        let Some(party) = PARTIES.iter().position(|seats| seats.contains(&look)) else {
            return look;
        };
        let seats = PARTIES[party].len();
        let seat = PARTIES[party].iter().position(|&jacket| jacket == look);
        let seat = (seat.unwrap_or(0) + self.lift / PARTIES.len()) % seats;
        PARTIES[aboard(self.lift, party)][seat]
    }

    /// Riders leave the terrace a few seconds apart.
    pub fn passing(&self, look: usize, speed: f64, time: f64, at: f64) -> Option<Descent> {
        let party = PARTIES.iter().position(|seats| seats.contains(&look))?;
        let seat = PARTIES[party].iter().position(|&jacket| jacket == look)?;
        let wait = DELAYS[party][seat];
        // Pick the closest descent from the timetable, including one
        // that began before the player arrived. Never reposition it.
        let near = time - at / speed;
        self.gates
            .iter()
            .skip(party)
            .step_by(PARTIES.len())
            // With an odd number of cabins the same party can leave
            // on both sides of the seam. Skip its last trip if the next
            // would also be inside the 50 m behind + 146 m ahead window.
            .filter(|&&gate| {
                gate == self.gates[party]
                    || (self.ascent - (self.gates[party] - gate)) * speed >= 196.
            })
            .map(|gate| {
                let gate = gate + wait + self.approach / speed;
                let lap = ((near - gate) / self.ascent).round();
                let start = gate + lap * self.ascent;
                Descent {
                    start,
                    along: (time - start) * speed,
                }
            })
            .min_by(|a, b| (a.along - at).abs().total_cmp(&(b.along - at).abs()))
    }
}

#[test]
fn a_slow_rider_finishes_passing_before_the_next_trip() {
    let laps = Laps {
        lift: 0,
        ascent: 42.,
        gates: vec![0., -14., -28.],
        approach: 0.,
    };
    let look = PARTIES[0][0];
    // The two departures at 1 and 15 s are only 112 m apart at 8 m/s.
    // At 20 s both could be visible. Even a rider looking back sees
    // the earlier trip until it has left the entire window.
    let start = |at, speed| laps.passing(look, speed, 20., at).unwrap().start;
    assert_eq!(start(152., 8.), 1.);
    assert_eq!(start(152. + 97., 8.), 1.);
    assert_eq!(start(40., 8.), 1.);
    assert_eq!(start(100., 20.), 15.);
}
