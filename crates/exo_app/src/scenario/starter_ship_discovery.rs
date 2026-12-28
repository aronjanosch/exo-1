//! #426. Run two --offscreen --perf processes on the same world, one with
//! --net-host --scenario=starter_ship_delivery_discovery_host, the other with
//! --net-connect=127.0.0.1:17441 --slot=2 --scenario=starter_ship_delivery_discovery_guest.
//! Only the approach and the walk to the workstations are staged. Neither process
//! edits receiver state, chart state, display focus, or the other player's pose.
use super::cargo::{look_at, walker_in_cabin};
use super::starter_ship::{anchor, tap_f};
use super::starter_ship_crew::{GUEST, HOST, until, world_of};
use super::*;
use crate::discovery::{CrewMap, Sensors};
use crate::displays::{ActiveDisplay, DisplayPanel, Panels, aim_at, world_point_of};
use crate::starter_ship::bridge_furniture::{CHAIR, EXIT, EYE};
use crate::starter_ship::command_chair::{CommandChair, HANDLE};
use crate::starter_ship::discovery_bridge::{CHART, SCOPE};
use crate::starter_ship::wreck::wreck;
use display_core::PanelId;

fn open(s: &mut Vec<Step>, id: PanelId) {
    let (standing, aim) = if id == CHART {
        (EXIT, CHAIR + HANDLE)
    } else {
        (DVec3::new(2.36, 4.10, -10.75), DVec3::new(2.36, 5.45, -11.94))
    };
    s.push(Box::new(move |w, c| {
        walker_in_cabin(w, standing + DVec3::Y * 0.02);
        let target = ship_frame_of(w).to_world(aim);
        look_at(w, target);
        c.report.push(format!("DIRECT: walker by station at {standing:?}"));
        true
    }));
    s.push(wait(0.5));
    s.push(interact());
    s.push(until("F opens the intended display", 3., move |w, _| {
        let correct = w.resource::<ActiveDisplay>().using().and_then(|e| w.get::<DisplayPanel>(e)).is_some_and(|screen| screen.id == id);
        correct && (id != CHART || (w.resource::<CommandChair>().occupied() && with_player(w, |p| !p.seated && (p.w.pos + DVec3::Y * crate::walker::EYE_HEIGHT).distance(EYE) < 0.01)))
    }));
}

fn interact() -> Step {
    Box::new(|w, _| { tap(w, KeyCode::KeyF); true })
}

fn press(key: &'static str) -> Step {
    // Wait for the visible control, then issue one normal mouse-down/up pair. Retrying
    // a toggle when the network is slow could undo a successful action.
    until(key, 5., move |w, _| {
        let Some(screen) = w.resource::<ActiveDisplay>().using().and_then(|e| w.get::<DisplayPanel>(e)) else { return false };
        let Some(panel) = w.resource::<Panels>().get(&screen.id) else { return false };
        if !panel.find(key).is_some_and(|widget| widget.widget.action().is_some()) { return false }
        let Some(target) = world_point_of(w, screen, key, None) else { return false };
        aim_at(w, target);
        w.resource_mut::<Controls>().click = true;
        true
    })
}

fn click(s: &mut Vec<Step>, key: &'static str) {
    s.push(press(key));
    s.push(wait(0.24));
}

fn named(w: &World) -> bool {
    let chart = w.resource::<CrewMap>();
    chart.destination == Some(1) && chart.contacts.get(&1).is_some_and(|contact| contact.name == "ASH")
}

fn record(s: &mut Vec<Step>, shot: &dyn Fn(&'static str) -> Step, tag: &'static str) {
    s.push(wait(0.4));
    s.push(Box::new(move |w, c| {
        use crate::frame_cost::{FrameSpikes, percentile};
        if c.t == 0. {
            begin(w, c, tag);
            if let Some(mut frames) = w.get_resource_mut::<FrameSpikes>() {
                frames.all.clear();
                frames.keep_all = true;
            }
        }
        if c.t < 1.5 { return false }
        if let Some(mut frames) = w.get_resource_mut::<FrameSpikes>() {
            frames.keep_all = false;
            for (label, mut ms) in [
                ("frame", frames.all.iter().map(|f| f.dt_ms).collect::<Vec<_>>()),
                ("GPU wait", frames.all.iter().map(|f| f.cost.gpu_ms).collect::<Vec<_>>()),
            ] {
                ms.retain(|t| *t > 0.);
                ms.sort_by(f64::total_cmp);
                if !ms.is_empty() {
                    c.report.push(format!("{tag}: {label} n {}, p50 {:.2}, p95 {:.2} ms", ms.len(), percentile(&ms, 0.5), percentile(&ms, 0.95)));
                }
            }
        }
        let map = w.resource::<CrewMap>();
        let rx = w.resource::<Sensors>();
        let note = format!("returns {}, radar {}, course {:?}, mark {:?}", rx.returns.len(), rx.warning, map.destination, map.contacts.get(&1));
        end(w, c, note);
        true
    }));
    s.push(shot(tag));
    s.push(wait(0.6));
}

pub(super) fn steps(s: &mut Vec<Step>, shot: &dyn Fn(&'static str) -> Step, host: bool) {
    s.push(until("crew joined", 90., move |w, _| world_of(w, if host { GUEST } else { HOST }).is_some()));
    s.push(Box::new(move |w, c| {
        let site = wreck(w.resource::<PlanetRes>()).expect("Ridge wreck");
        if host {
            let e = ship_e(w);
            w.get_mut::<Position>(e).unwrap().0 = site.pos + site.rot * DVec3::new(23., 80., 180.);
            w.get_mut::<Rotation>(e).unwrap().0 = site.rot.as_quat();
            c.report.push("DIRECT: parked stand-off over the wreck approach, ship bow inside scan cone".into());
        }
        if let Some(mut sun) = w.get_resource_mut::<crate::daynight::Sun>() {
            sun.fixed = Some(site.rot * DVec3::new(-0.6, 0.7, 0.4).normalize());
        }
        true
    }));
    s.push(until("on approach with a passive distress bearing", 30., |w, _| {
        let site = wreck(w.resource::<PlanetRes>()).unwrap();
        ship_frame_of(w).origin.distance(site.pos) < 250.
            && w.resource::<Sensors>().returns.get(&1).is_some_and(|r| !r.stale && !r.confirmed)
    }));
    s.push(Box::new(move |w, c| {
        let side = if host { -1. } else { 1. };
        walker_in_cabin(w, DVec3::new(side * 0.35, 4.12, -8.35));
        let aim = ship_frame_of(w).to_world(DVec3::new(side * 0.20, 5.12, -10.9));
        look_at(w, aim);
        c.report.push("DIRECT: standing in the open bridge threshold".into());
        true
    }));
    record(s, shot, "approach");
    open(s, if host { CHART } else { SCOPE });
    if !host {
        click(s, "select/1");
        click(s, "mark");
    }
    s.push(until("guest shared the rough bearing", 30., |w, _| w.resource::<CrewMap>().contacts.get(&1).is_some_and(|c| !c.confirmed)));
    record(s, shot, "bearing");
    if host {
        for key in ["select/1", "name", "key/A", "key/S", "key/H", "save", "course"] { click(s, key); }
    }
    s.push(until("crew sees ASH as the shared course", 30., |w, _| named(w)));
    record(s, shot, "course");
    if !host { click(s, "scan"); }
    s.push(until("pulse confirms wreck and blanks passive reception", 10., |w, _| {
        let rx = w.resource::<Sensors>();
        rx.blank_s > 0. && rx.returns.get(&1).is_some_and(|c| c.confirmed)
    }));
    s.push(wait(0.4));
    s.push(shot("pulse"));
    s.push(until("passive listening restored", 8., |w, _| w.resource::<Sensors>().blank_s <= 0.));
    if !host { click(s, "mark"); }
    s.push(until("fix replaced bearing and preserved name and course", 15., |w, _| named(w) && w.resource::<CrewMap>().contacts[&1].confirmed));
    record(s, shot, "fix");
    s.push(interact());
    s.push(until("release workstation in the aisle", 3., move |w, _| {
        w.resource::<ActiveDisplay>().using().is_none() && !w.resource::<CommandChair>().occupied() &&
            with_player(w, |p| !p.seated && (!host || p.w.pos.distance(EXIT) < 0.18))
    }));
    s.push(wait(0.3));
    if host {
        s.push(Box::new(|w, c| {
            let place = anchor(w, "seat_stand");
            walker_in_cabin(w, place + DVec3::Y * 0.02);
            let seat = anchor(w, "seat");
            let target = ship_frame_of(w).to_world(seat + DVec3::Y * 0.7);
            look_at(w, target);
            c.report.push("DIRECT: host standing at helm".into());
            true
        }));
        s.push(wait(0.3));
        s.extend(tap_f("host takes the helm", true));
        // The drive is already released. Its in-flight refusal exercises a real
        // notification alongside the new course label in the handoff view.
        s.push(Box::new(|w, _| { tap(w, KeyCode::KeyR); true }));
        s.push(until("captain course at helm", 3., |w, _| w.resource::<crate::crew_hud::CrewHud>().nav.as_ref().is_some_and(|n| n.label.contains("ASH"))));
    } else {
        s.push(until("host has cleared the chair", 8., |w, _| {
            world_of(w, HOST).is_some_and(|pos| ship_frame_of(w).to_local(pos).z < -10.25)
        }));
        open(s, CHART);
    }
    record(s, shot, "handoff");
    if host {
        // Keep the pilot in the guest's view while command checks the shoulder and side instruments.
        s.push(wait(5.5));
    } else {
        for (key, name) in [(KeyCode::AltLeft, "pilot"), (KeyCode::KeyA, "radio"), (KeyCode::KeyD, "systems")] {
            s.push(Box::new(move |w, _| { keys(w, &[key], true); true }));
            s.push(wait(0.65));
            s.push(shot(name));
            s.push(wait(0.5));
            s.push(Box::new(move |w, _| { keys(w, &[key], false); true }));
        }
        s.push(Box::new(|w, _| { tap(w, KeyCode::Escape); true }));
        s.push(until("guest leaves command with ESC", 3., |w, _| {
            !w.resource::<CommandChair>().occupied() && with_player(w, |p| !p.seated && p.w.pos.distance(EXIT) < 0.18)
        }));
    }
}
