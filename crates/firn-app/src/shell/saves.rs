//! Keep a volume key's file sync out of the frame it changes. At most
//! one settings snapshot is in flight. Further edits stay in the session.
use crate::{game::GameSession, settings::Storage};
use std::thread::{Builder, JoinHandle};

#[derive(Default)]
pub(crate) struct Saves {
    volume: bool,
    writing: Option<JoinHandle<Result<(), String>>>,
    retry_at: f64,
}

impl Saves {
    pub fn volume_key(&mut self) {
        self.volume = true;
    }

    fn finish(&mut self, session: &mut GameSession) -> bool {
        let Some(task) = self.writing.take() else {
            return true;
        };
        let result = task
            .join()
            .unwrap_or_else(|_| Err("volume save interrupted".into()));
        let ok = result.is_ok();
        session.settings_saved(result);
        ok
    }

    pub fn frame(
        &mut self,
        session: &mut GameSession,
        storage: &(impl Storage + Clone + Send + 'static),
        time: f64,
    ) {
        if self
            .writing
            .as_ref()
            .is_some_and(|task| !task.is_finished())
        {
            return;
        }
        if !self.finish(session) {
            self.retry_at = time + 1.;
            self.volume = session.settings_dirty;
            return;
        }
        if time < self.retry_at || !session.settings_dirty {
            return;
        }
        if std::mem::take(&mut self.volume) {
            let Some(saved) = session.take_settings() else {
                return;
            };
            let destination = storage.clone();
            match Builder::new()
                .name("firn-volume".into())
                .spawn(move || saved.save(&destination))
            {
                Ok(task) => self.writing = Some(task),
                Err(e) => {
                    self.volume = true;
                    session.settings_saved(Err(e.to_string()));
                }
            }
        } else {
            session.flush_settings(storage);
        }
        if session.settings_dirty {
            // A storage outage gets the same retry interval as the browser.
            self.retry_at = time + 1.;
        }
    }

    pub fn shutdown(&mut self, session: &mut GameSession, storage: &dyn Storage) {
        self.finish(session);
        session.flush_settings(storage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::UserSettings;
    use std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        time::Duration,
    };

    type First = Arc<Mutex<mpsc::Receiver<Result<(), String>>>>;

    #[derive(Clone, Default)]
    struct Disk {
        calls: Arc<AtomicUsize>,
        writes: Arc<Mutex<Vec<String>>>,
        first: Option<First>,
    }

    impl Storage for Disk {
        fn load(&self, _: &str) -> Option<String> {
            self.writes.lock().unwrap().last().cloned()
        }

        fn save(&self, _: &str, data: &str) -> Result<(), String> {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0
                && let Some(first) = &self.first
            {
                first
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(3))
                    .unwrap()?;
            }
            self.writes.lock().unwrap().push(data.into());
            Ok(())
        }
    }

    fn game() -> GameSession {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.settings.volumes.master = 0.75;
        game
    }

    #[test]
    fn a_slow_volume_save_cannot_overtake_the_final_settings() {
        let (send, receive) = mpsc::channel();
        let store = Disk {
            first: Some(Arc::new(Mutex::new(receive))),
            ..Disk::default()
        };
        let mut session = game();
        let mut saves = Saves::default();
        session.nudge_master_volume(-0.05);
        saves.volume_key();
        saves.frame(&mut session, &store, 1.);
        assert!(saves.writing.is_some());
        for t in 2..12 {
            session.nudge_master_volume(-0.05);
            saves.volume_key();
            saves.frame(&mut session, &store, t as f64);
        }
        assert!(session.settings_dirty);
        assert!(store.writes.lock().unwrap().is_empty());
        session.settings.volumes.wind = 0.25;
        send.send(Ok(())).unwrap();
        saves.shutdown(&mut session, &store);
        saves.shutdown(&mut session, &store);
        let written = store.writes.lock().unwrap();
        assert_eq!(written.len(), 2);
        assert_eq!(
            UserSettings::from_ron_recover(&written[0]).volumes.master,
            0.7
        );
        assert_eq!(
            UserSettings::from_ron_recover(&written[1]).volumes,
            session.settings.volumes
        );
    }

    #[test]
    fn a_volume_write_error_preserves_later_edits_and_the_retry_delay() {
        let (send, receive) = mpsc::channel();
        let store = Disk {
            first: Some(Arc::new(Mutex::new(receive))),
            ..Disk::default()
        };
        let mut session = game();
        let mut saves = Saves::default();
        session.nudge_master_volume(0.05);
        saves.volume_key();
        saves.frame(&mut session, &store, 1.);
        send.send(Err("disk full".into())).unwrap();
        let start = std::time::Instant::now();
        while !saves.writing.as_ref().unwrap().is_finished() {
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::yield_now();
        }
        saves.frame(&mut session, &store, 2.);
        assert!(session.settings_dirty);
        session.settings.volumes.music = 0.33;
        saves.frame(&mut session, &store, 2.9);
        assert!(saves.writing.is_none());
        assert_eq!(store.calls.load(Ordering::SeqCst), 1);
        saves.frame(&mut session, &store, 3.);
        saves.shutdown(&mut session, &store);
        assert_eq!(store.calls.load(Ordering::SeqCst), 2);
        assert!(!session.settings_dirty);
        assert_eq!(UserSettings::load(&store).volumes, session.settings.volumes);
    }

    #[test]
    fn a_preview_during_a_volume_write_keeps_the_run_and_the_new_edit() {
        use crate::{
            controls::MenuActions,
            game::{Screen, UiCommand},
            settings::{TEST_HILL, TimeOfDay},
        };
        for result in [Ok(()), Err("disk full".to_owned())] {
            let mut settings = UserSettings::default();
            settings.choose_place(TEST_HILL);
            let mut session = GameSession::new_sync(settings, false).unwrap();
            session.begin_drop_in();
            session.step_frame(
                0.01,
                Default::default(),
                glam::DVec2::ZERO,
                MenuActions::default(),
            );
            let original = session.settings.run.time_of_day;
            let mut saves = Saves::default();
            let (send, receive) = mpsc::channel();
            let store = Disk {
                first: Some(Arc::new(Mutex::new(receive))),
                ..Disk::default()
            };
            session.nudge_master_volume(-0.05);
            saves.volume_key();
            saves.frame(&mut session, &store, 1.);
            session.step_frame(
                0.01,
                Default::default(),
                glam::DVec2::ZERO,
                MenuActions {
                    pause: true,
                    ..Default::default()
                },
            );
            assert_eq!(session.screen, Screen::Pause);
            session.apply_command(UiCommand::GoOverview);
            session.apply_command(UiCommand::SelectTimeOfDay(TimeOfDay::Night));
            assert_ne!(session.settings.run.time_of_day, original);
            session.settings.ui.show_fps = !session.settings.ui.show_fps;
            session.settings_dirty = true;
            saves.frame(&mut session, &store, 1.1);
            assert_eq!(store.writes.lock().unwrap().len(), 0);
            send.send(result).unwrap();
            saves.shutdown(&mut session, &store);
            let saved = UserSettings::load(&store);
            assert_eq!(saved.run.time_of_day, original);
            assert_eq!(saved.ui.show_fps, session.settings.ui.show_fps);
            assert_eq!(saved.volumes, session.settings.volumes);
        }
    }

    #[test]
    fn a_volume_key_cannot_write_over_newer_settings() {
        let store = Disk::default();
        let mut session = game();
        session.settings.schema_version = 14;
        let mut saves = Saves::default();
        session.nudge_master_volume(0.05);
        saves.volume_key();
        saves.frame(&mut session, &store, 0.);
        saves.shutdown(&mut session, &store);
        assert!(!session.settings_dirty);
        assert_eq!(store.calls.load(Ordering::SeqCst), 0);
    }
}
