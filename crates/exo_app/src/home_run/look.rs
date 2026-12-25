//! `home_run_look`: fixed camera views over the home-run places, written to `--out` as
//! `shot-NN-<id>.png`, so a change of the port or relay is judged from the same spots before and after.
//! Views come from `content/home_run/views.json`; headless runs only check that they convert.
use super::anchors::PlaceFrame;
use crate::env::PlanetRes;
use crate::ring::Ring;
use crate::scenario::{check, place_walker, settle, wait, Ctx, Step};
use crate::terrain::Terrain;
use crate::view::ViewState;
use crate::warp::SystemRes;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use serde_json::Value;
use std::path::PathBuf;

/// Seconds the camera holds still before the shot, and the longest wait for terrain and models.
const HOLD_SECS: f64 = 1.5;
const SETTLE_LIMIT: f64 = 20.0;

#[derive(Clone, Debug)]
pub struct View {
    pub id: String,
    pub place: String,
    /// Place-frame position (east, north, up); ignored when `toward` is set.
    pub at: [f64; 3],
    pub look_at: [f64; 3],
    /// Instead of `at`: `dist_m` out from the place's origin along the ground towards another
    /// place (tangent frames differ by tens of degrees near the pole, so no frame offset can say this),
    /// `up_m` above the place's own ground level (the ground between may fall away or rise).
    pub toward: Option<Toward>,
    /// False hides the HUD for the shot.
    pub hud: bool,
    /// Seconds to hold before the shot (default `HOLD_SECS`); a screen in view needs frames to draw.
    pub hold_s: Option<f64>,
    pub fov_deg: Option<f64>,
    /// Local hour of the clock's sun (12 = noon); a fixed noon when absent.
    pub time_of_day: Option<f64>,
    /// A job template to accept before the shot (windowed runs), so the HUD has a tracked job to show.
    pub track: Option<String>,
    /// The player sits in the pilot seat for the shot: the HUD reads the bow, not the head.
    pub seat: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toward {
    pub place: String,
    pub dist_m: f64,
    pub up_m: f64,
}

pub fn parse_views(text: &str) -> Result<Vec<View>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let a3 = |v: &Value, what: String| -> Result<[f64; 3], String> {
        let a = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| format!("{what}: expected 3 numbers"))?;
        let n = |i: usize| a[i].as_f64().ok_or_else(|| format!("{what}: expected numbers"));
        Ok([n(0)?, n(1)?, n(2)?])
    };
    let mut out = Vec::new();
    let toward = |e: &Value, i: usize| -> Result<Option<Toward>, String> {
        let Some(t) = e.get("toward") else { return Ok(None) };
        let f = |k: &str| t[k].as_f64().ok_or_else(|| format!("views[{i}].toward.{k}: expected a number"));
        Ok(Some(Toward { place: t["place"].as_str().ok_or_else(|| format!("views[{i}].toward.place: expected text"))?.to_string(), dist_m: f("dist_m")?, up_m: f("up_m")? }))
    };
    for (i, e) in v.as_array().ok_or("views: expected a list")?.iter().enumerate() {
        out.push(View {
            id: e["id"].as_str().ok_or_else(|| format!("views[{i}].id: expected text"))?.to_string(),
            place: e["place"].as_str().ok_or_else(|| format!("views[{i}].place: expected text"))?.to_string(),
            toward: toward(e, i)?,
            hud: e["hud"].as_bool().unwrap_or(true),
            hold_s: e["hold_s"].as_f64(),
            at: if e.get("toward").is_some() { [0.0; 3] } else { a3(&e["at"], format!("views[{i}].at"))? },
            look_at: a3(&e["look_at"], format!("views[{i}].look_at"))?,
            fov_deg: e["fov_deg"].as_f64(),
            time_of_day: e["time_of_day"].as_f64(),
            track: e["track"].as_str().map(str::to_string),
            seat: e["seat"].as_bool().unwrap_or(false),
        });
    }
    Ok(out)
}

pub fn load_views() -> Vec<View> {
    let path = format!("{}/home_run/views.json", crate::content_dir());
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut views = parse_views(&text).unwrap_or_else(|e| panic!("{path}: {e}"));
    // `HOME_RUN_VIEWS=a,b` shoots only those views, for a quick second look.
    if let Ok(only) = std::env::var("HOME_RUN_VIEWS") {
        views.retain(|v| only.split(',').any(|id| id == v.id));
    }
    views
}

/// Camera position, rotation and the ground point under it, or None when the place is not on the planet.
fn pose_of(pl: &PlanetRes, v: &View) -> Option<(DVec3, DQuat)> {
    let f = PlaceFrame::of(pl, &v.place)?;
    let target = f.world_point(pl, DVec3::from_array(v.look_at));
    let (eye, up) = match &v.toward {
        None => (f.world_point(pl, DVec3::from_array(v.at)), f.up_at(pl, DVec3::from_array(v.at))),
        Some(t) => {
            let other = PlaceFrame::of(pl, &t.place)?.world_point(pl, DVec3::ZERO);
            let origin = f.world_point(pl, DVec3::ZERO);
            let up = f.up_at(pl, DVec3::ZERO);
            let d = other - origin;
            let dir = (d - up * d.dot(up)).normalize();
            let ground = (up * pl.radius + dir * t.dist_m).normalize();
            let level = (f.world_point(pl, DVec3::ZERO) - pl.centre).length() + t.up_m;
            (pl.centre + ground * level.max(pl.surface(ground) + 10.0), ground)
        }
    };
    let rot = walker_core::look_rot((target - eye).normalize(), up);
    Some((eye, rot))
}

/// Accepts the first open offer of `template`, as the counter's accept action would.
fn accept_offer(w: &mut World, template: &str) {
    let mut gp = w.resource_mut::<crate::gameplay::Gameplay>();
    let t = jobs_core::TemplateId::new(template);
    let Some(job) = gp.jobs.all().find(|j| j.template == t && j.state == jobs_core::JobState::Offered).map(|j| j.id) else {
        println!("home_run_look: no open offer of '{template}' to accept");
        return;
    };
    gp.push_job(crate::gameplay::HOST, jobs_core::JobEvent::OfferAccepted { job });
    gp.nav_hidden = false;
}

fn settled(w: &World) -> bool {
    w.resource::<Ring>().pending() == 0
        && w.get_resource::<Terrain>().is_none_or(|t| t.pending == 0)
        && w.get_resource::<crate::scatter::ScatterView>().is_none_or(|s| s.pending == 0)
}

/// Clock time that puts the sun at local `hour` over `ground`, as the planet-look time shots do.
pub(crate) fn clock_for_hour(w: &World, pl: &PlanetRes, ground: DVec3, hour: f64) -> Option<f64> {
    let recipe = &w.resource::<SystemRes>().0.planet(pl.id).recipe;
    let (ps, _) = w.resource::<crate::daynight::DayNightRes>().0.planet(recipe).ok()?;
    let from = w.resource::<crate::daynight::DayClock>().t;
    let to_star = daynight_core::to_star(w.resource::<SystemRes>().0.star.position(), pl.centre);
    ps.time_for_hour(ground, to_star, hour, from)
}

/// Marks a root UI node this scenario hid, so the next view can show it again.
#[derive(Component)]
struct HiddenForShot;

fn hide_hud(w: &mut World) {
    let mut q = w.query_filtered::<(Entity, &mut Visibility), (With<Node>, Without<ChildOf>, Without<UiTargetCamera>)>();
    let mut hidden = Vec::new();
    for (e, mut v) in q.iter_mut(w) {
        if *v != Visibility::Hidden {
            *v = Visibility::Hidden;
            hidden.push(e);
        }
    }
    for e in hidden {
        w.entity_mut(e).insert(HiddenForShot);
    }
}

fn show_hud(w: &mut World) {
    let mut q = w.query_filtered::<(Entity, &mut Visibility), With<HiddenForShot>>();
    let back: Vec<Entity> = q.iter_mut(w).map(|(e, mut v)| { *v = Visibility::Inherited; e }).collect();
    for e in back {
        w.entity_mut(e).remove::<HiddenForShot>();
    }
}

pub(crate) fn shoot(out: PathBuf, view: View, n: usize, windowed: bool) -> Step {
    Box::new(move |w, c: &mut Ctx| {
        let pl = w.resource::<PlanetRes>().clone();
        if c.t == 0.0 {
            show_hud(w);
            let Some((eye, rot)) = pose_of(&pl, &view) else {
                let line = format!("home_run_look {}: SKIP, no place '{}' on this planet", view.id, view.place);
                println!("{line}");
                c.report.push(line);
                c.v.insert("hr_skip", 1.0);
                return true;
            };
            check(c, eye.is_finite() && rot.is_finite(), format!("home_run_look {}: finite camera pose", view.id));
            if !windowed {
                return true;
            }
            let ground_dir = (eye - pl.centre).normalize();
            let hour = view.time_of_day.unwrap_or(12.0);
            if let Some(t) = clock_for_hour(w, &pl, ground_dir, hour) {
                w.resource_mut::<crate::daynight::Sun>().fixed = None;
                *w.resource_mut::<crate::daynight::DayClock>() = crate::daynight::DayClock { t, rate: 0.0 };
            } else {
                println!("home_run_look {}: no clock time for hour {hour}, sun stays as it is", view.id);
            }
            w.resource_mut::<ViewState>().look = Some((eye, rot));
            place_walker(w, pl.centre + ground_dir * pl.surface(ground_dir));
            if view.hud {
                // The HUD reads the player's heading, not the shot camera's: line the two up.
                if let Some(f) = PlaceFrame::of(&pl, &view.place) {
                    crate::scenario::face_towards(w, f.world_point(&pl, DVec3::from_array(view.look_at)));
                }
                let seat = view.seat;
                crate::scenario::with_player(w, |p| p.seated = seat);
            }
            if let Some(template) = &view.track {
                accept_offer(w, template);
            }
            c.v.insert("hr_stage", 0.0);
            c.phase = "home_run_look settle".into();
            return false;
        }
        if !view.hud {
            hide_hud(w);
        }
        let stage = c.v["hr_stage"];
        if stage == 0.0 && (c.t > 1.0 && settled(w) || c.t > SETTLE_LIMIT) {
            c.v.insert("hr_stage", 1.0);
            c.v.insert("hr_t", c.t);
        } else if stage == 1.0 && c.t - c.v["hr_t"] >= view.hold_s.unwrap_or(HOLD_SECS) {
            use bevy::render::view::screenshot::save_to_disk;
            let _ = std::fs::create_dir_all(&out);
            let path = out.join(format!("shot-{n:02}-{}.png", view.id));
            println!("home_run_look {}: {}", view.id, path.display());
            let shot = crate::offscreen::screenshot(w);
            w.spawn(shot).observe(save_to_disk(path));
            c.v.insert("hr_stage", 2.0);
            c.v.insert("hr_t", c.t);
            c.v.insert("hr_shots", c.v.get("hr_shots").copied().unwrap_or(0.0) + 1.0);
        } else if stage == 2.0 && c.t - c.v["hr_t"] >= 0.3 {
            c.phase.clear();
            return true;
        }
        false
    })
}

pub fn steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    let views = load_views();
    let total = views.len();
    s.push(settle());
    for (i, v) in views.into_iter().enumerate() {
        s.push(shoot(out_dir.to_path_buf(), v, i + 1, windowed));
    }
    s.push(Box::new(move |w, c| {
        if let Some(mut v) = w.get_resource_mut::<ViewState>() {
            v.look = None;
        }
        if let Some(mut sun) = w.get_resource_mut::<crate::daynight::Sun>() {
            sun.fixed = None;
        }
        if let Some(mut clock) = w.get_resource_mut::<crate::daynight::DayClock>() {
            clock.rate = 1.0;
        }
        let shots = c.v.get("hr_shots").copied().unwrap_or(0.0) as usize;
        let skipped = c.v.get("hr_skip").is_some();
        if windowed {
            check(c, shots > 0 || skipped, format!("home_run_look: {shots} of {total} screenshots"));
        }
        true
    }));
    s.push(wait(1.0));
}

#[cfg(test)]
mod tests {
    use super::parse_views;

    #[test]
    fn views_parse_with_optional_fields() {
        let v = parse_views(r#"[{"id":"a","place":"p","at":[1,2,3],"look_at":[0,0,0],"time_of_day":18.0},{"id":"b","place":"p","at":[1,2,3],"look_at":[0,0,0],"fov_deg":60,"hud":false},{"id":"c","place":"p","look_at":[0,0,0],"toward":{"place":"q","dist_m":10,"up_m":5}}]"#).unwrap();
        assert!(v[0].hud && !v[1].hud);
        assert_eq!(v[2].toward.as_ref().map(|t| t.dist_m), Some(10.0));
        assert_eq!(v[0].time_of_day, Some(18.0));
        assert_eq!(v[1].fov_deg, Some(60.0));
        assert!(!v[0].seat && v[0].track.is_none());
        assert!(parse_views(r#"[{"id":"a"}]"#).is_err());
    }
}

