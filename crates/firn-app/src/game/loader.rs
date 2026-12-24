//! Non-blocking mountain loader, disk cache (`cache/world.bin`), and background
//! weather snowpack baking so world generation never freezes the window.

use firn_sim::{snow::SnowTuning, weather::WeatherPreset};
use firn_world::World;
use std::sync::{Arc, Mutex};

const CACHE_PATH: &str = "cache/world.bin";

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

enum JobOutcome {
    Running,
    Done(Result<World, String>),
}

/// Asynchronous world generator / cache loader / weather applier.
pub struct WorldLoader {
    progress: Arc<Mutex<LoadProgress>>,
    #[cfg(not(target_arch = "wasm32"))]
    outcome: Option<Arc<Mutex<JobOutcome>>>,
    #[cfg(target_arch = "wasm32")]
    pending: Option<WasmJob>,
}

#[cfg(target_arch = "wasm32")]
enum WasmJob {
    Generate {
        preset: WeatherPreset,
        snow_tune: SnowTuning,
        frames_waited: u8,
    },
    ApplyWeather {
        world: Box<World>,
        preset: WeatherPreset,
        snow_tune: SnowTuning,
        frames_waited: u8,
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
            outcome: None,
            #[cfg(target_arch = "wasm32")]
            pending: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.outcome.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.pending.is_some()
        }
    }

    pub fn progress(&self) -> LoadProgress {
        self.progress
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default()
    }

    fn set_progress(slot: &Arc<Mutex<LoadProgress>>, fraction: f32, stage: impl Into<String>) {
        if let Ok(mut p) = slot.lock() {
            p.fraction = fraction.clamp(0.0, 1.0);
            p.stage = stage.into();
        }
    }

    /// Starts loading `cache/world.bin` (or generating + caching the mountain)
    /// and baking `preset` without blocking the UI thread.
    pub fn start_initial_load(&mut self, preset: WeatherPreset, snow_tune: SnowTuning) {
        Self::set_progress(&self.progress, 0.08, "Checking mountain cache...");
        #[cfg(not(target_arch = "wasm32"))]
        {
            let progress = Arc::clone(&self.progress);
            let outcome = Arc::new(Mutex::new(JobOutcome::Running));
            let out_clone = Arc::clone(&outcome);
            self.outcome = Some(outcome);
            std::thread::spawn(move || {
                let result = load_or_generate_with_progress(&progress, &preset, &snow_tune);
                if let Ok(mut guard) = out_clone.lock() {
                    *guard = JobOutcome::Done(result);
                }
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.pending = Some(WasmJob::Generate {
                preset,
                snow_tune,
                frames_waited: 0,
            });
        }
    }

    /// Re-bakes weather conditions onto an existing [`World`] off the UI thread.
    pub fn start_weather_bake(
        &mut self,
        world: World,
        preset: WeatherPreset,
        snow_tune: SnowTuning,
    ) {
        let label = format!("Building {} snowpack...", preset.name);
        Self::set_progress(&self.progress, 0.20, label);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let progress = Arc::clone(&self.progress);
            let outcome = Arc::new(Mutex::new(JobOutcome::Running));
            let out_clone = Arc::clone(&outcome);
            self.outcome = Some(outcome);
            std::thread::spawn(move || {
                let mut world = world;
                world.apply_conditions(&preset, &snow_tune);
                Self::set_progress(&progress, 1.0, "Snowpack ready");
                if let Ok(mut guard) = out_clone.lock() {
                    *guard = JobOutcome::Done(Ok(world));
                }
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.pending = Some(WasmJob::ApplyWeather {
                world: Box::new(world),
                preset,
                snow_tune,
                frames_waited: 0,
            });
        }
    }

    /// Polls for completion. Returns `Some(Ok(world))` or `Some(Err(msg))` when done.
    pub fn poll(&mut self) -> Option<Result<World, String>> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let handle = self.outcome.as_ref()?;
            let mut guard = handle.lock().ok()?;
            match std::mem::replace(&mut *guard, JobOutcome::Running) {
                JobOutcome::Running => None,
                JobOutcome::Done(res) => {
                    drop(guard);
                    self.outcome = None;
                    Some(res)
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            // Yield two frames so the progress screen draws before synchronous wasm work.
            let ready = match self.pending.as_mut()? {
                WasmJob::Generate { frames_waited, .. }
                | WasmJob::ApplyWeather { frames_waited, .. } => {
                    *frames_waited += 1;
                    *frames_waited >= 2
                }
            };
            if !ready {
                return None;
            }
            match self.pending.take()? {
                WasmJob::Generate {
                    preset, snow_tune, ..
                } => {
                    Self::set_progress(&self.progress, 0.55, "Generating mountain...");
                    let mut world = match World::generate(firn_world::DEFAULT_SEED) {
                        Ok(w) => w,
                        Err(e) => return Some(Err(e)),
                    };
                    Self::set_progress(&self.progress, 0.85, "Building snowpack...");
                    world.apply_conditions(&preset, &snow_tune);
                    Self::set_progress(&self.progress, 1.0, "Ready");
                    Some(Ok(world))
                }
                WasmJob::ApplyWeather {
                    mut world,
                    preset,
                    snow_tune,
                    ..
                } => {
                    world.apply_conditions(&preset, &snow_tune);
                    Self::set_progress(&self.progress, 1.0, "Ready");
                    Some(Ok(*world))
                }
            }
        }
    }
}

/// Synchronous load/generate + cache + weather apply used by headless scenarios.
pub fn load_or_generate_sync(
    preset: &WeatherPreset,
    snow_tune: &SnowTuning,
) -> Result<World, String> {
    let progress = Arc::new(Mutex::new(LoadProgress::default()));
    load_or_generate_with_progress(&progress, preset, snow_tune)
}

fn load_or_generate_with_progress(
    progress: &Arc<Mutex<LoadProgress>>,
    preset: &WeatherPreset,
    snow_tune: &SnowTuning,
) -> Result<World, String> {
    #[cfg(not(target_arch = "wasm32"))]
    let cached = std::fs::read(CACHE_PATH)
        .ok()
        .and_then(|bytes| World::from_bytes(&bytes).ok());
    #[cfg(target_arch = "wasm32")]
    let cached = None::<World>;

    let mut world = match cached {
        Some(w) => {
            WorldLoader::set_progress(progress, 0.60, "Loaded cached mountain");
            w
        }
        None => {
            WorldLoader::set_progress(progress, 0.25, "Generating 3.2 km mountain...");
            let w = World::generate(firn_world::DEFAULT_SEED)?;
            #[cfg(not(target_arch = "wasm32"))]
            {
                WorldLoader::set_progress(progress, 0.55, "Caching mountain to disk...");
                let _ = std::fs::create_dir_all("cache");
                let tmp = format!("{CACHE_PATH}.tmp");
                if std::fs::write(&tmp, w.to_bytes()).is_ok() {
                    let _ = std::fs::rename(&tmp, CACHE_PATH);
                }
            }
            w
        }
    };

    WorldLoader::set_progress(
        progress,
        0.75,
        format!("Simulating {} snowpack...", preset.name),
    );
    world.apply_conditions(preset, snow_tune);
    WorldLoader::set_progress(progress, 1.0, "Mountain ready");
    Ok(world)
}
