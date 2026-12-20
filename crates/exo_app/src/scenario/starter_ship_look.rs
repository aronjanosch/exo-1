//! Integration's quick look at the starter-ship trial (#373): a few eye-height shots from fixed
//! spots, windowed only (headless it only walks the setup). The full review tour is `starter_ship_tour`.
use super::starter_ship::anchor;
use super::*;

fn stand_at(name: &'static str, at: impl Fn(&World) -> DVec3 + Send + Sync + 'static, look: impl Fn(&World) -> DVec3 + Send + Sync + 'static, inside: bool) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            let (p, l) = (at(w), look(w));
            let f = ship_frame_of(w);
            let e = ship_e(w);
            with_player(w, |pl| {
                pl.seated = false;
                if inside {
                    pl.ship = Some(e);
                    pl.w.pos = p + DVec3::Y * 0.05;
                } else {
                    pl.ship = None;
                    pl.w.pos = f.to_world(p + DVec3::Y * 0.1);
                }
                pl.w.halt();
            });
            if !inside {
                let pos = player_world(w);
                place_walker(w, pos);
            }
            face_towards(w, f.to_world(l));
        }
        if c.t >= 1.5 {
            end(w, c, "placed".into());
            return true;
        }
        false
    })
}

pub(super) fn look_steps(s: &mut Vec<Step>, shot_step: &dyn Fn(&'static str) -> Step) {
    s.push(wait(2.0));
    s.push(shot_step("apron-start"));
    s.push(wait(0.5));
    s.push(stand_at("ramp foot", |w| {
        let h = w.resource::<crate::starter_ship::StarterShip>().geo.anchor("ramp_hinge");
        h.at + h.forward * (h.size.y + 2.5) - DVec3::Y * h.at.y
    }, |w| anchor(w, "cargo_bay") + DVec3::Y * 1.5, false));
    s.push(shot_step("ramp-foot"));
    s.push(wait(0.5));
    s.push(stand_at("stair foot", |w| anchor(w, "cargo_bay") + DVec3::new(-1.5, 0.0, 3.0), |w| anchor(w, "stair_top") + DVec3::Y * 1.0, true));
    s.push(shot_step("stair"));
    s.push(wait(0.5));
    s.push(stand_at("mess", |w| anchor(w, "mess") + DVec3::X * 1.5, |w| anchor(w, "window_mess"), true));
    s.push(shot_step("mess-window"));
    s.push(wait(0.5));
    s.push(stand_at("bridge", |w| anchor(w, "seat_stand"), |w| anchor(w, "window_bridge"), true));
    s.push(shot_step("bridge"));
    s.push(wait(0.5));
    s.push(wait(1.0));
}
