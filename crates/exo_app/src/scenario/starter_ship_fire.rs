//! `starter_ship_fire_shots` (#395): the fire in the hold as a player sees it, from the extinguisher,
//! the stair and the way in, small, grown and ignored (window runs). Direct: the box is told to have
//! ignited, and the player is placed.
use super::starter_ship::anchor;
use super::starter_ship_reactor::view;
use super::*;
use crate::starter_ship::hold_fire::HoldBlaze;
use crate::starter_ship::junction_box::{BoxChanged, BoxEventKind};

pub(super) fn shot_steps(s: &mut Vec<Step>, shot_step: &dyn Fn(&'static str) -> Step) {
    let junction = |w: &World| anchor(w, "junction_box_1") + DVec3::Y * 0.8;
    let tag = |s: &mut Vec<Step>, name: &'static str, secs: f64| {
        s.push(wait(secs));
        s.push(shot_step(name));
        s.push(wait(0.6));
        s.push(Box::new(move |w, _| {
            let f = w.resource::<HoldBlaze>();
            println!("FIRE {name}: {} squares, flames {:.1}, smoke {:.2}", f.flames.len(), f.total(), f.smoke);
            true
        }));
    };
    s.push(wait(3.0));
    s.push(view(|w| anchor(w, "extinguisher_use") + DVec3::Z * 1.5, junction));
    tag(s, "hold-before", 1.0);
    s.push(Box::new(|w, _| {
        let at = anchor(w, "junction_box_1");
        w.write_message(BoxChanged { event: BoxEventKind::Ignited, at });
        true
    }));
    tag(s, "fire-small", 3.0);
    tag(s, "fire-20s", 16.0);
    s.push(view(|w| anchor(w, "stair_foot"), junction));
    tag(s, "from-the-stair-30s", 6.0);
    s.push(view(|w| anchor(w, "extinguisher_use") + DVec3::Z * 1.5, junction));
    tag(s, "fire-60s", 28.0);
    s.push(view(|w| anchor(w, "stair_foot"), |w| anchor(w, "extinguisher") + DVec3::Y * 1.0));
    tag(s, "ignored-find-the-extinguisher", 30.0);
    s.push(Box::new(|w, c| {
        let f = w.resource::<HoldBlaze>();
        check(c, f.burning() && f.smoke > 0.8, format!("ignored: smoke {:.2}", f.smoke));
        true
    }));
}
