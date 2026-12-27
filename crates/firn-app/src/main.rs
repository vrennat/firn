#[cfg(target_os = "macos")]
fn main() -> Result<(), String> {
    firn_app::run()
}
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
fn main() -> Result<(), String> {
    firn_app::trouble::told(firn_app::run)
}
#[cfg(target_arch = "wasm32")]
fn main() {}
