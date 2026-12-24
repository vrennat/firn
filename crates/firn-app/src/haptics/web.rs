//! Browser dual-rumble output. The actuator is optional even on a connected pad.
use super::{HapticFrame, HapticsSink};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Gamepad,
    js_sys::{Function, Object, Promise, Reflect},
};

#[derive(Default)]
pub struct WebSink {
    actuator: Option<JsValue>,
    playing: bool,
    refresh_at: f64,
}

impl WebSink {
    pub(crate) fn select(&mut self, pad: Option<&Gamepad>) {
        // Probe the optional API rather than assuming every browser exposes it.
        let actuator = pad
            .and_then(|pad| Reflect::get(pad, &"vibrationActuator".into()).ok())
            .filter(|a| a.is_object() && method(a, "playEffect").is_some());
        if actuator != self.actuator {
            self.stop();
            self.actuator = actuator;
        }
    }
}

fn method(target: &JsValue, name: &str) -> Option<Function> {
    Reflect::get(target, &name.into()).ok()?.dyn_into().ok()
}

// Browsers may reject an outstanding effect when the tab loses visibility.
fn settle(result: Result<JsValue, JsValue>) {
    if let Ok(value) = result
        && let Ok(promise) = value.dyn_into::<Promise>()
    {
        spawn_local(async move {
            let _ = JsFuture::from(promise).await;
        });
    }
}

impl HapticsSink for WebSink {
    fn set(&mut self, frame: HapticFrame) {
        if frame.is_silent() {
            self.stop();
            return;
        }
        let now = crate::shell::now();
        if self.playing && now < self.refresh_at {
            return;
        }
        let Some(actuator) = &self.actuator else {
            return;
        };
        let Some(play) = method(actuator, "playEffect") else {
            return;
        };
        let options = Object::new();
        // Both handles share the strong and weak motors. Bound the pulse even
        // when a hidden page stops receiving redraws before it can call reset.
        for (key, value) in [
            ("duration", 80.0),
            ("strongMagnitude", frame.left.low.max(frame.right.low)),
            ("weakMagnitude", frame.left.high.max(frame.right.high)),
        ] {
            if !matches!(Reflect::set(&options, &key.into(), &value.into()), Ok(true)) {
                return;
            }
        }
        settle(play.call2(actuator, &"dual-rumble".into(), &options));
        self.refresh_at = now + 0.03;
        self.playing = true;
    }

    fn stop(&mut self) {
        if self.playing
            && let Some(actuator) = &self.actuator
            && let Some(reset) = method(actuator, "reset")
        {
            settle(reset.call0(actuator));
        }
        self.playing = false;
    }

    fn on_resume(&mut self) {}
    fn poll(&mut self) {}
    fn is_connected(&self) -> bool {
        self.actuator.is_some()
    }
    fn backend_name(&self) -> &'static str {
        "browser-gamepad"
    }
}
