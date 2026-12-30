//! Non-blocking mountain loader, per-mountain disk cache, and background
//! or frame-stepped weather snowpack baking so world loading never freezes the
//! window or browser tab (SPEC sections 11.2 and Stage 12).

use crate::groundwork::Groundwork;
use firn_sim::{snow::SnowTuning, weather::WeatherPreset};
use firn_world::{Mountain, World};
use std::sync::{Arc, Mutex};

/// A mountain and what is needed to draw it, if that is worked out already.
pub struct Loaded {
    pub world: World,
    pub groundwork: Option<Box<Groundwork>>,
}

/// How a mountain will be seen when it is there. A browser looks when it draws it.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(target_arch = "wasm32", expect(dead_code))]
pub struct Outlook {
    /// The sun of the hour, before a place turns it to its slopes.
    pub sun: [f32; 3],
    pub drop: usize,
    pub pin: Option<(f64, f64)>,
}

/// Works out what the first frames need while the loading screen is still up. In a
/// browser that would stop the screen as well.
#[cfg(not(target_arch = "wasm32"))]
fn prepared(world: World, outlook: Outlook) -> Result<Box<Loaded>, String> {
    use crate::{camera::Camera, clip, render, ride};
    use firn_sim::terrain::Terrain;
    use glam::{DVec2, DVec3};
    let hill = ride::Hill::Mountain(Arc::new(world));
    let world = hill.world().ok_or("no mountain")?;
    let starts = (0..world.drop_points().len()).map(|i| ride::drop_spawn(world, i));
    let starts: Vec<_> = starts
        .map(|s| s.map(|s| DVec2::new(s.x, s.z)))
        .collect::<Result<_, _>>()?;
    let mut places = vec![];
    if let Some(at) = starts.get(outlook.drop).or(starts.first()) {
        let skier = DVec3::new(at.x, world.height(at.x, at.y), at.y);
        let view = Camera::default().overview_view(world, outlook.drop, DVec2::ZERO, 0.);
        places.push(clip::middle(view, skier));
    }
    places.extend(starts);
    places.extend(outlook.pin.map(DVec2::from));
    let sun = render::sun_over(outlook.sun, Some(world));
    let groundwork = Some(Groundwork::new(&hill, sun, &places).into());
    let ride::Hill::Mountain(world) = hill else {
        return Err("no mountain".into());
    };
    Ok(Box::new(Loaded {
        world: Arc::into_inner(world).ok_or("mountain still in use")?,
        groundwork,
    }))
}

#[derive(Clone, Debug)]
pub struct LoadProgress {
    pub fraction: f32,
    pub stage: String,
}

impl Default for LoadProgress {
    fn default() -> Self {
        Self {
            fraction: 0.0,
            stage: "Preparing mountain...".into(),
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[derive(Default)]
struct WebWorldInbox {
    bytes: Option<Vec<u8>>,
    download_fraction: f32,
    download_stage: Option<String>,
    download_error: Option<String>,
}

#[cfg(target_arch = "wasm32")]
std::thread_local! {
    static WEB_WORLD_INBOX: std::cell::RefCell<WebWorldInbox> =
        std::cell::RefCell::new(WebWorldInbox::default());
}

/// Supplies the built world that was asked for, downloaded by the browser Web Worker.
/// The browser build never generates a mountain client-side.
#[cfg(target_arch = "wasm32")]
pub fn provide_world_bytes(bytes: Vec<u8>) {
    WEB_WORLD_INBOX.with(|cell| {
        let mut inbox = cell.borrow_mut();
        inbox.bytes = Some(bytes);
        inbox.download_fraction = 1.0;
        inbox.download_stage = Some("Mountain asset received".into());
        inbox.download_error = None;
    });
}

/// Updates download/decompression progress reported by the browser Web Worker.
#[cfg(target_arch = "wasm32")]
pub fn set_download_progress(fraction: f32, stage: String) {
    WEB_WORLD_INBOX.with(|cell| {
        let mut inbox = cell.borrow_mut();
        inbox.download_fraction = fraction.clamp(0.0, 1.0);
        inbox.download_stage = Some(stage);
    });
}

/// Reports a fatal asset fetch error from the browser Web Worker.
#[cfg(target_arch = "wasm32")]
pub fn set_download_error(err: String) {
    WEB_WORLD_INBOX.with(|cell| {
        cell.borrow_mut().download_error = Some(err);
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unexpected panic".to_string()
    }
}

/// Asynchronous world loader / weather applier.
///
/// - Native: runs on a background OS thread.
/// - `wasm32`: asks the page for the built world of that one place, which it fetches
///   & decompresses in a Web Worker, then advances `WorldDecode` and `WeatherBake` in small ~8 ms
///   time-sliced steps across animation frames so the tab stays responsive.
pub struct WorldLoader {
    progress: Arc<Mutex<LoadProgress>>,
    #[cfg(not(target_arch = "wasm32"))]
    handle: Option<std::thread::JoinHandle<Result<Box<Loaded>, String>>>,
    #[cfg(target_arch = "wasm32")]
    pending: Option<WasmJob>,
}

#[cfg(target_arch = "wasm32")]
enum WasmJob {
    WaitingForBytes {
        place: Arc<Mountain>,
        preset: WeatherPreset,
        snow_tune: SnowTuning,
    },
    Decoding {
        decoder: Box<firn_world::WorldDecode>,
        preset: WeatherPreset,
        snow_tune: SnowTuning,
    },
    Baking {
        baker: Box<firn_world::WeatherBake>,
        preset_name: String,
        base_fraction: f32,
    },
}

impl Default for WorldLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldLoader {
    pub fn new() -> Self {
        Self {
            progress: Arc::new(Mutex::new(LoadProgress::default())),
            #[cfg(not(target_arch = "wasm32"))]
            handle: None,
            #[cfg(target_arch = "wasm32")]
            pending: None,
        }
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn spawn_for_test(
        &mut self,
        job: impl FnOnce() -> Result<World, String> + Send + 'static,
    ) {
        let bare = |world| {
            Box::new(Loaded {
                world,
                groundwork: None,
            })
        };
        self.handle = Some(std::thread::spawn(move || job().map(bare)));
    }

    pub fn progress(&self) -> LoadProgress {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    fn set_progress(slot: &Arc<Mutex<LoadProgress>>, fraction: f32, stage: impl Into<String>) {
        if let Ok(mut p) = slot.lock() {
            p.fraction = fraction.clamp(0.0, 1.0);
            p.stage = stage.into();
        }
    }

    /// Starts loading `place` from its cache (native) or consuming the Web Worker's
    /// pre-built world (`wasm32`) and baking `preset` without blocking the UI.
    pub fn start_initial_load(
        &mut self,
        place: Arc<Mountain>,
        preset: WeatherPreset,
        snow_tune: SnowTuning,
        outlook: Outlook,
    ) {
        Self::set_progress(&self.progress, 0.05, format!("Loading {}...", place.name));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let progress = Arc::clone(&self.progress);
            self.handle = Some(std::thread::spawn(move || {
                let world = load_or_build_with_progress(&progress, &place, &preset, &snow_tune)?;
                let loaded = prepared(world, outlook)?;
                Self::set_progress(&progress, 1.0, "Mountain ready");
                Ok(loaded)
            }));
        }
        #[cfg(target_arch = "wasm32")]
        {
            _ = outlook;
            // Whatever came for another place is of no use now.
            WEB_WORLD_INBOX.with(|cell| cell.take());
            crate::web_runtime::load_world(&place.web_file());
            self.pending = Some(WasmJob::WaitingForBytes {
                place,
                preset,
                snow_tune,
            });
        }
    }

    /// Re-bakes weather conditions onto an existing [`World`] off the UI thread
    /// (native) or in ~8 ms frame slices (`wasm32`).
    pub fn start_weather_bake(
        &mut self,
        world: World,
        preset: WeatherPreset,
        snow_tune: SnowTuning,
        outlook: Outlook,
    ) {
        let label = format!("Building {} snowpack...", preset.name);
        Self::set_progress(&self.progress, 0.12, label);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let progress = Arc::clone(&self.progress);
            self.handle = Some(std::thread::spawn(move || {
                let mut world = world;
                world.apply_conditions(&preset, &snow_tune);
                let loaded = prepared(world, outlook)?;
                Self::set_progress(&progress, 1.0, "Snowpack ready");
                Ok(loaded)
            }));
        }
        #[cfg(target_arch = "wasm32")]
        {
            _ = outlook;
            let preset_name = preset.name.clone();
            let baker = Box::new(world.begin_conditions(preset, snow_tune));
            self.pending = Some(WasmJob::Baking {
                baker,
                preset_name,
                base_fraction: 0.12,
            });
        }
    }

    /// Polls for completion. Returns `Some(Ok(loaded))` or `Some(Err(msg))` when done.
    pub fn poll(&mut self) -> Option<Result<Loaded, String>> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.handle.as_ref()?.is_finished() {
                return None;
            }
            let handle = self.handle.take()?;
            match handle.join() {
                Ok(res) => Some(res.map(|loaded| *loaded)),
                Err(payload) => Some(Err(format!(
                    "Mountain loader crashed: {}",
                    panic_message(payload)
                ))),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            const FRAME_BUDGET_S: f64 = 0.008;
            let job = self.pending.take()?;
            match job {
                WasmJob::WaitingForBytes {
                    place,
                    preset,
                    snow_tune,
                } => {
                    let (bytes, dl_frac, dl_stage, dl_err) = WEB_WORLD_INBOX.with(|cell| {
                        let mut inbox = cell.borrow_mut();
                        (
                            inbox.bytes.take(),
                            inbox.download_fraction,
                            inbox.download_stage.clone(),
                            inbox.download_error.take(),
                        )
                    });
                    if let Some(err) = dl_err {
                        return Some(Err(err));
                    }
                    if let Some(raw) = bytes {
                        Self::set_progress(&self.progress, 0.35, "Unpacking mountain terrain...");
                        match World::begin_from_bytes(&place, &raw) {
                            Ok(decoder) => {
                                self.pending = Some(WasmJob::Decoding {
                                    decoder: Box::new(decoder),
                                    preset,
                                    snow_tune,
                                });
                                None
                            }
                            Err(e) => Some(Err(format!("{} cannot be read: {e}", place.name))),
                        }
                    } else {
                        let stage = dl_stage.unwrap_or_else(|| "Downloading mountain...".into());
                        Self::set_progress(&self.progress, 0.05 + dl_frac * 0.28, stage);
                        self.pending = Some(WasmJob::WaitingForBytes {
                            place,
                            preset,
                            snow_tune,
                        });
                        None
                    }
                }
                WasmJob::Decoding {
                    mut decoder,
                    preset,
                    snow_tune,
                } => {
                    if let Some(world) = decoder.step() {
                        let preset_name = preset.name.clone();
                        Self::set_progress(
                            &self.progress,
                            0.55,
                            format!("Simulating {preset_name} snowpack..."),
                        );
                        let baker = Box::new(world.begin_conditions(preset, snow_tune));
                        self.pending = Some(WasmJob::Baking {
                            baker,
                            preset_name,
                            base_fraction: 0.55,
                        });
                    } else {
                        let frac = 0.35 + decoder.progress() * 0.18;
                        Self::set_progress(
                            &self.progress,
                            frac,
                            "Building terrain & forest maps...",
                        );
                        self.pending = Some(WasmJob::Decoding {
                            decoder,
                            preset,
                            snow_tune,
                        });
                    }
                    None
                }
                WasmJob::Baking {
                    mut baker,
                    preset_name,
                    base_fraction,
                } => {
                    let start = crate::shell::now();
                    let mut done = false;
                    while !done {
                        done = baker.step(4);
                        if crate::shell::now() - start >= FRAME_BUDGET_S {
                            break;
                        }
                    }
                    if done {
                        Self::set_progress(&self.progress, 0.96, "Finalizing snowpack...");
                        let world = baker.finish();
                        Self::set_progress(&self.progress, 1.0, "Mountain ready");
                        let groundwork = None;
                        Some(Ok(Loaded { world, groundwork }))
                    } else {
                        let p = baker.progress();
                        let frac = base_fraction + p * (0.95 - base_fraction);
                        Self::set_progress(
                            &self.progress,
                            frac,
                            format!("Simulating {} snowpack ({:.0}%)...", preset_name, p * 100.0),
                        );
                        self.pending = Some(WasmJob::Baking {
                            baker,
                            preset_name,
                            base_fraction,
                        });
                        None
                    }
                }
            }
        }
    }
}

/// Loads or builds `place` and lays snow, for scenarios, captures and tests.
#[cfg(not(target_arch = "wasm32"))]
pub fn load_or_build(
    place: &Arc<Mountain>,
    preset: &WeatherPreset,
    snow_tune: &SnowTuning,
) -> Result<World, String> {
    let progress = Arc::new(Mutex::new(LoadProgress::default()));
    load_or_build_with_progress(&progress, place, preset, snow_tune)
}

/// Where built worlds are kept, one file for each place.
#[cfg(not(target_arch = "wasm32"))]
fn cache_dir() -> std::path::PathBuf {
    // Finder can launch a bundle with / as the current directory.
    #[cfg(target_os = "macos")]
    if let Ok(exe) = std::env::current_exe()
        && exe
            .parent()
            .is_some_and(|dir| dir.ends_with("Contents/MacOS"))
        && let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty())
    {
        return std::path::PathBuf::from(home).join("Library/Caches/local.firn.ski");
    }
    // A desktop starts a program wherever it likes too. Only a packaged one knows its commit.
    #[cfg(not(target_os = "macos"))]
    if option_env!("FIRN_COMMIT").is_some() {
        let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        let user = |name| set(name).map(std::path::PathBuf::from);
        let dir = if cfg!(windows) {
            user("LOCALAPPDATA").map(|dir| dir.join("Firn/cache"))
        } else {
            (user("XDG_CACHE_HOME").or_else(|| Some(user("HOME")?.join(".cache"))))
                .map(|dir| dir.join("firn"))
        };
        if let Some(dir) = dir {
            return dir;
        }
    }
    "cache".into()
}

/// The bare ground of `place`: the saved one if it was made from the same files by
/// the same builder, or else a new one that takes its place on disk.
#[cfg(not(target_arch = "wasm32"))]
fn ground(
    dir: &std::path::Path,
    place: &Arc<Mountain>,
    tell: &dyn Fn(f32, &str),
) -> Result<World, String> {
    // One-off seeds must not fill the disk with a large cache per trip.
    if place.id.starts_with("expedition-") {
        return World::build_telling(place, &|done| tell(done, "Raising the ridge..."));
    }
    let cache = if place.id == firn_world::HOME && place.size == 3328 {
        dir.join("alderhorn-3328.bin")
    } else {
        dir.join(format!("{}.bin", place.id))
    };
    if let Ok(bytes) = std::fs::read(&cache) {
        match World::from_bytes(place, &bytes) {
            Ok(world) => return Ok(world),
            Err(e) => log::info!("building {} again: {e}", place.id),
        }
    }
    let world = World::build_telling(place, &|done| {
        tell(
            done,
            &format!("Raising {} for the first time...", place.name),
        );
    })?;
    if let Err(e) = write_cache_atomic(&cache, &world.to_bytes()) {
        log::warn!("failed to save {}: {e}", cache.display());
    }
    Ok(world)
}

#[cfg(not(target_arch = "wasm32"))]
fn load_or_build_with_progress(
    progress: &Arc<Mutex<LoadProgress>>,
    place: &Arc<Mountain>,
    preset: &WeatherPreset,
    snow_tune: &SnowTuning,
) -> Result<World, String> {
    let mut world = ground(&cache_dir(), place, &|done, stage| {
        WorldLoader::set_progress(progress, 0.05 + 0.65 * done, stage);
    })?;

    WorldLoader::set_progress(
        progress,
        0.75,
        format!("Simulating {} snowpack...", preset.name),
    );
    world.apply_conditions(preset, snow_tune);
    WorldLoader::set_progress(progress, 0.92, "Lighting the slopes...");
    Ok(world)
}

#[cfg(not(target_arch = "wasm32"))]
fn write_cache_atomic(target: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    if let Some(dir) = target.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // Each writer owns its staging file until rename so concurrent processes
    // never share a temp path or truncate one another's cache write.
    let (tmp, mut file) = loop {
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = target.with_extension(format!("{}.{}.tmp", std::process::id(), seq));
        match std::fs::File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    result
        .and_then(|_| std::fs::rename(&tmp, target))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod tests {
    use super::*;

    /// A small place that is not part of the game.
    pub fn dummy(name: &str, note: &str) -> Arc<Mountain> {
        let text = format!(
            "(name: \"{name}\", about: \"{note}\", kind: Park, size: 320, heights: (900, 1000), \
             seed: 1, trees: (full: 100, none: 200), ground: Stored((rain: 0, slides: 0)), \
             drops: [(name: \"Top\", note: \"Down\", at: (160, 40), line: [(160, 280)])])"
        );
        let slope = (0..41 * 41u32).map(|k| (65_535 - k / 41 * 1_600) as u16);
        let heights: Vec<u8> = slope.flat_map(u16::to_le_bytes).collect();
        Arc::new(Mountain::parse("dummy", &text, &heights).unwrap())
    }

    #[test]
    fn a_saved_world_is_replaced_when_the_place_changes() {
        let dir = std::env::temp_dir().join(format!("firn-worlds-{}", std::process::id()));
        let file = dir.join("dummy.bin");
        let built = std::cell::Cell::new(false);
        let load = |place: &Arc<Mountain>| {
            built.set(false);
            let world = ground(&dir, place, &|_, _| built.set(true)).unwrap();
            assert_eq!(world.mountain().about, place.about);
            assert!(firn_world::is_current(
                place,
                &std::fs::read(&file).unwrap()
            ));
            built.get()
        };
        let place = dummy("Dummy", "one");
        assert!(load(&place), "nothing was saved yet");
        assert!(!load(&place), "the saved world is good");
        let changed = dummy("Dummy", "two");
        assert!(load(&changed), "made from an older file");
        assert!(!load(&changed));
        // Cut short, as by a full disk.
        let bytes = std::fs::read(&file).unwrap();
        std::fs::write(&file, &bytes[..bytes.len() / 2]).unwrap();
        assert!(load(&changed));
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn atomic_cache_write_uses_unique_temp_and_handles_concurrent_writers() {
        let dir = std::path::PathBuf::from(format!("loader-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("world.bin");
        let legacy_tmp = target.with_extension("bin.tmp");
        std::fs::write(&legacy_tmp, b"other-process-in-progress").unwrap();

        let a = b"mountain-payload-AAAA".to_vec();
        let b = b"mountain-payload-BBBB".to_vec();
        let t1 = target.clone();
        let a1 = a.clone();
        let h1 = std::thread::spawn(move || {
            for _ in 0..8 {
                write_cache_atomic(&t1, &a1).unwrap();
            }
        });
        let t2 = target.clone();
        let b1 = b.clone();
        let h2 = std::thread::spawn(move || {
            for _ in 0..8 {
                write_cache_atomic(&t2, &b1).unwrap();
            }
        });
        h1.join().unwrap();
        h2.join().unwrap();

        let saved = std::fs::read(&target).unwrap();
        assert!(saved == a || saved == b, "final cache bytes must be intact");
        assert_eq!(
            std::fs::read(&legacy_tmp).unwrap(),
            b"other-process-in-progress",
            "must not overwrite another writer's shared .tmp file"
        );
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp") && n != "world.bin.tmp")
            .collect();
        assert!(
            leftovers.is_empty(),
            "leftover staging files: {leftovers:?}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
