//! What must hold whatever is tuned: the same result every time, a town that does not care how the
//! days were counted, and a choice that only changes what comes after it.
use frontier_core::ground::Ground;
use frontier_core::layout::{METHODS, Method, Programme, plan};
use frontier_core::measure::measure;
use frontier_core::town::{Act, Town};

fn hills(seed: f64) -> Ground {
    Ground::from_fn(|q| 12.0 * ((q.x / 60.0 + seed).sin() + (q.y / 75.0 - seed).cos()) + 0.05 * q.x)
}

#[test]
fn a_plan_is_the_same_twice_and_finite() {
    for m in METHODS {
        let g = hills(0.7);
        let (a, b) = (plan(m, &g, Programme::default(), 5), plan(m, &g, Programme::default(), 5));
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "{m:?}");
        assert!(a.buildings.iter().all(|b| b.at.is_finite() && b.floor.is_finite()));
        assert!(a.paths.iter().all(|p| p.pts.len() == p.z.len() && p.z.iter().all(|z| z.is_finite())));
    }
}

#[test]
fn doors_of_the_terrain_methods_are_reached_on_gentle_hills() {
    for m in [Method::Street, Method::Grown] {
        for k in 0..6 {
            let g = hills(k as f64);
            let (x, _) = measure(&g, &plan(m, &g, Programme::default(), k));
            assert_eq!(x.reached, x.buildings, "{m:?} {k}");
        }
    }
}

#[test]
fn being_away_equals_watching() {
    let mut watched = Town::new(3, 12, 8);
    let mut left = watched.clone();
    for _ in 0..40 {
        watched.advance(1);
        // Looking at it changes nothing.
        (0..12).for_each(|i| drop(watched.plan(i)));
    }
    left.advance(40);
    assert_eq!(watched, left);
}

#[test]
fn every_choice_leads_elsewhere_from_the_same_start() {
    let start = Town::new(9, 10, 8);
    let ways: [&[Act]; 5] = [&[], &[Act::ShutTap], &[Act::AskLamplighter, Act::ShutTap], &[Act::WidenCatcher], &[Act::AskLamplighter, Act::WidenCatcher]];
    let ends: Vec<Town> = ways
        .iter()
        .map(|w| {
            let mut t = start.clone();
            w.iter().for_each(|&a| t.act(a));
            t.advance(30);
            assert!(t.price.is_finite() && (0.5..5.0).contains(&t.price) && t.lump.is_finite());
            t
        })
        .collect();
    for i in 0..ends.len() {
        for j in 0..i {
            assert_ne!((ends[i].lump_at, ends[i].tank < 45.0, ends[i].tap_open, ends[i].catcher_wide), (ends[j].lump_at, ends[j].tank < 45.0, ends[j].tap_open, ends[j].catcher_wide), "{i} and {j} look alike");
        }
    }
    assert_eq!(start, Town::new(9, 10, 8));
}
