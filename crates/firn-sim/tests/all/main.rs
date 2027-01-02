mod contact_lab;
mod controls;
mod crash;
mod equipment;
mod grind;
mod heap;
mod pipe;
mod pushing;
mod sim;
mod skier;
mod sled;
mod solver_audit;
mod spray;
mod switch;
mod water;
mod weather;

/// Count calls independently of the simulation. A broken step can stop its clock too.
#[track_caller]
fn ski_until(ticks: usize, goal: &str, mut step: impl FnMut() -> bool) {
    for _ in 0..ticks {
        if step() {
            return;
        }
    }
    panic!("still waiting for {goal} after {ticks} steps");
}

/// The usual gains, or those of a skier whose skis may splay, so that bumps still press
/// boots and shovels together and what holds those apart has work to do.
fn gains(splaying: bool) -> firn_sim::skier::SkierTuning {
    let mut gains = firn_sim::skier::SkierTuning::default();
    if splaying {
        gains.parallel = [900.0, 25.0, 0.2, 300.0];
    }
    gains
}
