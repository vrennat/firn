//! What the settings, the help and their pages do when something is chosen there.
use super::*;

impl GameSession {
    pub(super) fn open_settings(&mut self) {
        self.play_ui(UiSound::Select);
        let return_to = self.return_to();
        self.menus.options_focus = 0;
        self.menus.scroll_to_focus = true;
        self.set_screen(Screen::Settings { return_to });
    }

    /// Takes effect now and is written down soon.
    pub(super) fn save_settings(&mut self) {
        self.settings_dirty = true;
        self.sync_settings_to_subsystems();
    }

    pub(super) fn open_controls(&mut self) {
        self.play_ui(UiSound::Select);
        let (return_to, from_settings) = match self.screen {
            Screen::Settings { return_to } => (return_to, true),
            _ => (self.return_to(), false),
        };
        self.controls_from_settings = from_settings;
        // View controls in Settings goes straight to the bindings.
        self.menus.guide = if from_settings {
            Guide::Skiing
        } else {
            Guide::Basics
        };
        self.set_screen(Screen::Controls { return_to });
    }

    pub(super) fn select_guide(&mut self, page: Guide) {
        if self.menus.guide != page {
            self.menus.guide = page;
            self.play_ui(UiSound::Move);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn open_reports(&mut self) {
        if matches!(self.screen, Screen::Settings { .. })
            && self.menus.options_tab == OptionsTab::Interface
            && self.confirm.is_none()
            && !self.note_open
        {
            self.archive = Some(Default::default());
            self.play_ui(UiSound::Select);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn answer_sharing(&mut self, cmd: &UiCommand) {
        if let UiCommand::ShareReports(yes) = *cmd {
            self.question = None;
            self.settings.reports.share_reports = Some(yes);
            self.play_ui(UiSound::Select);
        }
    }

    pub(super) fn select_options_tab(&mut self, tab: OptionsTab) {
        #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
        {
            self.debug_tools = false;
        }
        if self.menus.options_tab != tab {
            self.menus.options_tab = tab;
            self.settings_preview = false;
            self.camera_cut_needed = true;
            self.menus.options_focus = 0;
            self.menus.scroll_to_focus = true;
            self.play_ui(UiSound::Move);
        }
    }

    pub(super) fn toggle_settings_preview(&mut self) {
        if matches!(self.screen, Screen::Settings { .. }) && self.menus.options_tab.has_preview() {
            self.settings_preview = !self.settings_preview;
            self.camera_cut_needed = true;
            self.play_ui(if self.settings_preview {
                UiSound::Select
            } else {
                UiSound::Back
            });
        }
    }

    pub(super) fn option_changed(&mut self, id: OptionId) {
        #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
        if matches!(id, OptionId::RideFeel(_)) {
            return;
        }
        // Other options must not undo a camera picked while skiing.
        if id == OptionId::Camera {
            self.camera
                .set_mode(CamMode::from_preset(self.settings.view.camera));
            self.camera_cut_needed = true;
        }
        self.save_settings();
    }

    pub(super) fn reset_options(&mut self, tab: OptionsTab) {
        self.play_ui(UiSound::Select);
        let defaults = UserSettings::default();
        for &id in tab.options() {
            id.reset(&mut self.settings, &defaults);
        }
        #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
        if tab == OptionsTab::Debug {
            self.show_banner("Ride settings restored to 100%", 1.5);
            return;
        }
        if tab == OptionsTab::Camera {
            self.option_changed(OptionId::Camera);
        } else {
            self.save_settings();
        }
        self.show_banner(format!("{} defaults restored", tab.label()), 1.5);
    }

    #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
    pub(super) fn toggle_debug_tools(&mut self) {
        if matches!(self.screen, Screen::Settings { .. })
            && self.menus.options_tab == OptionsTab::Debug
        {
            self.debug_tools = !self.debug_tools;
            self.play_ui(if self.debug_tools {
                UiSound::Select
            } else {
                UiSound::Back
            });
        }
    }

    #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
    pub(super) fn copy_feel(&mut self) {
        let ok = crate::clipboard::copy(&self.settings.feel.report());
        self.show_banner(
            if ok {
                "Ride settings copied"
            } else {
                "Couldn’t copy ride settings"
            },
            1.5,
        );
    }
}
