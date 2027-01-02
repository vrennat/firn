use super::*;

#[test]
fn every_look_survives_its_code() {
    for look in (0..16)
        .map(Look::random)
        .chain(presets().iter().map(|p| p.look))
    {
        let code = look.code();
        assert_eq!(code.len(), code::LENGTH);
        assert!(code.len() <= 64);
        assert!(
            code.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        );
        assert_eq!(Look::from_code(&code), Ok(look));
        assert_eq!(Look::from_code(&format!("  {code}\n")), Ok(look));
    }

    let look = Look::from_code(&presets()[1].look.code()).unwrap();
    assert_eq!(look, presets()[1].look);
    assert_eq!((look.body.height, look.skin), (9, 8));
}

#[test]
fn face_edits_survive_sharing_and_old_profiles_still_load() {
    let mut look = Look::default();
    let original = look.code();
    assert!(original.starts_with("F1"));
    assert_eq!(
        Look::from_code(&original).unwrap().sculpt,
        Sculpt::default()
    );
    let old: Look = ron::from_str("(features:1,skin:4)").unwrap();
    assert_eq!(old.sculpt, Sculpt::default());
    assert_eq!(old.features(), 1);
    for i in 0..14 {
        for j in 1..Sculpt::STEPS {
            look.sculpt = Sculpt::default();
            look.sculpt.0[i] = j;
            let code = look.code();
            assert!(code.starts_with("F2"));
            assert_eq!(code.len(), 64);
            assert_eq!(Look::from_code(&code).unwrap(), look);
            assert!(Look::from_code(&code[..63]).is_err());
            assert!(Look::from_code(&format!("{code}a")).is_err());
            assert!(Look::from_code(&code.replacen("F2", "F1", 1)).is_err());
            let saved = ron::to_string(&look).unwrap();
            assert_eq!(ron::from_str::<Look>(&saved).unwrap(), look);
        }
    }
    look.sculpt = Sculpt::of([255; 14]);
    let full = look.sanitized();
    assert_eq!(full.sculpt.0, [7; 14]);
    assert_eq!(Look::from_code(&look.code()).unwrap(), full);
    assert_eq!(full.sculpt.offset(0), 1.);
    assert_eq!(Sculpt::of([1; 14]).offset(0), -1.);
    assert_eq!(Sculpt::default().offset(0), 0.);
}

#[test]
fn original_landmarks_keep_their_exact_codes() {
    // Same stock skier, untouched and with a mixture of all eight old values.
    let plain = "F1h5MB10AABEFAJDCkBhAACKHgAUYQAMKgAGFDECjIgBhUAAKIwAIZEcU";
    let edited = "F2h5MB10AABEFAJDCkBhAACKHgAUYQAMKgAGFDECjIgBhUAAKIwAIZEKcu4KcuZl";
    let mut look = Look::from_code(plain).unwrap();
    assert_eq!(look.code(), plain);
    look.sculpt = Sculpt::of([1, 2, 3, 4, 5, 6, 7, 0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(Look::from_code(edited), Ok(look));
    assert_eq!(look.code(), edited);
}

#[test]
fn quarter_steps_round_trip_without_displacing_any_outfit_data() {
    for i in 0..14 {
        for level in 0..=Sculpt::LAST {
            let mut look = Look::random(u64::from(level));
            look.sculpt.set_level(i, level);
            let wanted = if i == 12 { level.min(7) } else { level };
            assert_eq!(look.sculpt.level(i), wanted);
            let code = look.code();
            assert_eq!(code.len(), if level == 0 { 57 } else { 64 });
            assert_eq!(Look::from_code(&code), Ok(look));
            let saved = ron::to_string(&look).unwrap();
            assert_eq!(ron::from_str::<Look>(&saved).unwrap(), look);
            let (coarse, fine) = look.sculpt.split();
            assert!(coarse.level(i).abs_diff(wanted) <= 2);
            assert_eq!(fine == 0, coarse == look.sculpt);
            assert_eq!(saved.contains("sculpt_fine"), fine != 0);
        }
    }
    for seed in 0..32 {
        let mut look = Look::random(seed);
        for i in 0..14 {
            look.sculpt
                .set_level(i, 1 + (seed as u8 + i as u8 * 7) % Sculpt::LAST);
        }
        let code = look.code();
        assert_eq!(Look::from_code(&code), Ok(look));
        assert_eq!(Look::from_code(&code).unwrap().code(), code);
    }
}

#[test]
fn one_wrong_letter_never_passes() {
    let code = Look::random(7).code();
    for i in 0..code.len() {
        for other in ["A", "z", "-", " ", "\u{e9}"] {
            if &code[i..=i] == other {
                continue;
            }
            let bad = format!("{}{other}{}", &code[..i], &code[i + 1..]);
            assert!(Look::from_code(&bad).is_err(), "{bad}");
        }
    }
}

#[test]
fn any_text_is_safe() {
    let mut state = 1_u64;
    for length in 0..200 {
        let text: String = (0..length)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                char::from_u32((state >> 33) as u32 % 0x3000).unwrap_or('\u{fffd}')
            })
            .collect();
        assert!(Look::from_code(&text).is_err());
    }
    assert_eq!(Look::from_code(""), Err(super::code::CodeError::Shape));
    let newer = Look::default().code().replacen("F1", "F4", 1);
    assert_eq!(
        Look::from_code(&newer),
        Err(super::code::CodeError::Version)
    );

    let code = detailed(5).code();
    for end in 0..code.len() {
        assert!(Look::from_code(&code[..end]).is_err(), "cut at {end}");
    }
    for more in ["A", "AAAA", &"A".repeat(400)] {
        assert!(Look::from_code(&format!("{code}{more}")).is_err());
    }
    let letter = |n: u64| char::from(code::LETTERS[(n & 63) as usize]);
    for _ in 0..2000 {
        let data: String = (0..93)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                letter(state >> 40)
            })
            .collect();
        let text = format!("F3{data}");
        let sum = u64::from(code::check(text.as_bytes()));
        let [a, b] = [sum >> 6, sum].map(letter);
        // Values out of range with a check that is right give a look that can be drawn.
        let look = Look::from_code(&format!("{text}{a}{b}")).unwrap();
        assert_eq!(look.sanitized(), look);
        assert_eq!(Look::from_code(&look.code()), Ok(look));
        assert!(Look::from_code(&format!("{text}{}{b}", letter((sum >> 6) + 1))).is_err());
    }
}

#[test]
fn first_chair_can_be_worn_on_the_first_day() {
    use crate::progression::Progress;
    let skier = presets()
        .iter()
        .find(|preset| preset.name == "First Chair")
        .unwrap()
        .look;
    let day_one: Progress = ron::from_str("(mode:Earn)").unwrap();
    assert_eq!(day_one.fit(skier, Look::default()), skier);
    let kit = Text::from(skier);
    assert_eq!(kit.hair.0, "Curls");
    assert_eq!(kit.headwear.0, "Beanie");
    assert_eq!(kit.eyewear.0, "Goggles up");
    assert_eq!(kit.face.0, "Bare");
    assert_eq!(kit.jacket.1, "Blocks");
    assert_eq!(kit.jacket.2, ["Signal", "Navy", "Sun"]);
    assert_eq!(kit.trousers.0, "Baggy");
    assert_eq!(kit.backpack.0, "None");
    assert_eq!(kit.skis.0, "Lines");
}

#[test]
fn looks_are_saved_by_name_and_open_again() {
    for preset in presets() {
        let text = ron::to_string(&preset.look).unwrap();
        assert!(text.contains(
            Part::Jacket.styles()[usize::from(preset.look.part(Part::Jacket).style)].name
        ));
        assert_eq!(ron::from_str::<Look>(&text).unwrap(), preset.look);
    }
    // Names from another build, and whole parts missing.
    let odd = "(skin: 200, jacket: (\"Cape\", \"Zebra\", [\"Octarine\"]))";
    let look: Look = ron::from_str(odd).unwrap();
    assert_eq!(look, look.sanitized());
}

/// Somebody who uses every part of the new format.
fn detailed(seed: u64) -> Look {
    let mut look = Look::random(seed);
    let roll = |i: usize, n: u64| (seed * 31 + i as u64 * 17) % n;
    for i in (0..14).filter(|&i| i != 12) {
        let to = roll(i, 73) as i8 - 36;
        look.sculpt.set_place(i, to);
    }
    for i in 0..3 {
        let to = roll(i, 92) as i8 - 16;
        look.body.set_place(i, to);
    }
    for i in 0..Sculpt::LATER {
        look.sculpt.set_later(i, roll(i, 64) as u8);
    }
    look.detail.kind = roll(3, 32) as u8;
    look
}

#[test]
fn every_position_has_one_way_to_say_it_and_keeps_to_the_nearest_old_step() {
    for i in (0..14).filter(|&i| i != 12) {
        let most = if matches!(i, 6 | 7 | 13) { 36 } else { 24 };
        for to in -40..=40_i8 {
            let mut look = Look::default();
            look.sculpt.set_place(i, to);
            let wanted = to.clamp(-most, most);
            assert_eq!(look.sculpt.place(i), Some(wanted));
            assert_eq!(look.sanitized(), look, "landmark {i} at {to}");
            let old = look.close_match();
            let match_at = old.sculpt.place(i).unwrap();
            assert!(match_at.abs_diff(wanted.clamp(-24, 24)) <= 1);
        }
    }
    for i in 0..3 {
        for to in -16..=75_i8 {
            let mut look = Look::default();
            look.body.set_place(i, to);
            assert_eq!(look.body.places()[i], to);
            assert_eq!(look.sanitized(), look, "measure {i} at {to}");
            let old = look.close_match();
            assert!(old.body.places()[i].abs_diff(to.clamp(0, 60)) <= 2);
        }
    }
}

#[test]
fn more_detail_survives_codes_and_files_and_every_build_finds_a_close_match() {
    for seed in 0..64 {
        let look = detailed(seed);
        assert_eq!(look.sanitized(), look);
        let code = look.code();
        assert!(code.starts_with("F3"));
        assert_eq!(code.len(), 97);
        assert_eq!(Look::from_code(&code), Ok(look));
        assert!(Look::from_code(&code[..96]).is_err());
        assert!(Look::from_code(&code.replacen("F3", "F2", 1)).is_err());
        // Online, and for a build that knows nothing of it.
        let old = look.close_match().code();
        assert!(old.starts_with("F2") && old.len() == 64);
        assert_eq!(Look::from_code(&old), Ok(look.close_match()));
        let saved = ron::to_string(&look).unwrap();
        assert_eq!(ron::from_str::<Look>(&saved).unwrap(), look);
        let at = saved.find("detail:").unwrap();
        let end = at + saved[at..].find("\"),").unwrap() + 3;
        let without = format!("{}{}", &saved[..at], &saved[end..]);
        assert_eq!(ron::from_str::<Look>(&without).unwrap(), look.close_match());
    }
}

#[test]
fn people_without_new_detail_keep_their_code_and_file() {
    for look in (0..32).map(Look::random) {
        assert!(!look.code().starts_with("F3"));
        assert!(!ron::to_string(&look).unwrap().contains("detail"));
        assert_eq!(look.close_match(), look);
    }
}

#[test]
fn bits_of_a_later_build_are_kept_and_nonsense_is_brought_into_range() {
    let plain = Look::random(3);
    let look = plain.with_detail(&[63; Detail::LENGTH]).sanitized();
    assert_eq!(look.sanitized(), look);
    assert_eq!(look.detail.kind, 31);
    assert_eq!(Look::from_code(&look.code()), Ok(look));
    assert!(look.code()[..95].ends_with("__"), "spare bits are lost");
    for text in ["short", &"!".repeat(33)] {
        assert_eq!(plain.with_detail_letters(text), plain);
    }
}

#[test]
fn codes_of_released_builds_give_the_same_person_and_the_same_letters() {
    // Saved by 0.1.0 and the public preview.
    for code in [
        "F1kkcR76AIYZBAejCkGBgADDIIgUYcR1z2AGFDAMPDAAXmCjHoIAMb1Yx",
        "F1nJdB76AQoGFEJDCkBqAFFNChigYQANQKIoGCAUDKAKRlAFCgIgIZTo_",
        "F1XMohzyAABB_Ae9ckOegACAPIAUYcB1z6QFGCEd8ggEAeQAKHRgIYU6E",
        "F1ZYAxzyAYCAFAXDDABRAEAAQZAQUUAKIMAGFCADCvAABhSAQwhAQYMLg",
        "F1ZZMhxwAAGFEASijEKLgBFt1ICim4gMJSICGFEXC0gArhhlMoJAYUIew",
    ] {
        let look = Look::from_code(code).unwrap();
        assert_eq!(look.code(), code);
        assert!(!look.has_detail());
        assert_eq!(look.sculpt, Sculpt::default());
    }
    // Quarter steps, written apart from this code.
    let quarters = "F2h5MB11yABEFDJDClRhJACKHgAUYQKMKgEGFDGijIgBhUAAKIwAIZEKku4S5ujb";
    let mut look =
        Look::from_code("F1h5MB10AABEFAJDCkBhAACKHgAUYQAMKgAGFDECjIgBhUAAKIwAIZEcU").unwrap();
    let levels = [2, 7, 12, 13, 18, 23, 25, 0, 4, 6, 24, 3, 5, 20];
    for (i, level) in levels.into_iter().enumerate() {
        look.sculpt.set_level(i, level);
    }
    assert_eq!(Look::from_code(quarters), Ok(look));
    assert_eq!(look.code(), quarters);
}

#[test]
fn some_random_outfits_have_a_scarf_and_every_kind_comes_up() {
    let mut worn = vec![0; Part::Scarf.styles().len()];
    for look in (0..1000).map(Look::random) {
        worn[usize::from(look.part(Part::Scarf).style)] += 1;
    }
    assert!((500..700).contains(&worn[0]), "{worn:?}");
    assert!(worn[1..].iter().all(|&n| n > 80), "{worn:?}");
}

#[test]
fn later_landmarks_stay_at_home_and_a_face_without_them_is_as_it_was() {
    for seed in 0..16 {
        let before = Look::random(seed).random_face(seed);
        for i in 0..Sculpt::LATER {
            assert_eq!(before.sculpt.place(Sculpt::FIRST_LATER + i), None);
        }
        for to in [-31, -1, 0, 1, 31] {
            let mut look = before;
            for i in [14, 15] {
                look.sculpt.set_place(i, to);
                assert_eq!(look.sculpt.place(i), Some(to));
            }
            assert_eq!(look.sanitized(), look);
            assert_eq!(Look::from_code(&look.code()), Ok(look));
            let saved = ron::to_string(&look).unwrap();
            assert_eq!(ron::from_str::<Look>(&saved).unwrap(), look);
            // What friends get, whatever build they have.
            assert_eq!(look.close_match(), before.close_match());
            for i in [14, 15] {
                look.sculpt.inherit(i);
            }
            assert_eq!(look, before);
        }
    }
}
