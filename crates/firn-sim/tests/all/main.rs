mod contact_lab;
mod controls;
mod crash;
mod grind;
mod pipe;
mod pushing;
mod sim;
mod skier;
mod sled;
mod solver_audit;
mod spray;
mod switch;
mod weather;

/// A skier whose skis may splay, so that bumps still press boots and shovels together
/// and what holds those apart has work to do.
fn splaying() -> firn_sim::skier::SkierTuning {
    firn_sim::skier::SkierTuning {
        parallel: [900.0, 25.0, 0.2, 300.0],
        ..Default::default()
    }
}
