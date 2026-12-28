//! macOS controller rumble backend using Apple's `GameController` and
//! `CoreHaptics` frameworks via `objc2`, `objc2-foundation`, and `block2`.
//!
//! It also sets the adaptive triggers of a DualSense.
//!
//! Each `unsafe` block documents the Objective-C contract it relies on.
//! Supports stereo left/right handle localities when available, falling back to
//! `GCHapticsLocalityDefault`, and recovers transparently after sleep, focus
//! loss, or controller hot-plug.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use block2::{Block, RcBlock};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{msg_send, sel};
use objc2_foundation::{NSArray, NSError, NSSet, NSString};

use super::mix::{HapticFrame, SideRumble};
use super::sink::HapticsSink;
use super::triggers::TriggerFeel;

#[link(name = "GameController", kind = "framework")]
unsafe extern "C" {
    static GCHapticsLocalityDefault: &'static NSString;
    static GCHapticsLocalityLeftHandle: &'static NSString;
    static GCHapticsLocalityRightHandle: &'static NSString;
}

#[link(name = "CoreHaptics", kind = "framework")]
unsafe extern "C" {
    static CHHapticEventTypeHapticContinuous: &'static NSString;
    static CHHapticEventParameterIDHapticIntensity: &'static NSString;
    static CHHapticEventParameterIDHapticSharpness: &'static NSString;
    static CHHapticDynamicParameterIDHapticIntensityControl: &'static NSString;
    static CHHapticDynamicParameterIDHapticSharpnessControl: &'static NSString;
}

const CH_HAPTIC_TIME_IMMEDIATE: f64 = 0.0;
const PARAM_EPS: f32 = 0.015;
const RETRY_BACKOFF: Duration = Duration::from_millis(400);

// The OS owns each pulse. Even if the game stalls or the async stop fails,
// the last command can only buzz for a fraction of a second.
const PULSE: Duration = Duration::from_millis(280);
const RENEW: Duration = Duration::from_millis(180);
fn needs_pulse(started: Option<Instant>, now: Instant) -> bool {
    started.is_none_or(|at| now.saturating_duration_since(at) >= RENEW)
}

/// One CoreHaptics engine + continuous dynamic-parameter player for a single locality.
struct HandleEngine {
    engine: Retained<AnyObject>,
    player: Option<Retained<AnyObject>>,
    needs_restart: Arc<AtomicBool>,
    running: bool,
    last_intensity: f32,
    last_sharpness: f32,
    last_retry: Option<Instant>,
    pulse_started: Option<Instant>,
    /// Kept alive while attached to `CHHapticEngine.stoppedHandler` / `resetHandler`.
    _stopped_block: RcBlock<dyn Fn(isize)>,
    _reset_block: RcBlock<dyn Fn()>,
}

impl HandleEngine {
    fn create(device_haptics: &AnyObject, locality: &NSString) -> Option<Self> {
        let engine: Option<Retained<AnyObject>> = {
            // SAFETY: `device_haptics` is a valid `GCDeviceHaptics` instance and `locality` is
            // a valid `GCHapticsLocality` (`NSString`). `createEngineWithLocality:` returns a
            // nullable retained/autoreleased `CHHapticEngine*`.
            unsafe { msg_send![device_haptics, createEngineWithLocality: locality] }
        };
        let engine = engine?;

        // Mark haptics-only so CoreHaptics never steals or configures audio output.
        {
            // SAFETY: `engine` is a valid `CHHapticEngine` supporting `setPlaysHapticsOnly:`.
            unsafe {
                let _: () = msg_send![&*engine, setPlaysHapticsOnly: Bool::YES];
            }
        }

        let needs_restart = Arc::new(AtomicBool::new(true));
        let stop_flag = Arc::clone(&needs_restart);
        let stopped_block = RcBlock::new(move |_reason: isize| {
            stop_flag.store(true, Ordering::Release);
        });
        let reset_flag = Arc::clone(&needs_restart);
        let reset_block = RcBlock::new(move || {
            reset_flag.store(true, Ordering::Release);
        });

        {
            // SAFETY: `engine` is a valid `CHHapticEngine`. The Objective-C properties
            // `stoppedHandler` and `resetHandler` copy the supplied blocks and accept
            // `void (^)(CHHapticEngineStoppedReason)` (`isize`) and `void (^)(void)`.
            unsafe {
                let _: () = msg_send![&*engine, setStoppedHandler: &*stopped_block];
                let _: () = msg_send![&*engine, setResetHandler: &*reset_block];
            }
        }

        Some(Self {
            engine,
            player: None,
            needs_restart,
            running: false,
            last_intensity: 0.0,
            last_sharpness: 0.5,
            last_retry: None,
            pulse_started: None,
            _stopped_block: stopped_block,
            _reset_block: reset_block,
        })
    }

    fn ensure_started(&mut self) -> bool {
        if self.running && self.player.is_some() && !self.needs_restart.load(Ordering::Acquire) {
            return true;
        }
        if let Some(prev) = self.last_retry
            && prev.elapsed() < RETRY_BACKOFF
        {
            return false;
        }
        // Consume the old notification before startup so a concurrent reset survives.
        self.stop();
        self.needs_restart.store(false, Ordering::Release);
        self.last_retry = Some(Instant::now());

        let mut err: *mut NSError = std::ptr::null_mut();
        let started: Bool = {
            // SAFETY: `self.engine` is a valid `CHHapticEngine` and `&mut err` is a valid
            // out-pointer for `startAndReturnError:(NSError **)`.
            unsafe { msg_send![&*self.engine, startAndReturnError: &mut err] }
        };
        if !started.as_bool() {
            return false;
        }
        self.running = true;
        let Some(player) = create_continuous_player(&self.engine) else {
            self.stop();
            return false;
        };

        self.player = Some(player);
        true
    }

    fn renew(&mut self) -> bool {
        let now = Instant::now();
        if !needs_pulse(self.pulse_started, now) {
            return true;
        }
        let Some(player) = &self.player else {
            return false;
        };
        let mut start_err: *mut NSError = std::ptr::null_mut();
        let ok: Bool = {
            // SAFETY: `player` conforms to `CHHapticPatternPlayer` and accepts
            // `startAtTime:error:` with `CHHapticTimeImmediate` (`0.0`).
            unsafe {
                msg_send![&**player, startAtTime: CH_HAPTIC_TIME_IMMEDIATE, error: &mut start_err]
            }
        };
        if !ok.as_bool() || self.needs_restart.load(Ordering::Acquire) {
            self.stop();
            return false;
        }
        self.pulse_started = Some(now);
        // Each restart begins at zero. Refresh even on an unchanging carve.
        self.last_intensity = -1.0;
        self.last_sharpness = -1.0;
        true
    }

    fn drive(&mut self, side: SideRumble) {
        let (intensity, sharpness) = side_to_core_haptics(side);
        if intensity <= 0.005 {
            if self.running && self.last_intensity > 0.005 {
                if self.send_dynamic(0.0, 0.0) {
                    self.last_intensity = 0.0;
                } else {
                    self.stop();
                }
            }
            return;
        }
        if !self.ensure_started() || !self.renew() {
            return;
        }
        if (intensity - self.last_intensity).abs() < PARAM_EPS
            && (sharpness - self.last_sharpness).abs() < PARAM_EPS
        {
            return;
        }
        if self.send_dynamic(intensity, sharpness) {
            self.last_intensity = intensity;
            self.last_sharpness = sharpness;
        } else {
            // A continuous player can keep rumbling after a failed parameter update.
            self.stop();
        }
    }

    fn controls(intensity: f32, sharpness: f32) -> Option<Retained<NSArray<AnyObject>>> {
        let dyn_cls = AnyClass::get(c"CHHapticDynamicParameter")?;
        let (p_int, p_sharp) = {
            // SAFETY: `CHHapticDynamicParameter` is a CoreHaptics class implementing
            // `initWithParameterID:value:relativeTime:` with CoreHaptics extern `NSString` IDs.
            unsafe {
                let a: Allocated<AnyObject> = msg_send![dyn_cls, alloc];
                let a: Retained<AnyObject> = msg_send![
                    a,
                    initWithParameterID: CHHapticDynamicParameterIDHapticIntensityControl,
                    value: intensity.clamp(0.0, 1.0),
                    relativeTime: CH_HAPTIC_TIME_IMMEDIATE
                ];
                let b: Allocated<AnyObject> = msg_send![dyn_cls, alloc];
                let b: Retained<AnyObject> = msg_send![
                    b,
                    initWithParameterID: CHHapticDynamicParameterIDHapticSharpnessControl,
                    value: sharpness.clamp(-1.0, 1.0),
                    relativeTime: CH_HAPTIC_TIME_IMMEDIATE
                ];
                (a, b)
            }
        };
        Some(NSArray::from_slice(&[&*p_int, &*p_sharp]))
    }

    fn send_dynamic(&self, intensity: f32, sharpness: f32) -> bool {
        let Some(ref player) = self.player else {
            return false;
        };
        let Some(arr) = Self::controls(intensity, sharpness) else {
            return false;
        };
        let mut err: *mut NSError = std::ptr::null_mut();
        let ok: Bool = {
            // SAFETY: `player` conforms to `CHHapticPatternPlayer` and `arr` is a valid
            // `NSArray<CHHapticDynamicParameter*>`.
            unsafe {
                msg_send![
                    &**player,
                    sendParameters: &*arr,
                    atTime: CH_HAPTIC_TIME_IMMEDIATE,
                    error: &mut err
                ]
            }
        };
        ok.as_bool()
    }

    fn stop(&mut self) {
        if let Some(ref player) = self.player {
            // The engine stops asynchronously. Zero the continuous event while
            // the player is still live so the last carve cannot keep buzzing.
            let _ = self.send_dynamic(0., 0.);
            let mut err: *mut NSError = std::ptr::null_mut();
            // SAFETY: `player` conforms to `CHHapticPatternPlayer` and accepts `stopAtTime:error:`.
            unsafe {
                let _: Bool =
                    msg_send![&**player, stopAtTime: CH_HAPTIC_TIME_IMMEDIATE, error: &mut err];
            }
        }
        self.player = None;
        self.pulse_started = None;
        if self.running {
            // SAFETY: `self.engine` is a valid `CHHapticEngine`; passing a null completion handler
            // to `stopWithCompletionHandler:` is explicitly permitted by the CoreHaptics header.
            unsafe {
                // Typed as a block: debug builds check the method's signature.
                let nil_handler: Option<&Block<dyn Fn(*mut NSError)>> = None;
                let _: () = msg_send![&*self.engine, stopWithCompletionHandler: nil_handler];
            }
        }
        self.running = false;
        self.needs_restart.store(true, Ordering::Release);
        self.last_intensity = 0.0;
    }
}

impl Drop for HandleEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

enum EngineRig {
    Stereo {
        left: HandleEngine,
        right: HandleEngine,
    },
    Mono {
        engine: HandleEngine,
    },
}

/// macOS `GameController` + `CoreHaptics` implementation of [`HapticsSink`].
/// Both triggers of a DualSense.
struct Triggers {
    sides: [Retained<AnyObject>; 2],
    /// What each was told last.
    told: [Option<TriggerFeel>; 2],
}

impl Triggers {
    /// None for every other pad, and before macOS 12.3.
    fn of(controller: &AnyObject) -> Option<Self> {
        // SAFETY: `extendedGamepad` is a nullable property of every `GCController`.
        let pad: Option<Retained<AnyObject>> = unsafe { msg_send![controller, extendedGamepad] };
        let pad = pad?;
        if !crate::controls::macos::dualsense(&pad) {
            return None;
        }
        // SAFETY: both are non-null properties of `GCDualSenseGamepad`, checked above.
        let sides: [Retained<AnyObject>; 2] = unsafe {
            [
                msg_send![&*pad, leftTrigger],
                msg_send![&*pad, rightTrigger],
            ]
        };
        let slope =
            sel!(setModeSlopeFeedbackWithStartPosition:endPosition:startStrength:endStrength:);
        for side in &sides {
            // SAFETY: every Objective-C object answers `respondsToSelector:`.
            let able: Bool = unsafe { msg_send![&**side, respondsToSelector: slope] };
            if !able.as_bool() {
                return None;
            }
        }
        Some(Self {
            sides,
            told: [None; 2],
        })
    }

    fn release(&mut self) {
        // A controller can keep an effect through a reconnect or engine reset.
        self.told = [None; 2];
        self.set([TriggerFeel::Loose; 2]);
    }

    fn set(&mut self, feel: [TriggerFeel; 2]) {
        for ((side, told), feel) in self.sides.iter().zip(&mut self.told).zip(feel) {
            if *told == Some(feel) {
                continue;
            }
            *told = Some(feel);
            // SAFETY: `side` is a `GCDualSenseAdaptiveTrigger` that has all three, see `of`.
            // Each takes only floats from 0 to 1, and none of them returns anything.
            unsafe {
                match feel {
                    TriggerFeel::Loose => msg_send![&**side, setModeOff],
                    TriggerFeel::Firm([top, bottom]) => msg_send![
                        &**side,
                        setModeSlopeFeedbackWithStartPosition: 0.05f32,
                        endPosition: 1.0f32,
                        startStrength: top.clamp(0.0, 1.0),
                        endStrength: bottom.clamp(0.0, 1.0)
                    ],
                    TriggerFeel::Shake(strength, hz) => msg_send![
                        &**side,
                        setModeVibrationWithStartPosition: 0.1f32,
                        amplitude: strength.clamp(0.0, 1.0),
                        // The pad counts whole Hz up to 255.
                        frequency: (hz / 255.0).clamp(0.0, 1.0)
                    ],
                }
            }
        }
    }
}

/// The pad keeps the last effect, also after the game.
impl Drop for Triggers {
    fn drop(&mut self) {
        self.set([TriggerFeel::Loose; 2]);
    }
}

pub struct MacOsSink {
    controller: Option<Retained<AnyObject>>,
    device_name: Option<String>,
    rig: Option<EngineRig>,
    triggers: Option<Triggers>,
    stopped: bool,
    last_poll: Option<Instant>,
    // Repeat the release once after the stop so a late driver update cannot
    // leave a trigger shaking in the map or title screen.
    release_again: Option<Instant>,
}

impl MacOsSink {
    pub fn new() -> Self {
        let mut sink = Self {
            controller: None,
            device_name: None,
            rig: None,
            triggers: None,
            stopped: false,
            last_poll: None,
            release_again: None,
        };
        sink.poll_now();
        sink
    }

    fn poll_now(&mut self) {
        self.last_poll = Some(Instant::now());
        let found = find_active_controller();
        let new_ptr = found.as_ref().map(Retained::as_ptr);

        if new_ptr == self.controller.as_ref().map(Retained::as_ptr) {
            return;
        }

        // Controller changed or disconnected: cleanly tear down previous engines first.
        self.rig = None;
        self.triggers = None;
        self.controller = None;
        self.device_name = None;

        let Some(controller) = found else { return };
        // GameController owns the triggers independently of the CoreHaptics
        // engines. Keep either output working if the other is unavailable.
        self.triggers = Triggers::of(&controller);
        if self.stopped
            && let Some(triggers) = &mut self.triggers
        {
            triggers.release();
        }
        self.rig = device_haptics(&controller).and_then(|h| build_rig(&h));
        if self.is_connected() {
            let name = crate::controls::macos::vendor_name(&controller)
                .unwrap_or_else(|| "Game Controller".to_owned());
            log::info!(
                "'{name}' rumble {} adaptive triggers {}",
                self.rig.is_some(),
                self.triggers.is_some()
            );
            self.controller = Some(controller);
            self.device_name = Some(name);
        }
    }
}

impl Default for MacOsSink {
    fn default() -> Self {
        Self::new()
    }
}

impl HapticsSink for MacOsSink {
    fn set(&mut self, frame: HapticFrame) {
        if self.stopped {
            return;
        }
        if let Some(triggers) = &mut self.triggers {
            triggers.set(frame.triggers);
        }
        let Some(ref mut rig) = self.rig else {
            return;
        };
        match rig {
            EngineRig::Stereo { left, right } => {
                left.drive(frame.left);
                right.drive(frame.right);
            }
            EngineRig::Mono { engine } => {
                let merged = SideRumble {
                    low: frame.left.low.max(frame.right.low),
                    high: frame.left.high.max(frame.right.high),
                };
                engine.drive(merged);
            }
        }
    }

    fn stop(&mut self) {
        self.stopped = true;
        self.release_again = Some(Instant::now() + Duration::from_millis(80));
        if let Some(triggers) = &mut self.triggers {
            triggers.release();
        }
        if let Some(ref mut rig) = self.rig {
            match rig {
                EngineRig::Stereo { left, right } => {
                    left.stop();
                    right.stop();
                }
                EngineRig::Mono { engine } => engine.stop(),
            }
        }
    }

    fn on_resume(&mut self) {
        self.stopped = false;
        self.release_again = None;
        if let Some(ref mut rig) = self.rig {
            match rig {
                EngineRig::Stereo { left, right } => {
                    left.needs_restart.store(true, Ordering::Release);
                    right.needs_restart.store(true, Ordering::Release);
                    left.last_retry = None;
                    right.last_retry = None;
                }
                EngineRig::Mono { engine } => {
                    engine.needs_restart.store(true, Ordering::Release);
                    engine.last_retry = None;
                }
            }
        }
        self.poll_now();
    }

    fn poll(&mut self) {
        if self.stopped && self.release_again.is_some_and(|at| Instant::now() >= at) {
            self.release_again = None;
            if let Some(triggers) = &mut self.triggers {
                triggers.release();
            }
        }
        // Poll at ~4 Hz to detect hot-plug connect/disconnect cheaply without overhead.
        if let Some(prev) = self.last_poll
            && prev.elapsed() < Duration::from_millis(250)
        {
            return;
        }
        self.poll_now();
    }

    fn is_connected(&self) -> bool {
        self.rig.is_some() || self.triggers.is_some()
    }

    fn device_name(&self) -> Option<&str> {
        self.device_name.as_deref()
    }
}

impl Drop for MacOsSink {
    fn drop(&mut self) {
        self.stop();
        self.rig = None;
    }
}

/// Maps dual-band `(low, high)` rumble into CoreHaptics `(intensity, sharpness)`.
fn side_to_core_haptics(side: SideRumble) -> (f32, f32) {
    let low = side.low.clamp(0.0, 1.0);
    let high = side.high.clamp(0.0, 1.0);
    let intensity = (low * low + high * high).sqrt().min(1.0);
    let sharpness = if low + high > 1e-4 {
        // SharpnessControl is a signed adjustment to the event’s base of 0.5.
        0.88 * (high / (low + high) - 0.5)
    } else {
        0.0
    };
    (intensity, sharpness)
}

/// Prefer the active controller, even if only its triggers support feedback.
fn find_active_controller() -> Option<Retained<AnyObject>> {
    let cls = AnyClass::get(c"GCController")?;

    // Check `GCController.current` first, then fall back to `GCController.controllers`.
    let current: Option<Retained<AnyObject>> = {
        // SAFETY: `GCController` responds to `+current` on macOS 11+ (verified via selector check).
        unsafe {
            let responds: Bool = msg_send![cls, respondsToSelector: sel!(current)];
            if responds.as_bool() {
                msg_send![cls, current]
            } else {
                None
            }
        }
    };
    if let Some(ctrl) = current {
        // If the active pad cannot rumble, don't vibrate another player's pad.
        return Some(ctrl);
    }

    let list: Retained<NSArray<AnyObject>> = {
        // SAFETY: `GCController` implements `+controllers` returning `NSArray<GCController*>*`.
        unsafe { msg_send![cls, controllers] }
    };
    for i in 0..list.count() {
        let ctrl = list.objectAtIndex(i);
        if device_haptics(&ctrl).is_some() || Triggers::of(&ctrl).is_some() {
            return Some(ctrl);
        }
    }
    None
}

fn device_haptics(ctrl: &AnyObject) -> Option<Retained<AnyObject>> {
    // SAFETY: `ctrl` is a GCController with a nullable GCDeviceHaptics property.
    unsafe { msg_send![ctrl, haptics] }
}

fn build_rig(device_haptics: &AnyObject) -> Option<EngineRig> {
    let localities: Retained<NSSet<NSString>> = {
        // SAFETY: `device_haptics` is a valid `GCDeviceHaptics` with `supportedLocalities`.
        unsafe { msg_send![device_haptics, supportedLocalities] }
    };

    // SAFETY: Apple's GameController framework exports these constant `GCHapticsLocality` symbols.
    let (left_loc, right_loc, default_loc) = unsafe {
        (
            GCHapticsLocalityLeftHandle,
            GCHapticsLocalityRightHandle,
            GCHapticsLocalityDefault,
        )
    };

    if localities.containsObject(left_loc)
        && localities.containsObject(right_loc)
        && let (Some(left), Some(right)) = (
            HandleEngine::create(device_haptics, left_loc),
            HandleEngine::create(device_haptics, right_loc),
        )
    {
        return Some(EngineRig::Stereo { left, right });
    }

    HandleEngine::create(device_haptics, default_loc).map(|engine| EngineRig::Mono { engine })
}

/// A finite continuous player. Start silent until the requested level arrives.
fn create_continuous_player(engine: &AnyObject) -> Option<Retained<AnyObject>> {
    let param_cls = AnyClass::get(c"CHHapticEventParameter")?;
    let event_cls = AnyClass::get(c"CHHapticEvent")?;
    let pattern_cls = AnyClass::get(c"CHHapticPattern")?;

    let (p_int, p_sharp) = {
        // SAFETY: `CHHapticEventParameter` implements `initWithParameterID:value:` with CoreHaptics IDs.
        unsafe {
            let a: Allocated<AnyObject> = msg_send![param_cls, alloc];
            let a: Retained<AnyObject> = msg_send![
                a,
                initWithParameterID: CHHapticEventParameterIDHapticIntensity,
                value: 1.0f32
            ];
            let b: Allocated<AnyObject> = msg_send![param_cls, alloc];
            let b: Retained<AnyObject> = msg_send![
                b,
                initWithParameterID: CHHapticEventParameterIDHapticSharpness,
                value: 0.5f32
            ];
            (a, b)
        }
    };
    let params = NSArray::from_slice(&[&*p_int, &*p_sharp]);

    let duration = PULSE.as_secs_f64();

    let event: Retained<AnyObject> = {
        // SAFETY: `CHHapticEvent` implements `initWithEventType:parameters:relativeTime:duration:`.
        unsafe {
            let e: Allocated<AnyObject> = msg_send![event_cls, alloc];
            msg_send![
                e,
                initWithEventType: CHHapticEventTypeHapticContinuous,
                parameters: &*params,
                relativeTime: 0.0f64,
                duration: duration
            ]
        }
    };
    let events = NSArray::from_slice(&[&*event]);
    let initial = HandleEngine::controls(0., 0.)?;

    let mut pat_err: *mut NSError = std::ptr::null_mut();
    let pattern: Option<Retained<AnyObject>> = {
        // SAFETY: `CHHapticPattern` implements `initWithEvents:parameters:error:`.
        unsafe {
            let p: Allocated<AnyObject> = msg_send![pattern_cls, alloc];
            msg_send![p, initWithEvents: &*events, parameters: &*initial, error: &mut pat_err]
        }
    };
    let pattern = pattern?;

    let mut player_err: *mut NSError = std::ptr::null_mut();
    let player: Option<Retained<AnyObject>> = {
        // SAFETY: `engine` is a valid `CHHapticEngine` and `pattern` is a valid `CHHapticPattern`.
        unsafe { msg_send![engine, createPlayerWithPattern: &*pattern, error: &mut player_err] }
    };
    player
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sustained_carves_renew_before_expiring_and_stalls_drop_to_silence() {
        let start = Instant::now();
        let mut last = None;
        let mut pulses = 0;
        for n in 0..120 {
            let frame = start + Duration::from_millis(16 * n);
            if needs_pulse(last, frame) {
                if let Some(at) = last {
                    assert!(frame < at + PULSE);
                }
                pulses += 1;
                last = Some(frame);
            }
        }
        assert_eq!(pulses, 10);
        let pause = start + Duration::from_millis(16 * 120);
        assert!(last.unwrap() + PULSE <= pause + Duration::from_millis(300));
        assert!(needs_pulse(last, pause + Duration::from_secs(5)));
        assert!(needs_pulse(None, pause));
    }
}
