//! Recent rides on this mountain. Rotate the recording rings at a restart,
//! and only copy a clip when someone asks to watch it.
use super::*;
use std::collections::VecDeque;

// Each native ring grows to at most 36 MiB. The browser reserves its entire
// 24 MiB ring up front, so keep just the preceding ride there.
const KEEP: usize = if cfg!(target_arch = "wasm32") { 1 } else { 3 };

#[derive(Default)]
pub(super) struct History {
    drop: usize,
    past: VecDeque<(usize, ReplayBuffer)>,
}

impl History {
    pub(super) fn new(drop: usize) -> Self {
        Self {
            drop,
            past: VecDeque::new(),
        }
    }

    pub(super) fn restart(&mut self, live: &mut ReplayBuffer, cfg: &ReplayConfig, drop: usize) {
        let previous = std::mem::replace(&mut self.drop, drop);
        // Restart twice at the gate without pushing a real ride off the list.
        if live.record_time() > 0. {
            let next = if self.past.len() == KEEP {
                self.past.pop_back().unwrap().1
            } else {
                ReplayBuffer::for_skiing(cfg)
            };
            self.past
                .push_front((previous, std::mem::replace(live, next)));
        }
        live.clear();
    }

    pub(super) fn has_rides(&self) -> bool {
        !self.past.is_empty()
    }
}

impl GameSession {
    pub(crate) fn choosing_replay(&self) -> bool {
        self.menus.replay_parent.is_some()
    }

    pub(super) fn choose_replay(&mut self) {
        if self.screen != Screen::Pause || self.choosing_replay() || !self.history.has_rides() {
            return;
        }
        self.menus.replay_parent = Some(self.menus.pause_focus);
        let t = self.replay_buffer.record_time();
        self.menus.pause_focus = usize::from(t > 0. && t < 2.);
        self.play_ui(UiSound::Select);
    }

    pub(super) fn replay_items(&self) -> Vec<MenuItem> {
        let row = |label, command, drop: usize, buffer: &ReplayBuffer| {
            let name = self
                .drop_infos
                .get(drop)
                .map_or("Free skiing", |d| d.name.as_str());
            let seconds = buffer.recorded_seconds().round().max(1.) as u64;
            MenuItem::new(label, command, Tone::Normal).detail(format!(
                "{name}  ·  {}:{:02}",
                seconds / 60,
                seconds % 60
            ))
        };
        let mut items = Vec::with_capacity(1 + KEEP);
        if self.replay_buffer.record_time() > 0. {
            items.push(row(
                "Current ride",
                UiCommand::EnterReplay,
                self.history.drop,
                &self.replay_buffer,
            ));
        }
        let labels = ["Previous ride", "2 rides ago", "3 rides ago"];
        for (i, (drop, buffer)) in self.history.past.iter().enumerate() {
            items.push(row(labels[i], UiCommand::PreviousRide(i), *drop, buffer));
        }
        items
    }

    pub(super) fn previous_ride(&mut self, index: usize) {
        if self.screen == Screen::Pause
            && self.choosing_replay()
            && let Some((_, buffer)) = self.history.past.get(index)
        {
            self.watch_clip(buffer.freeze_recorded(), true);
        }
    }
}
