//! What ended a run on its feet.

/// The first check that called the fall. Several can fail in one tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallCause {
    /// Another skier.
    Skier,
    /// Came down too hard.
    HardLanding,
    /// The skis went under in open water.
    Water,
    /// The skis dug into a heap of loose snow.
    Heap,
    /// The feet ran apart.
    Split,
    /// Twisted or bent too far as a rail let go.
    LostRail,
    /// Twisted or bent too far on touching down.
    Folded,
    /// A binding opened.
    Binding,
    /// The hips reached the snow.
    Hips,
    /// The head reached the snow.
    Head,
    /// Leaned too far over.
    Lean,
    /// Ran into the side of a rail.
    RailSide,
    /// A tree, a rock or a wall.
    Obstacle,
}
