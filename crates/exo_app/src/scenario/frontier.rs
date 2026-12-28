//! Spike frontier-port: the real walker goes to the port's places along the planned ways, and the
//! branches side by side as pictures (`frontier_shots`, windowed).
use super::*;
use crate::frontier::Port;
use bevy::math::DVec2;
use frontier_core::layout::built::EASY_MAX_DEG;
use frontier_core::town::{Act, Spot};

const PLACES: [(&str, Spot); 8] = [
    ("dock", Spot::Dock),
    ("canteen", Spot::Canteen),
    ("store", Spot::Store),
    ("workshop", Spot::Workshop),
    ("fog catcher", Spot::Catcher),
    ("shed", Spot::Shed),
    ("lookout", Spot::Lookout),
    ("last home", Spot::Home(7)),
];

/// Follows the way point by point with W held, like a player who looks where they go. Close at each
/// point: cutting a hairpin ends at the bank between its two legs.
fn go(name: &'static str, spot: Spot) -> Step {
    let mut way: Vec<DVec2> = Vec::new();
    let mut i = 0;
    let mut len = 0.0;
    Box::new(move |w, c| {
        if way.is_empty() {
            let port = w.resource::<Port>();
            let l = port.layout();
            // From the pad's edge: the ship stands in its middle.
            let to = port.stage.spot(spot);
            let from = l.pad.at + (to - l.pad.at).normalize() * (l.pad.r - 1.0);
            way = port.built().walk_to(from, to, EASY_MAX_DEG).expect("the plan says one can walk there");
            len = way.windows(2).map(|p| p[0].distance(p[1])).sum();
            let at = port.world(way[0], 0.0);
            place_walker(w, at);
            keys(w, &[KeyCode::KeyW], true);
            return false;
        }
        let p = player_world(w);
        let port = w.resource::<Port>();
        let q = port.plan_at(p);
        while i + 1 < way.len() && q.distance(way[i]) < 0.8 {
            i += 1;
        }
        let there = q.distance(*way.last().expect("way")) < 1.6;
        let target = port.world(way[i], 0.0);
        // Twice the plain walking time, then it counts as stuck.
        if !there && c.t < 4.0 + 2.0 * len / 5.0 {
            face_towards(w, target);
            return false;
        }
        keys(w, &[KeyCode::KeyW], false);
        let left = q.distance(*way.last().expect("way"));
        check(c, there, format!("frontier: {name}, {len:.0} m of way in {:.1} s, {left:.1} m left{}", c.t, if there { String::new() } else { format!(", stuck at {:.0} {:.0}", q.x, q.y) }));
        true
    })
}

pub fn walk_steps(s: &mut Vec<Step>) {
    s.push(Box::new(|w, c| c.t > 30.0 || w.contains_resource::<Port>()));
    for (name, spot) in PLACES {
        s.push(go(name, spot));
        s.push(wait(0.3));
    }
    s.push(Box::new(|w, c| {
        let mut port = w.resource_mut::<Port>();
        let n = port.noticed.len();
        port.act(Act::ShutTap);
        port.leave_and_return();
        let ok = !port.town.tap_open && port.town.day >= 10;
        check(c, n > 0, format!("frontier: the walker noticed things on the way ({n} lines kept)"));
        check(c, ok, "frontier: an act and a trip away reach the town".into());
        true
    }));
}

/// A free camera at plan point `from`, `up` metres over the ground, looking at `to`.
fn camera(w: &mut World, from: DVec2, up: f64, to: DVec2, to_up: f64) {
    let port = w.resource::<Port>();
    let g = &port.built().ground;
    let (eye, at) = (port.world(from, g.height(from) + up), port.world(to, g.height(to) + to_up));
    let look = walker_core::look_rot((at - eye).normalize(), port.up(from));
    w.resource_mut::<crate::view::ViewState>().look = Some((eye, look));
}

/// Coming in to land: `back` metres behind the pad, the plaza ahead.
fn arrival(back: f64, up: f64) -> Step {
    Box::new(move |w, _| {
        let l = w.resource::<Port>().layout();
        let ahead = (l.plaza.at - l.pad.at).normalize();
        let from = (l.pad.at - ahead * back).clamp(DVec2::splat(-165.0), DVec2::splat(165.0));
        camera(w, from, up, l.plaza.at, 6.0);
        true
    })
}

/// Standing `off` metres in front of a place's door, looking at it.
fn before(spot: Spot, off: f64) -> Step {
    Box::new(move |w, _| {
        let port = w.resource::<Port>();
        let door = port.stage.spot(spot);
        let b = port.layout().buildings.iter().min_by(|a, b| a.at.distance(door).total_cmp(&b.at.distance(door))).expect("a building");
        let (from, to) = (door + b.axes().1 * off + b.axes().0 * off * 0.5, b.at);
        camera(w, from, 1.7, to, 1.8);
        true
    })
}

fn at_hour(hour: f64) -> Step {
    Box::new(move |w, _| {
        let pl = planet(w);
        let up = w.resource::<Port>().up(DVec2::ZERO);
        if let Some(t) = crate::home_run::look::clock_for_hour(w, &pl, up, hour) {
            *w.resource_mut::<crate::daynight::DayClock>() = crate::daynight::DayClock { t, rate: 0.0 };
        }
        true
    })
}

pub fn shot_steps(s: &mut Vec<Step>, shot_step: &dyn Fn(&'static str) -> Step) {
    s.push(Box::new(|w, c| c.t > 30.0 || w.contains_resource::<Port>()));
    let mut view = |cam: Step, tag: &'static str| {
        s.push(cam);
        s.push(wait(1.5));
        s.push(shot_step(tag));
        s.push(wait(0.7));
    };
    view(at_hour(12.0), "from-the-seat");
    view(arrival(70.0, 38.0), "arrival");
    view(arrival(18.0, 9.0), "over-the-pad");
    view(before(Spot::Shed, 9.0), "shed-on-foot");
    let branches: [(&'static str, &'static str, &'static [Act]); 5] = [
        ("leave", "leave-night", &[]),
        ("shut", "shut-night", &[Act::ShutTap]),
        ("letgo", "letgo-night", &[Act::AskLamplighter, Act::ShutTap]),
        ("widen", "widen-night", &[Act::WidenCatcher]),
        ("lantern", "lantern-night", &[Act::AskLamplighter, Act::WidenCatcher]),
    ];
    for (day, night, acts) in branches {
        s.push(at_hour(12.0));
        s.push(Box::new(move |w, _| {
            let mut port = w.resource_mut::<Port>();
            port.start_over();
            acts.iter().for_each(|&a| port.act(a));
            port.leave_and_return();
            true
        }));
        s.push(arrival(70.0, 38.0));
        s.push(wait(1.5));
        s.push(Box::new(move |w, _| {
            println!("{day}: {}", crate::frontier::lump_report(w));
            true
        }));
        s.push(shot_step(day));
        s.push(wait(0.7));
        s.push(at_hour(20.0));
        s.push(wait(1.5));
        s.push(shot_step(night));
        s.push(wait(0.7));
        if matches!(day, "leave" | "lantern") {
            s.push(at_hour(if day == "leave" { 9.5 } else { 19.5 }));
            s.push(before(if day == "leave" { Spot::Dock } else { Spot::Canteen }, 7.5));
            s.push(wait(1.5));
            s.push(shot_step(if day == "leave" { "leave-dock-queue" } else { "lantern-canteen" }));
            s.push(wait(0.7));
        }
    }
}
