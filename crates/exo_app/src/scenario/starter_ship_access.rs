//! The starter-ship trial on the path a player takes (#375): no scenario licence grant (lib.rs
//! leaves this scenario out of `grant_starting_licences`), so the helm must open by the trial's
//! own rule. Twice: with an empty profile, then after a restart from a returning trial save that
//! also holds the jobs an older build left there (offered and one accepted). Each time the walker
//! goes from the spawn on foot through `Controls` to the helm and sits; the first time it also
//! flies. No licence notice, no job cue, no licence in any save.
use super::jobs_helpers::{gp, prompt};
use super::starter_ship::{anchor, go_to};
use super::*;
use crate::gameplay::{Gameplay, HOST};
use crate::savefile::{PendingLoad, SaveDir, SLOT};
use crate::starter_ship::StarterShip;
use gameplay_core::save::{Envelope, KernelState};
use gameplay_core::{Event as GEvent, TrackId};
use jobs_core::{JobEvent, JobState, Jobs};

const LICENCE_TRACK: &str = "licence_flight";

fn licence_in(g: &Gameplay) -> i64 {
    g.progress.value(&g.kernel, &TrackId::new(LICENCE_TRACK), Some(HOST)).unwrap_or(0)
}

/// Notices a player of the trial must not see: the licence trap and the older jobs.
fn unrelated_notices(g: &Gameplay) -> Vec<String> {
    let pending = g.notices.len();
    let mut out: Vec<String> = g.shown.iter().map(|l| l.key.clone()).filter(|k| k.starts_with("notice.licence") || k.starts_with("notice.job") || k.starts_with("notice.refused")).collect();
    if pending > 0 {
        out.push(format!("{pending} pending"));
    }
    out
}

/// The cues that would lead the player to an older job: a tracked job, the nav arrow, counter offers.
fn job_cues(g: &Gameplay) -> String {
    let offers: usize = g.jobs_content.givers.keys().map(|k| g.offers_of(k).len()).sum();
    let active = g.jobs.active().count();
    format!("tracked {:?}, arrow {:?}, counter offers {offers}, active jobs {active}, readout {:?}", g.tracked, g.arrow.as_ref().map(|a| &a.name), g.readout)
}

fn no_job_cues(g: &Gameplay) -> bool {
    let offers: usize = g.jobs_content.givers.keys().map(|k| g.offers_of(k).len()).sum();
    g.tracked.is_none() && g.arrow.is_none() && offers == 0 && g.jobs.active().count() == 0 && !g.readout.contains("counter")
}

/// From the spawn on the apron up the ramp and the stair to the helm's stand spot; `close_ramp`
/// raises the ramp from the stern panel on the way (needed for lift-off).
fn walk_to_helm(s: &mut Vec<Step>, close_ramp: bool) {
    super::starter_ship_mech::lower_from_outside(s, "access: apron to the ramp post");
    s.push(go_to("access: to the ramp foot", |w| {
        let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
        h.at + h.forward * (h.size.y + 0.8) - DVec3::Y * h.at.y
    }, 0.6));
    s.push(go_to("access: up the ramp", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    if close_ramp {
        super::starter_ship_mech::close_from_inside(s, "access: to the stern panel");
    }
    s.push(go_to("access: to the stair", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("access: up the stair", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("access: to the mess", |w| anchor(w, "mess"), 0.7));
    s.push(go_to("access: to the helm", |w| anchor(w, "seat_stand"), 0.4));
}

/// At the stand spot: the prompt offers the seat without a licence note, F seats the player.
fn sit_at_helm(s: &mut Vec<Step>, tag: &'static str) {
    s.push(wait(0.3));
    s.push(Box::new(move |w, c| {
        let p = prompt(w);
        println!("{tag}: prompt at the helm '{p}'");
        check(c, p.contains("sit") && !p.contains("licence"), format!("{tag}: the seat is offered without a licence note ('{p}')"));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(move |w, c| {
        let seated = with_player(w, |p| p.seated);
        let piloted = with_ship(w, |s| s.piloted);
        check(c, seated && piloted, format!("{tag}: seated {seated}, ship piloted {piloted}"));
        let g = gp(w);
        check(c, licence_in(g) == 0, format!("{tag}: no licence was granted to sit ({})", licence_in(g)));
        let bad = unrelated_notices(g);
        check(c, bad.is_empty(), format!("{tag}: no licence or job notices ({bad:?})"));
        check(c, no_job_cues(g), format!("{tag}: no cue to an older job ({})", job_cues(g)));
        true
    }));
}

fn ship_agl(w: &mut World) -> f64 {
    let o = ship_frame_of(w).origin;
    planet(w).above_ground(o)
}

/// The written save of the trial: its folder is the trial's own, and it holds no licence.
fn check_save(w: &mut World, c: &mut Ctx, tag: &str) -> Option<Envelope> {
    if let Err(e) = crate::savefile::save_now(w) {
        check(c, false, format!("{tag}: save written ({e})"));
        return None;
    }
    let dir = w.resource::<SaveDir>().0.clone();
    let text = crate::savefile::read_slot(&dir, SLOT).ok().flatten();
    let env = text.as_deref().and_then(|t| Envelope::from_json(t).ok());
    let kernel = env.as_ref().and_then(|e| KernelState::load(e).ok().flatten());
    let g = gp(w);
    let licence = kernel.map(|k| k.progress.value(&g.kernel, &TrackId::new(LICENCE_TRACK), Some(HOST)).unwrap_or(0));
    let trial_dir = dir.file_name().is_some_and(|n| n == "trial-starter_ship");
    check(c, trial_dir && licence == Some(0), format!("{tag}: save in {} (trial folder {trial_dir}), licence in it {licence:?}", dir.display()));
    env
}

pub(super) fn access_steps(s: &mut Vec<Step>) {
    s.push(Box::new(|w, c| {
        begin(w, c, "access: empty profile");
        let dir = w.resource::<SaveDir>().0.clone();
        let empty = crate::savefile::read_slot(&dir, SLOT).ok().flatten().is_none();
        let outside = with_player(w, |p| p.ship.is_none() && !p.seated);
        let licence = licence_in(gp(w));
        check(c, empty && outside && licence == 0, format!("start: empty profile {empty}, player outside {outside}, licence {licence}"));
        println!("access start: {}", job_cues(gp(w)));
        true
    }));
    walk_to_helm(s, true);
    sit_at_helm(s, "empty profile");
    s.push(hold_until("access: lift off (Space)", &[KeyCode::Space], 8.0, |w| ship_agl(w) > 8.0));
    s.push(Box::new(|w, c| {
        let agl = ship_agl(w);
        check(c, agl > 8.0, format!("access: flies without the licence ({agl:.1} m above ground)"));
        true
    }));
    s.push(hold_until("access: descend (Ctrl)", &[KeyCode::ControlLeft], 30.0, |w| with_ship(w, |s| s.grounded) || ship_agl(w) < 0.3));
    s.push(wait(3.0));
    s.extend(super::starter_ship::tap_f("access: stand after landing", false));
    s.push(Box::new(|w, c| {
        let bad = unrelated_notices(gp(w));
        check(c, bad.is_empty(), format!("access: after the flight no licence or job notices ({bad:?})"));
        let Some(mut env) = check_save(w, c, "empty profile") else { return true };
        // A returning profile: this run's save plus what an older trial build left in it, the
        // courier offers and an accepted job (#375: they reached the player at the start).
        let g = gp(w);
        let mut jobs = Jobs::default();
        let mut legacy = Vec::new();
        for t in g.jobs_content.templates.values().filter(|t| t.record.giver.is_some() && t.record.trial_pay.is_none()) {
            if let Some(id) = jobs.offer_fixed(&t.record) {
                legacy.push((id, t.record.exam.is_some()));
            }
        }
        // A courier job, accepted (an exam would fill the seat by itself).
        if let Some((id, _)) = legacy.iter().find(|(_, exam)| !exam) {
            let ev = GEvent::new(HOST, 1, JobEvent::OfferAccepted { job: *id });
            let r = jobs.apply_job(&g.jobs_content, &g.kernel, &g.progress, &ev);
            check(c, r.is_ok(), format!("returning fixture: an older job accepted ({:?})", r.err()));
        }
        let active = jobs.active().count();
        jobs.save(&mut env);
        let dir = w.resource::<SaveDir>().0.clone();
        let written = crate::savefile::write_slot(&dir, SLOT, &env.to_json()).is_ok();
        let back = crate::savefile::read_slot(&dir, SLOT).ok().flatten().and_then(|t| Envelope::from_json(&t).ok());
        check(c, written && back.is_some() && active == 1, format!("returning fixture: {} older jobs, {active} active, written {written}", legacy.len()));
        end(w, c, format!("legacy jobs in the returning save {}", legacy.len()));
        if let Some(env) = back {
            w.insert_resource(PendingLoad(env));
        }
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        begin(w, c, "access: returning profile");
        let loaded = !w.contains_resource::<PendingLoad>();
        let g = gp(w);
        let any_legacy = g.jobs.all().any(|j| j.state == JobState::Active || j.state == JobState::Offered);
        check(c, loaded && !any_legacy, format!("returning: loaded {loaded}, older jobs hidden from the trial {} ({})", !any_legacy, job_cues(g)));
        // Back to the spawn (a direct state change, reported): the ship stays where it landed.
        let geo = w.resource::<StarterShip>().geo.clone();
        let start = geo.anchor("player_start");
        let f = ship_frame_of(w);
        with_player(w, |p| p.seated = false);
        place_walker(w, f.to_world(start.at));
        face_towards(w, f.to_world(start.at + start.forward * 5.0));
        println!("returning: walker put back at the spawn (direct state change)");
        true
    }));
    s.push(wait(1.0));
    walk_to_helm(s, false);
    sit_at_helm(s, "returning profile");
    s.extend(super::starter_ship::tap_f("access: stand (returning)", false));
    s.push(Box::new(|w, c| {
        let _ = check_save(w, c, "returning profile");
        let shown: Vec<String> = gp(w).shown.iter().map(|l| l.key.clone()).collect();
        end(w, c, format!("notices shown in the whole run {shown:?}"));
        true
    }));
}
