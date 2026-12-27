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
