use super::*;

#[test]
fn rolls_vary_the_kit_and_keep_fitted_parts_together() {
    let mut codes = std::collections::HashSet::new();
    for seed in 0..512 {
        let look = Look::random(seed);
        let matching = |parts: &[Part]| {
            presets().iter().any(|preset| {
                parts
                    .iter()
                    .all(|&part| look.part(part).style == preset.look.part(part).style)
            })
        };
        assert!(matching(&[Part::Jacket, Part::Trousers, Part::Pack]));
        assert!(matching(&[
            Part::Headwear,
            Part::Eyewear,
            Part::Hair,
            Part::Face,
            Part::Scarf
        ]));
        let hair = look.part(Part::Hair).dyes;
        assert!((56..64).contains(&hair[0].0));
        if matches!(look.part(Part::Face).style, 1 | 4) {
            assert_eq!(look.part(Part::Face).dyes, hair);
        }
        assert!(codes.insert(look.code()), "repeated outfit for seed {seed}");
    }
}

#[test]
fn every_look_survives_its_code() {
    for look in (0..500)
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
    let newer = Look::default().code().replacen("F1", "F2", 1);
    assert_eq!(
        Look::from_code(&newer),
        Err(super::code::CodeError::Version)
    );
}

/// Codes that players have already sent to each other must go on working.
#[test]
fn an_old_code_still_reads_the_same() {
    let look = Look::from_code(&presets()[1].look.code()).unwrap();
    assert_eq!(look, presets()[1].look);
    assert_eq!((look.body.height, look.skin), (9, 8));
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

#[test]
fn presets_name_only_things_that_exist() {
    // A misspelt name would quietly become the first of its list.
    let known = |text: &str| {
        DYES.iter().any(|d| d.0 == text)
            || Pattern::ALL.iter().any(|p| p.label() == text)
            || Part::ALL
                .iter()
                .any(|p| p.styles().iter().any(|s| s.name == text))
            || presets().iter().any(|p| p.name == text)
    };
    let file = presets::FILE;
    for (i, name) in file.split('"').enumerate().filter(|(i, _)| i % 2 == 1) {
        assert!(known(name), "{name} at {i}");
    }
    assert!(presets().len() >= 8);
    for part in Part::ALL {
        let least = match part {
            Part::Headwear | Part::Jacket | Part::Trousers => 4,
            _ => 3,
        };
        assert!(part.styles().len() >= least && part.styles().len() <= 16);
    }
    assert!(DYES.len() == 64 && SKIN_TONES.len() <= 16);
}
