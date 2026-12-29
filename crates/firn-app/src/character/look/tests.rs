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
    look.sculpt = Sculpt([255; 14]);
    let full = look.sanitized();
    assert_eq!(full.sculpt.0, [7; 14]);
    assert_eq!(Look::from_code(&look.code()).unwrap(), full);
    assert_eq!(full.sculpt.offset(0), 1.);
    assert_eq!(Sculpt([1; 14]).offset(0), -1.);
    assert_eq!(Sculpt::default().offset(0), 0.);
}

#[test]
fn original_landmarks_keep_their_exact_codes() {
    // Same stock skier, untouched and with a mixture of all eight old values.
    let plain = "F1h5MB10AABEFAJDCkBhAACKHgAUYQAMKgAGFDECjIgBhUAAKIwAIZEcU";
    let edited = "F2h5MB10AABEFAJDCkBhAACKHgAUYQAMKgAGFDECjIgBhUAAKIwAIZEKcu4KcuZl";
    let mut look = Look::from_code(plain).unwrap();
    assert_eq!(look.code(), plain);
    look.sculpt = Sculpt([1, 2, 3, 4, 5, 6, 7, 0, 1, 2, 3, 4, 5, 6]);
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
    let newer = Look::default().code().replacen("F1", "F3", 1);
    assert_eq!(
        Look::from_code(&newer),
        Err(super::code::CodeError::Version)
    );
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
