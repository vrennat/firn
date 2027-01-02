use super::*;
use std::collections::HashMap;

/// No crack at the crown of a hat, through which one would see the snow: every edge near
/// the top lies between two faces.
#[test]
fn crowns_are_closed() {
    let mut open = vec![];
    for (hat, detail) in [0, 1, 2, 4, 5]
        .into_iter()
        .flat_map(|hat| Detail::ALL.map(|d| (hat, d)))
    {
        let mut look = with(Part::Headwear, hat);
        look.part_mut(Part::Eyewear).style = 4;
        let mesh = made(&look, detail);
        let of_hat = |v: &crate::mesh::SkinVertex| {
            [Slot::Head as u8, Slot::Hood as u8].contains(&v.slot[0]) && v.position[1] > 1.5
        };
        let top = (mesh.vertices.iter().filter(|v| of_hat(v)))
            .map(|v| v.position[1])
            .fold(0., f32::max);
        // Corners in one place are one, whatever cloth each of them carries.
        let place = |i: u32| {
            mesh.vertices[i as usize]
                .position
                .map(|x| (x * 1e4).round() as i32)
        };
        let mut edges: HashMap<[[i32; 3]; 2], u32> = HashMap::new();
        for t in mesh.indices.as_chunks::<3>().0 {
            if !t.iter().all(|&i| of_hat(&mesh.vertices[i as usize])) {
                continue;
            }
            for k in 0..3 {
                let mut ends = [place(t[k]), place(t[(k + 1) % 3])];
                ends.sort();
                if ends[0] != ends[1] {
                    *edges.entry(ends).or_default() += 1;
                }
            }
        }
        let near = |p: &[i32; 3]| p[1] as f32 * 1e-4 > top - 0.03;
        let torn = (edges.iter())
            .filter(|(ends, n)| **n == 1 && ends.iter().all(near))
            .count();
        assert!(edges.len() > 20, "no hat {hat}");
        if torn > 0 {
            open.push(format!("hat {hat} {detail:?}: {torn} edges"));
        }
    }
    assert!(open.is_empty(), "{open:#?}");
}

#[test]
fn raised_goggle_straps_reach_the_frame_over_the_knit() {
    let mut look = with(Part::Headwear, 2); // Beanie
    look.part_mut(Part::Eyewear).style = 3; // Goggles up
    look.body = Body::default();
    for detail in Detail::ALL {
        let mesh = Closet::default().parts(&look, detail, &[Part::Headwear, Part::Eyewear]);
        let hat = Cloth::new(&mesh, &[Slot::Head]);
        let strap = Cloth::new(&mesh, &[Slot::Strap]);
        let rim = Cloth::new(&mesh, &[Slot::Frame]);
        for side in body::SIDES {
            // Trace the sloping band across the temple, from exposed webbing
            // into the rim. Check the centre and both sides of the join.
            let way = Vec3::X * side;
            for dy in [-0.004, 0., 0.004] {
                for mm in 38..=66 {
                    let z = mm as f32 * 0.001;
                    let p = Vec3::new(0., 1.7785 + dy + (z - 0.0655) * 0.714, z);
                    let cloth = hat.farthest(p, way);
                    let band = strap.farthest(p, way);
                    let frame = rim.farthest(p, way);
                    assert!(
                        cloth > 0. && band.max(frame) > cloth,
                        "{detail:?} {side} {p}"
                    );
                    if mm == 38 {
                        assert!(band > frame);
                    } else if mm == 66 {
                        assert!(frame > band);
                    }
                }
            }
        }
    }
}

#[test]
fn a_bare_scalp_has_no_ledge_above_the_temples() {
    let mut closet = Closet::default();
    for (face, style) in
        (0..crate::character::look::FACES.len()).flat_map(|face| [(face, 0), (face, face::BEARD)])
    {
        let mut look = bare(with(Part::Hair, 0));
        look.part_mut(Part::Face).style = style;
        look.set_features(face);
        // Switch from short hair in the same closet, as in the wardrobe.
        closet.parts(&look, Detail::Close, &[Part::Face]);
        look.part_mut(Part::Hair).style = 8;
        let form = Form::of(look.body, face, look.sculpt);
        let middle = form.sized_head(head::at(scalp::MIDDLE));
        let mesh = closet.parts(&look, Detail::Close, &[Part::Face, Part::Hair]);
        let skin = Cloth::new(&mesh, &[Slot::Skin]);
        for side in body::SIDES {
            // Trace the cross-section a degree at a time. The old hairline
            // put a step of about a millimetre in the slope at 46 degrees.
            let radii: Vec<_> = (25..=65)
                .map(|degrees| {
                    let (s, c) = (degrees as f32).to_radians().sin_cos();
                    let way = Vec3::new(side * c, s, 0.);
                    skin.farthest(middle, way) * 1000.
                })
                .collect();
            assert!(radii.iter().all(|&r| r > 70.), "open scalp on face {face}");
            let kink = radii
                .windows(3)
                .map(|r| (r[0] + r[2] - 2. * r[1]).abs())
                .fold(0., f32::max);
            assert!(
                kink < 0.5,
                "face {face} style {style} side {side}: {kink} mm"
            );
        }
    }
}
