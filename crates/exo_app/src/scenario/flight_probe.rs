//! `EXO_FLIGHT_PROBE=1`: how the ship and the chase camera move during `planet-flight` and
//! `home_run_flight`, per fixed tick and per drawn frame. Off by default, so the frame measurements stay as they are.
use super::*;
use crate::origin::{BodyInterp, WorldPose};
use crate::precision::Wide;

/// What one tick left behind (planet space).
struct Tick {
    phase: String,
    t: f64,
    pos: DVec3,
    vel: DVec3,
    lag: DVec3,
}

/// What one frame draws: ship and camera, planet space, and the camera in the ship's axes.
struct Drawn {
    phase: String,
    secs: f64,
    ship: DVec3,
    cam: DVec3,
    cam_local: DVec3,
}

#[derive(Resource, Default)]
pub struct FlightProbe {
    ticks: Vec<Tick>,
    drawn: Vec<Drawn>,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<FlightProbe>();
    app.add_systems(FixedLast, tick);
    app.add_systems(PostUpdate, drawn);
}

fn tick(mut probe: ResMut<FlightProbe>, script: Option<Res<Script>>, planet: Res<PlanetRes>, fx: Res<crate::ship::CameraEffects>, q: Query<(&Position, &LinearVelocity), With<Ship>>) {
    let (Some(s), Ok((p, v))) = (script, q.single()) else { return };
    if s.ctx.phase.is_empty() {
        return;
    }
    probe.ticks.push(Tick { phase: s.ctx.phase.clone(), t: s.ctx.t, pos: p.0 - planet.centre, vel: v.0.wide(), lag: fx.0.lag });
}

fn drawn(
    time: Res<Time<Real>>,
    fixed: Res<Time<Fixed>>,
    mut probe: ResMut<FlightProbe>,
    script: Option<Res<Script>>,
    planet: Res<PlanetRes>,
    q: Query<&BodyInterp, With<Ship>>,
    cam: Query<&WorldPose, With<crate::view::MainCamera>>,
) {
    let (Some(s), Ok(i), Ok(cam)) = (script, q.single(), cam.single()) else { return };
    if s.ctx.phase.is_empty() {
        return;
    }
    let (ship, rot) = i.at(fixed.overstep_fraction_f64());
    probe.drawn.push(Drawn { phase: s.ctx.phase.clone(), secs: time.elapsed_secs_f64(), ship: ship - planet.centre, cam: cam.pos - planet.centre, cam_local: rot.inverse() * (cam.pos - ship) });
}

/// Writes `motion-ticks.csv` and, with a window, `motion-frames.csv`.
pub(super) fn write(w: &mut World, dir: &std::path::Path) {
    let Some(probe) = w.get_resource_mut::<FlightProbe>().map(|mut p| std::mem::take(&mut *p)) else { return };
    let pl = planet(w);
    let mut s = String::from("phase,t,alt,agl,vx_up,speed,lag_x,lag_y,lag_z\n");
    for k in &probe.ticks {
        let up = k.pos.normalize();
        s.push_str(&format!("{},{:.5},{:.4},{:.4},{:.4},{:.4},{:.5},{:.5},{:.5}\n", k.phase.replace(',', ";"), k.t, k.pos.length() - pl.radius, k.pos.length() - pl.surface(up), k.vel.dot(up), k.vel.length(), k.lag.x, k.lag.y, k.lag.z));
    }
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join("motion-ticks.csv"), s);
    if !probe.drawn.is_empty() {
        let mut s = String::from("phase,secs,ship_alt,cam_alt,cam_x,cam_y,cam_z\n");
        for d in &probe.drawn {
            s.push_str(&format!("{},{:.5},{:.4},{:.4},{:.5},{:.5},{:.5}\n", d.phase.replace(',', ";"), d.secs, d.ship.length() - pl.radius, d.cam.length() - pl.radius, d.cam_local.x, d.cam_local.y, d.cam_local.z));
        }
        let _ = std::fs::write(dir.join("motion-frames.csv"), s);
    }
    println!("motion: {}", dir.display());
}
