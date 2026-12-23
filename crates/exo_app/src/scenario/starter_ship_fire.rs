//! `starter_ship_fire_shots` (#395): junction box 1 and the fire in the hold as a player sees them:
//! the blow, the hot box, the fire small, grown and ignored, and the soot after it (window runs).
//! Direct: the blow, the engines' load on the parked ship, the spray, and where the player stands.
use super::starter_ship::anchor;
use super::starter_ship_crew::until;
use super::starter_ship_reactor::view;
use super::*;
use crate::crew_trial::TrialPower;
use crate::starter_ship::box_blows::BoxBlow;
use crate::starter_ship::hold_fire::HoldBlaze;
use crate::starter_ship::hold_spray::HoldSpray;
use crate::starter_ship::junction_box::{BoxChanged, BoxEventKind, JunctionBox};
use reactor_core::box_damage::Blow;

pub(super) fn shot_steps(s: &mut Vec<Step>, shot_step: &dyn Fn(&'static str) -> Step) {
    let junction = |w: &World| anchor(w, "junction_box_1") + DVec3::Y * 0.8;
    let before_box = |w: &World| anchor(w, "junction_box_1_use") + DVec3::new(0.5, 0.0, 0.3);
    let by_extinguisher = |w: &World| anchor(w, "extinguisher_use") + DVec3::Z * 1.5;
    // Between the stair and the ramp, with the whole hold ahead.
    let far = |w: &World| anchor(w, "cargo_bay") + DVec3::Z * 1.5;
    let tag = |s: &mut Vec<Step>, name: &'static str, secs: f64| {
        s.push(wait(secs));
        s.push(shot_step(name));
        s.push(wait(0.6));
        s.push(Box::new(move |w, _| {
            let (f, b) = (w.resource::<HoldBlaze>(), w.resource::<JunctionBox>());
            println!("FIRE {name}: {} squares, flames {:.1}, smoke {:.2}, box {:.2}, heat {:.2}", f.flames.len(), f.total(), f.smoke, b.condition, b.heat);
            true
        }));
    };
    let load = |w: &mut World| w.resource_mut::<TrialPower>().effort = 1.0;
    s.push(wait(3.0));
    s.push(view(before_box, junction));
    tag(s, "box-whole", 1.0);
    s.push(view(by_extinguisher, |w| anchor(w, "extinguisher") + DVec3::Y * 1.5));
    tag(s, "extinguisher-lamp", 1.0);
    s.push(view(before_box, junction));
    s.push(Box::new(|w, _| {
        let at = anchor(w, "junction_box_1");
        w.write_message(BoxBlow { blow: Blow::Case { mass: 60.0, speed: 3.0 }, at });
        true
    }));
    tag(s, "box-hit", 0.15);
    // The reminder of a damaged box, seen from the foot of the stair, and the same view at rest.
    s.push(view(by_extinguisher, junction));
    s.push(wait(1.5));
    s.push(Box::new(|w, _| {
        let at = anchor(w, "junction_box_1");
        w.write_message(BoxChanged { event: BoxEventKind::Sparked, at });
        true
    }));
    tag(s, "reminder", 0.1);
    tag(s, "reminder-over", 1.5);
    s.push(view(before_box, junction));
    s.push(until("the box is hot", 60.0, move |w, _| {
        load(w);
        w.resource::<JunctionBox>().heat > 0.8
    }));
    s.push(shot_step("box-hot"));
    s.push(until("the box burns", 60.0, move |w, _| {
        load(w);
        w.resource::<HoldBlaze>().burning()
    }));
    s.push(view(by_extinguisher, junction));
    tag(s, "fire-small", 3.0);
    tag(s, "fire-20s", 16.0);
    s.push(view(far, junction));
    tag(s, "from-the-stern-30s", 6.0);
    s.push(view(by_extinguisher, junction));
    tag(s, "fire-60s", 28.0);
    s.push(view(far, |w| anchor(w, "extinguisher") + DVec3::Y * 1.0));
    tag(s, "ignored-find-the-extinguisher", 30.0);
    s.push(Box::new(|w, c| {
        let f = w.resource::<HoldBlaze>();
        check(c, f.burning() && f.smoke > 0.8, format!("ignored: smoke {:.2}", f.smoke));
        true
    }));
    s.push(until("the fire is out", 60.0, |w, _| {
        let eye = anchor(w, "extinguisher_use") + DVec3::new(-0.7, 1.6, 1.25);
        let near = w.resource::<HoldBlaze>().flames.iter().map(|f| f.0).min_by(|a, b| a.distance(eye).total_cmp(&b.distance(eye)));
        if let Some(p) = near {
            w.write_message(HoldSpray { player: crate::items::LOCAL, eye, look: p + DVec3::Y * 0.3 - eye });
        }
        near.is_none()
    }));
    s.push(view(before_box, junction));
    tag(s, "box-after-the-fire", 1.0);
    s.push(until("the doused box is hot again", 30.0, move |w, _| {
        load(w);
        w.resource::<JunctionBox>().heat > 0.7
    }));
    s.push(shot_step("box-hot-again"));
    // The run ends with its last step: the picture has to be on disk by then.
    s.push(wait(3.0));
}
