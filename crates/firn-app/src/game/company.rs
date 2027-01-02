//! What another player's game has to know about this one.

use super::*;
use crate::net::Grounds;

impl GameSession {
    /// Which ground and snow the skier is on. Two games with the same number
    /// here can share a slope.
    pub fn grounds(&self) -> Grounds {
        let ground = self.ride.hill.world();
        // On the Test Hill it is the one of the mountain behind it.
        let key = self.weather_key.clone().filter(|_| ground.is_some());
        let mut key = key.unwrap_or_else(|| WeatherKey {
            weather_index: self.settings.run.weather_index,
            custom: self.settings.run.custom_weather,
            snow_tune: self.snow_tune.clone(),
        });
        if key.weather_index < self.weather_presets.len() {
            // The sliders do nothing then.
            key.custom = CustomWeather::default();
        }
        // The name identifies the cached bare mountain.
        let ground = ground.map_or(TEST_HILL.into(), |w| w.mountain().web_file());
        grounds(&ground, self.ride.place(), &key)
    }

    /// Reconstruct a stock world ID without loading terrain or using a peer's
    /// string as a filename. The Test Hill has no mountain asset.
    pub(crate) fn preset_grounds(&self, place: &str, weather: usize) -> Option<Grounds> {
        if weather >= self.weather_presets.len() {
            return None;
        }
        let ground = if place == TEST_HILL {
            TEST_HILL.into()
        } else {
            firn_world::mountain(place)?.web_file()
        };
        let key = WeatherKey {
            weather_index: weather,
            ..Default::default()
        };
        Some(grounds(&ground, place, &key))
    }
}

fn grounds(ground: &str, place: &str, key: &WeatherKey) -> Grounds {
    let snow = ron::to_string(key).unwrap_or_default();
    Grounds {
        world: number(&[ground, &snow]),
        place: place.into(),
        weather: key.weather_index.min(255) as u8,
    }
}

fn number(texts: &[&str]) -> u64 {
    let bytes = texts.iter().flat_map(|t| t.bytes().chain([0]));
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn horseshoe_has_its_own_map_and_group_identity() {
        let place = places::places()
            .iter()
            .find(|p| p.id == "horseshoe")
            .unwrap();
        assert!(place.relief.is_some());
        assert_eq!(place.lines[0].0, "Keel");
        let mut settings = UserSettings::default();
        settings.choose_place(&place.id);
        settings.run.weather_index = 0;
        let mut game = GameSession::new_sync(settings, true).unwrap();
        game.drop_in_sync().unwrap();
        assert_eq!(game.ride.place(), "horseshoe");
        assert_eq!(game.grounds(), game.preset_grounds(&place.id, 0).unwrap());
        assert_ne!(
            game.grounds().world,
            game.preset_grounds(firn_world::HOME, 0).unwrap().world
        );
    }

    #[test]
    fn another_place_weather_or_snow_is_another_world() {
        let game = |change: fn(&mut GameSession)| {
            let mut settings = UserSettings::default();
            settings.choose_place(TEST_HILL);
            let mut game = GameSession::new_sync(settings, false).unwrap();
            change(&mut game);
            game.grounds()
        };
        let plain = game(|_| {});
        assert_eq!(plain, game(|_| {}));
        assert_eq!(plain.place, TEST_HILL);
        // Skis, clothes and the time of day are everybody's own.
        let own = game(|g| {
            g.settings.ski = SkiPreset::Carver;
            g.settings.look = crate::character::Look::random(3);
            g.settings.run.time_of_day = TimeOfDay::ALL[3];
            g.settings.run.custom_weather.wind_ms += 5.0;
        });
        assert_eq!(plain.world, own.world);
        let others = [
            game(|g| g.settings.run.weather_index = 2),
            game(|g| g.snow_tune.stiffness[0].1 *= 1.1),
            game(|g| {
                let dummy = loader::tests::dummy("Dummy", "not in the game");
                g.install_world(World::build(&dummy).unwrap());
            }),
            game(|g| g.settings.run.weather_index = g.weather_presets.len()),
            game(|g| {
                g.settings.run.weather_index = g.weather_presets.len();
                g.settings.run.custom_weather.wind_ms += 5.0;
            }),
        ];
        for (i, a) in others.iter().enumerate() {
            assert_ne!(a.world, plain.world);
            assert!(others[..i].iter().all(|b| b.world != a.world));
        }
        // What was baked into a mountain says nothing about the Test Hill.
        let back = game(|g| {
            let dummy = loader::tests::dummy("Dummy", "not in the game");
            g.install_world(World::build(&dummy).unwrap());
            g.settings.run.weather_index = 2;
            g.apply_command(UiCommand::DropTestHill);
        });
        assert_eq!(back, others[0]);
    }
}
