//! Choosing where to ski and with what: the place, the run, the weather and the gear.
use super::*;
use crate::character::look::Part;

impl GameSession {
    pub(super) fn drop_into_big_air(&mut self) {
        if self.screen == Screen::Title
            && let Some(index) = self.big_air()
        {
            self.settings.run.drop_index = index;
            self.settings_dirty = true;
            self.begin_drop_in();
        }
    }

    pub(super) fn visit(&mut self, id: &str) {
        if self.lobby.mountain_requested() || firn_world::mountain(id).is_none() {
            return;
        }
        if self.lobby.group_guest() && self.settings.run.place != id {
            self.show_banner("The host chooses the mountain", 3.);
            return;
        }
        self.settings.choose_place(id);
        self.settings_dirty = true;
        self.menus.title_focus = 0;
        self.play_ui(UiSound::Select);
        self.enter_place(PostLoadTarget::Title);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn drop_on_test_hill(&mut self) {
        if self.lobby.group_guest() && self.settings.run.place != TEST_HILL {
            self.show_banner("The host chooses the mountain", 3.);
            return;
        }
        if self.lobby.shared {
            self.show_banner("Disconnect in Session to change mountains", 3.);
            return;
        }
        self.settings.choose_place(TEST_HILL);
        self.settings_dirty = true;
        self.begin_drop_in();
    }

    pub(super) fn go_overview(&mut self) {
        let from_map = self.screen == Screen::MountainMap;
        if from_map && !self.can_set_up_run() {
            return;
        }
        let live = self.screen == Screen::Pause || (from_map && !self.map.from_title);
        if self.screen == Screen::Pause {
            if self.on_ridge()
                || self.expedition.is_some()
                || self.ride.is_playing_back()
                || self.note_open
                || self.confirm.is_some()
            {
                return;
            }
            self.live_view = self.last_view;
        }
        self.overview_return = OverviewOrigin {
            back: self.screen,
            run: live.then(|| menus::PausedRun::capture(self)),
        };
        if from_map && self.map.selected < self.drop_infos.len() {
            self.settings.run.drop_index = self.map.selected;
        }
        self.menus.overview_tab = OverviewTab::Conditions;
        self.menus.gear_row = GearRow::Skis;
        self.menus.scroll_to_focus = true;
        self.play_ui(UiSound::Select);
        self.enter_place(PostLoadTarget::Overview);
    }

    pub(super) fn retry_load(&mut self) {
        self.play_ui(UiSound::Select);
        self.loader = None;
        self.set_screen(Screen::Loading {
            next: PostLoadTarget::Title,
        });
    }

    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub(super) fn select_drop(&mut self, index: usize) {
        if index >= self.drop_infos.len() {
            return;
        }
        self.menus.scroll_to_focus = true;
        self.settings.run.drop_index = index;
        self.settings_dirty = true;
        self.play_ui(UiSound::Move);
    }

    pub(super) fn select_overview_tab(&mut self, tab: OverviewTab) {
        if self.menus.overview_tab != tab {
            self.menus.overview_tab = tab;
            self.menus.scroll_to_focus = true;
            self.play_ui(UiSound::Move);
        }
    }

    pub(super) fn select_weather(&mut self, index: usize) {
        if self.lobby.shared {
            self.shared_weather_hint();
            return;
        }
        if self.lobby.group_guest() {
            self.show_banner("The host chooses snow and weather", 3.);
            return;
        }
        let custom = self.custom_weather_index();
        if self.lobby.group_active() && index >= custom {
            self.show_banner("Choose a preset to share conditions", 3.);
            return;
        }
        self.menus.scroll_to_focus = true;
        self.menus.custom_focus = 0;
        self.settings.run.weather_index = index.min(custom);
        self.save_settings();
        self.play_ui(UiSound::Move);
    }

    pub(super) fn select_ski(&mut self, ski: SkiPreset) {
        if !self.settings.progress.ski(ski) {
            return;
        }
        self.menus.gear_row = GearRow::Skis;
        self.settings.ski = ski;
        self.settings_dirty = true;
        self.play_ui(UiSound::Move);
    }

    pub(super) fn select_poles(&mut self, index: usize) {
        if index >= Part::Poles.styles().len()
            || !wardrobe::Row::Style.offered(Part::Poles, index, self.settings.progress)
        {
            return;
        }
        self.menus.gear_row = GearRow::Poles;
        self.settings.look.part_mut(Part::Poles).style = index as u8;
        self.settings_dirty = true;
        self.play_ui(UiSound::Move);
    }

    pub(super) fn preview_poles(&mut self) {
        self.menus.gear_row = GearRow::Poles;
        self.play_ui(UiSound::Select);
        self.open_wardrobe(ReturnTo::Overview, wardrobe::Tab::POLES);
    }

    pub(super) fn select_time_of_day(&mut self, time: TimeOfDay) {
        if self.lobby.shared {
            self.shared_weather_hint();
            return;
        }
        self.menus.gear_row = GearRow::Light;
        self.settings.run.time_of_day = time;
        self.save_settings();
        self.play_ui(UiSound::Move);
    }
}
