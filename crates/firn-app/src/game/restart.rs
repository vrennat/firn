//! Starting a run again and what of it stays: the snow, the line and the pin.
use super::*;

impl GameSession {
    /// Start a fresh segment without erasing the mountain's snow or the
    /// line just skied. No replay frame, spray or statistics cross a lift.
    pub(super) fn finish_restart(&mut self) {
        self.end_glance();
        self.segment = Default::default();
        self.finishes.place(&self.ride);
        self.finishes.reset();
        self.replay = Default::default();
        self.queued.start_over();
        self.last_snapshot = self.ride.snapshot().clone();
        // Sim::restart appends to the previous tick's event list.
        self.last_snapshot.events.clear();
        self.last_snapshot.events.push(SimEvent::Restart);
        self.history.restart(
            &mut self.replay_buffer,
            &self.replay_cfg,
            self.settings.run.drop_index,
        );
        #[cfg(not(target_arch = "wasm32"))]
        self.friend_track.clear();
        self.replay_buffer.record(&self.last_snapshot, &[], &[]);
        self.last_mark_record_time = 0.0;
        self.trail.record(&self.last_snapshot);
        self.segment.stats.record(&self.last_snapshot);
        self.sync_settings_to_subsystems();
        self.hints.restart();
        self.camera.reset_cut();
        self.last_view = self.camera.update(
            &self.last_snapshot,
            &*self.ride.hill,
            0.0,
            InputFrame::default(),
            DVec2::ZERO,
        );
        self.camera_cut_needed = true;
        self.set_screen(Screen::Skiing);
    }

    pub(super) fn restart_run(&mut self) {
        if self.expedition.is_some() {
            return;
        }
        self.play_ui(UiSound::Drop);
        #[cfg(not(target_arch = "wasm32"))]
        self.end_input_session();
        let pin = self
            .ride
            .sim()
            .and_then(|sim| sim.pin_start(&*self.ride.hill));
        if let Some(sim) = self.ride.sim_mut() {
            sim.setup.pack = crate::character::people::has_pack(&self.settings.look);
        }
        self.ride.restart(pin);
        self.finish_restart();
    }

    pub(super) fn quit_to_title(&mut self) {
        self.play_ui(UiSound::Back);
        #[cfg(not(target_arch = "wasm32"))]
        self.end_input_session();
        if self.expedition.take().is_some() {
            self.reload_title_world();
            return;
        }
        self.history = Default::default();
        self.restore_world_if_needed();
        // The attract run starts fresh, not mid-crash or off at the pin.
        self.ride.restart(Some(self.ride.spawn()));
        self.attract = AttractPilot::default();
        self.last_snapshot = self.ride.snapshot().clone();
        self.last_snapshot.events.clear();
        self.queued.start_over();
        self.camera.reset_cut();
        self.menus.title_focus = 0;
        self.set_screen(Screen::Title);
    }

    pub(super) fn clear_tracks(&mut self) {
        self.play_ui(UiSound::Select);
        #[cfg(not(target_arch = "wasm32"))]
        self.end_input_session();
        self.ride.clear_tracks();
        self.trail.clear();
        self.queued.start_over();
        self.show_banner("Fresh snow — tracks cleared", 2.2);
    }

    pub(super) fn remove_pin(&mut self) {
        if self.expedition.is_some() || self.confirm.is_some() {
            return;
        }
        let Some(pin) = self.ride.pin() else {
            return;
        };
        self.removed_pin = (self.screen == Screen::Pause).then_some(pin);
        self.change_pin(None, "Restart pin removed");
    }

    pub(super) fn undo_remove_pin(&mut self) {
        if self.expedition.is_some()
            || self.confirm.is_some()
            || self.screen != Screen::Pause
            || self.ride.pin().is_some()
        {
            return;
        }
        if let Some(pin) = self.removed_pin.take() {
            self.change_pin(Some(pin), "Restart pin restored");
        }
    }

    fn change_pin(&mut self, pin: Option<firn_sim::sim::Spawn>, message: &str) {
        self.play_ui(UiSound::Select);
        #[cfg(not(target_arch = "wasm32"))]
        self.end_input_session();
        self.settings.set_run_pin(self.ride.place(), pin);
        self.settings_dirty = true;
        self.restore_pin();
        self.show_banner(message, 2.2);
    }
}
