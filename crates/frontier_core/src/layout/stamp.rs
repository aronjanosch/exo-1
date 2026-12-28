//! The baseline: one drawn plan, the same everywhere, turned by the seed. As the game does it
//! today, either on one level plot or straight on the terrain.
use super::*;
use super::kit::{Site, size};
use glam::dvec2;

pub fn plan(g: &Ground, prog: Programme, seed: u64, rng: &mut Rng, level_plot: bool) -> Layout {
    let turn = DVec2::from_angle(rng.count(0, 7) as f64 * std::f64::consts::FRAC_PI_4);
    let put = |x: f64, y: f64| turn.rotate(dvec2(x, y));
    let level = g.height(DVec2::ZERO);
    let at = put(-45.0, 0.0);
    let pad = Disc { at, r: PAD_R, level: if level_plot { level } else { g.height(at) } };
    let method = if level_plot { Method::Stamp } else { Method::Drape };
    // On the level plot the plan is drawn on level ground, whatever is there.
    let flat = Ground { z: vec![level; g.z.len()], water: g.water.clone() };
    let base = if level_plot { &flat } else { g };
    let mut s = Site::new(base, method, seed, pad);
    s.out.plaza = Disc { at: put(15.0, 0.0), r: 8.0, level: base.height(put(15.0, 0.0)) };
    let face = turn.to_angle();
    let (n, e, west) = (face + std::f64::consts::FRAC_PI_2, face, face + std::f64::consts::PI);
    let way = |s: &mut Site, a: DVec2, b: DVec2, way| s.lay(&route::resample(&[a, b], 2.0), way);
    way(&mut s, put(-31.5, 0.0), put(7.5, 0.0), Way::Street);
    way(&mut s, put(22.5, 0.0), put(75.0, 0.0), Way::Street);
    way(&mut s, put(75.0, 0.0), put(75.0, 34.0), Way::Lane);
    let mut lots = vec![
        (Role::Dock, put(-20.0, 10.0), n + std::f64::consts::PI),
        (Role::Canteen, put(15.0, 14.5), n + std::f64::consts::PI),
        (Role::Store, put(15.0, -13.5), n),
        (Role::Workshop, put(-20.0, -9.0), n),
        (Role::Condenser, put(75.0, 40.0), n + std::f64::consts::PI),
        (Role::Shed, put(44.0, 26.0), n),
    ];
    for k in 0..prog.homes {
        let (x, side) = (30.0 + 11.0 * (k / 2) as f64, if k % 2 == 0 { 1.0 } else { -1.0 });
        lots.push((Role::Home, put(x, side * 8.5), if side > 0.0 { n + std::f64::consts::PI } else { n }));
    }
    for (role, at, face) in lots {
        let (half, storeys) = size(role, rng);
        let mut b = Building { role, at, face, half, storeys, floor: 0.0 };
        b.floor = base.height(b.door()) + 0.15;
        s.out.buildings.push(b);
    }
    way(&mut s, put(44.0, 29.5), put(75.0, 29.5), Way::Trail);
    s.out.lookout = Disc { at: put(90.0, 0.0), r: 3.5, level: base.height(put(90.0, 0.0)) };
    way(&mut s, put(75.0, 0.0), put(90.0, 0.0), Way::Trail);
    s.out.pipe = route::resample(&[put(72.0, 38.0), put(44.0, 31.0), put(-20.0, 16.0)], 2.0);
    let _ = (e, west);
    if level_plot {
        s.out.plot = Some((put(15.0, 5.0), dvec2(80.0, 50.0), level));
    }
    s.out
}
