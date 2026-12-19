//! Crew trial over a real connection (#342, #345): two processes on loopback. The host flies
//! (thrust, roll, brake) while the guest walks to the pump panel on the moving ship and cycles the
//! pump mode with F (High, Low, Off, High). Each process checks what it can see: the host its
//! reactor's pump mode and the guest's pose aboard, the guest the host's news and its own pose.
//! Run by hand (two processes), see the #345 report:
//!   cargo dev --headless --net-host --crew-approach=healthy --scenario=crew_lan_host --out=<dir>/host
//!   cargo dev --headless --net-connect=127.0.0.1:17441 --slot=2 --crew-approach=healthy --scenario=crew_lan_guest --out=<dir>/guest
use super::*;
use crate::crew_trial::pump::MODE_BOX;
use crate::crew_trial::rig::PUMP_PANEL_POS;
use crate::crew_trial::{CrewPoses, CrewTrial};
use crate::dev_area::reactor::ReactorSim;
use crate::items::Items;
use crate::net_live::Net;
use crate::ship::cabin_contains;
use crate::walker::EYE_HEIGHT;
use reactor_core::engine_room::PumpMode as RoomPump;

fn guest_aboard(w: &World) -> Option<DVec3> {
    w.resource::<CrewPoses>().aboard.iter().find(|p| p.0 != 1).map(|p| p.1)
}

pub(super) fn host_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    let dir = out_dir.to_path_buf();
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "host: wait for the guest aboard");
        }
        let ok = guest_aboard(w).is_some();
        if ok || c.t > 180.0 {
            check(c, ok, format!("host: a guest is aboard the trial ship after {:.1} s", c.t));
            end(w, c, String::new());
            return true;
        }
        false
    }));
    s.push(Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, "host: fly while the guest works the panel");
            for k in ["seen_low", "seen_high_after", "absent", "present", "after"] {
                c.v.insert(k, 0.0);
            }
        }
        if windowed && c.v.get("shot").is_none() && c.t >= 1.5 {
            c.v.insert("shot", 1.0);
            shot(w, c, &dir, windowed, "host-pilot-seat");
        }
        // Thrust, roll, brake: the cabin accelerates and turns under the guest.
        let ph = c.t % 9.0;
        keys(w, &[KeyCode::KeyW], ph < 3.0);
        keys(w, &[KeyCode::KeyQ], (3.0..5.0).contains(&ph));
        keys(w, &[KeyCode::KeyX], (5.0..8.0).contains(&ph));
        match guest_aboard(w) {
            Some(_) => *c.v.get_mut("present").unwrap() += 1.0,
            None => *c.v.get_mut("absent").unwrap() += 1.0,
        }
        let mode = w.resource::<ReactorSim>().room.pump().mode();
        if mode == RoomPump::Low && c.v["seen_low"] == 0.0 {
            c.v.insert("seen_low", c.t);
            println!("host: pump mode Low at {:.1} s", c.t);
        }
        if c.v["seen_low"] > 0.0 && mode == RoomPump::High && c.v["seen_high_after"] == 0.0 {
            c.v.insert("seen_high_after", c.t);
            println!("host: pump mode High again at {:.1} s", c.t);
        }
        let done = c.v["seen_high_after"] > 0.0 && c.t > c.v["seen_high_after"] + 10.0;
        if done || c.t > 150.0 {
            keys(w, &[KeyCode::KeyW, KeyCode::KeyQ, KeyCode::KeyX], false);
            check(c, c.v["seen_low"] > 0.0, "host: the guest's panel press set the host's pump to Low".into());
            check(c, c.v["seen_high_after"] > 0.0, "host: and back to High".into());
            let (p, a) = (c.v["present"], c.v["absent"]);
            check(c, a / (p + a).max(1.0) < 0.02, format!("host: the guest stays aboard under thrust and roll ({a} of {} ticks without a fresh pose)", p + a));
            let v = ship_vel(w).length();
            end(w, c, format!("speed {v:.1} m/s"));
            return true;
        }
        false
    }));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "host: retry");
            c.v.insert("g0", w.resource::<CrewTrial>().generation as f64);
            tap(w, KeyCode::F5);
        }
        let g = w.resource::<CrewTrial>().generation as f64;
        let back = guest_aboard(w).is_some();
        if (g > c.v["g0"] && back && c.t > 2.0) || c.t > 10.0 {
            check(c, g > c.v["g0"], format!("host: F5 starts attempt {g}"));
            check(c, back, "host: the guest is aboard the new attempt".into());
            end(w, c, String::new());
            return true;
        }
        false
    }));
}

/// Stand in front of the panel, 0.5 m back from its face (ship-local, m).
fn stand_point() -> DVec3 {
    PUMP_PANEL_POS - DVec3::X * 0.5
}

pub(super) fn guest_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "guest: board the host's ship");
        }
        let proxy = w.resource::<Net>().proxy_of(1);
        let aboard = proxy.is_some() && with_player(w, |p| p.ship) == proxy;
        if aboard || c.t > 120.0 {
            check(c, aboard, format!("guest: aboard the host's ship after {:.1} s", c.t));
            c.v.insert("ymin", f64::MAX);
            c.v.insert("left", 0.0);
            end(w, c, String::new());
            return true;
        }
        false
    }));
    let watch = |w: &mut World, c: &mut Ctx| {
        let proxy = w.resource::<Net>().proxy_of(1);
        // The host ends its script and leaves: its ship goes, and the walker with it is put
        // back into the planet frame. Only the time with a host counts.
        if proxy.is_none() {
            c.v.insert("host_gone", 1.0);
            return;
        }
        let (pos, ship) = with_player(w, |p| (p.w.pos, p.ship));
        if (ship != proxy || !cabin_contains(pos, 0.1)) && c.v["left"] == 0.0 {
            c.v.insert("left", 1.0);
            println!("guest: left the cabin? in phase '{}' at {:.2} s: aboard proxy {}, pos {pos:.2}", c.phase, c.t, ship == proxy);
        }

        let y = c.v["ymin"].min(pos.y);
        c.v.insert("ymin", y);
    };
    s.push(Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, "guest: walk to the panel");
        }
        watch(w, c);
        let pos = with_player(w, |p| p.w.pos);
        let d = stand_point() - pos;
        let h = DVec3::new(d.x, 0.0, d.z);
        let there = h.length() < 0.3;
        if !there {
            with_player(w, |p| {
                p.w.forward = h.normalize();
                p.pitch = 0.0;
            });
        }
        keys(w, &[KeyCode::KeyW], !there && c.t < 30.0);
        if there || c.t > 30.0 {
            keys(w, &[KeyCode::KeyW], false);
            check(c, there, format!("guest: at the panel after {:.1} s of walking on the moving ship", c.t));
            end(w, c, String::new());
            return true;
        }
        false
    }));
    // Look at PUMP MODE and press F until the host's news says each next mode.
    for (i, (want, name)) in [(item_core::wire::PumpMode::Low, "guest: F at PUMP MODE, High to Low"), (item_core::wire::PumpMode::Off, "guest: F, Low to Off"), (item_core::wire::PumpMode::High, "guest: F, Off to High")].into_iter().enumerate() {
        let dir = out_dir.to_path_buf();
        s.push(Box::new(move |w, c| {
            if c.t == 0.0 {
                begin(w, c, name);
                c.v.insert("pressed", 0.0);
            }
            watch(w, c);
            let target = PUMP_PANEL_POS + MODE_BOX.offset;
            with_player(w, |p| {
                let d = target - (p.w.pos + DVec3::Y * EYE_HEIGHT);
                let h = DVec3::new(d.x, 0.0, d.z);
                p.w.forward = h.normalize();
                p.pitch = d.y.atan2(h.length());
            });
            // One press after the look has settled; a press again only if nothing came back.
            if c.t >= 0.3 + c.v["pressed"] * 2.0 && c.v["pressed"] < 3.0 {
                tap(w, KeyCode::KeyF);
                *c.v.get_mut("pressed").unwrap() += 1.0;
            }
            if i == 0 && windowed && (0.2..0.22).contains(&c.t) {
                shot(w, c, &dir, windowed, "guest-panel-before");
            }
            let now = w.resource::<Items>().reactor.map(|r| r.pump_mode);
            if i == 0 && windowed && now == Some(want) {
                shot(w, c, &dir, windowed, "guest-panel-after");
            }
            if now == Some(want) || c.t > 8.0 {
                check(c, now == Some(want), format!("{name}: the host reports {now:?} after {:.2} s, {} press(es)", c.t, c.v["pressed"]));
                end(w, c, String::new());
                return true;
            }
            false
        }));
    }
    s.push(Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, "guest: ride along");
        }
        watch(w, c);
        if c.t > 20.0 || c.v.get("host_gone").is_some() {
            check(c, c.v["left"] == 0.0, format!("guest: stayed in the host's cabin the whole time (lowest foot {:.2} m)", c.v["ymin"]));
            end(w, c, String::new());
            return true;
        }
        false
    }));
}
