//! The landing scope (#378), since #399 only shown in the old look (F12, `terrain_table::OldLook`): a small round instrument that rises out of the starboard console pod
//! while landing mode (K) is on and sinks back when it goes off. Not a screen: a dark dial with
//! lamps and needles, drawn from a few primitive meshes, showing `flight_core::landing_aid`'s
//! readout from local data (rays down from the feet, the nearest pad, the ship's own state).
//!
//! The dial is top-down and ship-relative, nose up: four foot lamps (green on the ground, amber
//! close, pale clear, dark grey when the ray found no ground: unknown), the pad ring (yellow,
//! pinned to the rim when off the dial), a white drift needle from the centre, a height bar on the
//! port side (log scale), a descent bar on the starboard side (green, amber, red), a level bubble
//! below (floats uphill) and a red north tick on the rim. A green lamp above the dial is the
//! ship's own landed decision (`support::ShipSupport::landed`, the one the ramp uses).
use crate::precision::Wide;
use super::StarterShip;
use crate::env::{from_v3, PlanetRes};
use crate::ship::Ship;
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::prelude::*;
use flight_core::landing_aid::{self, FootState, Readout};

/// Seconds the scope takes to rise or sink. TODO(initiator): by feel.
pub const DEPLOY_SECS: f64 = 0.8;
/// Ray length down from each foot (m): beyond it the ground is unknown.
pub const RAY_M: f64 = 80.0;
/// World metres from the dial's centre to its rim. TODO(initiator): range and scale.
pub const DIAL_RANGE_M: f64 = 20.0;
/// Pads further than this (m) are not shown.
pub const PAD_RANGE_M: f64 = 400.0;

/// Dial radius on the instrument (m) and the scope's centre against the seat anchor (ship frame;
/// the trial's helm faces -z): out over the starboard console pod, inside the pod when stowed.
const DIAL_R: f32 = 0.15;
const DEPLOYED: Vec3 = Vec3::new(0.72, 1.02, -1.45);
const STOWED: Vec3 = Vec3::new(0.72, 0.55, -1.45);

/// The scope's state on the trial ship: how far it is out, and the last readout (None while stowed).
#[derive(Component, Clone, Debug, Default)]
pub struct LandingScope {
    /// 0 stowed .. 1 up.
    pub deploy: f64,
    pub readout: Option<Readout>,
    /// The ship's landed decision (`support::ShipSupport::landed`), for the green lamp.
    pub landed: bool,
}

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, add_scope.after(super::spawn));
    app.add_systems(FixedUpdate, update_scope.in_set(crate::phases::Fx::Effects));
}

pub fn window_plugin(app: &mut App) {
    app.add_systems(PostStartup, spawn_dial);
    app.add_systems(Update, draw_dial.in_set(crate::phases::Frame::World));
}

fn add_scope(mut commands: Commands, trial: Res<StarterShip>) {
    if let Some(ship) = trial.ship {
        commands.entity(ship).insert(LandingScope::default());
    }
}

/// Nearest pad of any place within `PAD_RANGE_M`: centre (world) and radius.
pub fn nearest_pad(planet: &PlanetRes, at: DVec3) -> Option<(DVec3, f64)> {
    let p = &planet.pgen;
    p.places
        .iter()
        .flat_map(|pl| pl.pads.iter().filter_map(move |pad| p.pad(&pl.id, &pad.id)))
        .map(|pad| (planet.centre + from_v3(pad.centre), pad.radius_m))
        .filter(|(c, _)| c.distance(at) < PAD_RANGE_M)
        .min_by(|a, b| a.0.distance(at).total_cmp(&b.0.distance(at)))
}

/// Ground clearance of each foot (m) by a ray down along -up from 0.5 m above it; None when it missed.
pub fn under_feet(spatial: &SpatialQuery, pos: DVec3, rot: DQuat, up: DVec3, feet: &[DVec3]) -> Vec<Option<f64>> {
    let filter = SpatialQueryFilter::from_mask([Layer::World]);
    feet.iter()
        .map(|&f| {
            let dir = Dir3::new((-up).as_vec3()).ok()?;
            spatial.cast_ray(pos + rot * f + up * 0.5, dir, (RAY_M + 0.5) as f32, true, &filter).map(|h| h.distance.wide() - 0.5)
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn update_scope(
    time: Res<Time>,
    planet: Res<PlanetRes>,
    trial: Res<StarterShip>,
    spatial: SpatialQuery,
    mut ships: Query<(&Ship, &Position, &Rotation, &LinearVelocity, &AngularVelocity, &mut LandingScope)>,
    mut pads: Local<(f64, Option<(DVec3, f64)>)>,
    support: Option<Res<super::support::ShipSupport>>,
) {
    let Some(ship_e) = trial.ship else { return };
    let Ok((ship, pos, rot, v, _w, mut scope)) = ships.get_mut(ship_e) else { return };
    let want = ship.piloted && ship.sc.modes.landing;
    let dt = time.delta_secs_f64();
    let step = if DEPLOY_SECS > 0.0 { dt / DEPLOY_SECS } else { 1.0 };
    let deploy = if want { (scope.deploy + step).min(1.0) } else { (scope.deploy - step).max(0.0) };
    if deploy != scope.deploy {
        scope.deploy = deploy;
    }
    if deploy <= 0.0 {
        if scope.readout.is_some() {
            scope.readout = None;
        }
        return;
    }
    let up = planet.up(pos.0);
    let feet = trial.geo.footprint();
    let ground = under_feet(&spatial, pos.0, rot.0.wide(), up, &feet);
    // The pad list is a walk over the places: once a second is plenty.
    pads.0 -= dt;
    if pads.0 <= 0.0 {
        *pads = (1.0, nearest_pad(&planet, pos.0));
    }
    let north = Some(DVec3::Y - up * DVec3::Y.dot(up)).filter(|n| n.length_squared() > 1e-8);
    let readout = landing_aid::readout(&landing_aid::Input { pos: pos.0, rot: rot.0.wide(), vel: v.0.wide(), up, north, feet: &feet, ground: &ground, pad: pads.1 });
    // One landed decision for ramp, prompt, lamps and this dial (#376).
    scope.landed = support.is_some_and(|s| s.landed());
    scope.readout = Some(readout);
}

/// Parts of the dial that move or change colour.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
enum Part {
    Root,
    Foot(usize),
    Pad,
    Drift,
    Height,
    Descent,
    Bubble,
    North,
    Landed,
}

#[derive(Resource)]
struct DialLook {
    contact: Handle<StandardMaterial>,
    near: Handle<StandardMaterial>,
    clear: Handle<StandardMaterial>,
    unknown: Handle<StandardMaterial>,
    green: Handle<StandardMaterial>,
    amber: Handle<StandardMaterial>,
    red: Handle<StandardMaterial>,
    off: Handle<StandardMaterial>,
}

fn lamp(mats: &mut Assets<StandardMaterial>, c: Color, glow: f32) -> Handle<StandardMaterial> {
    let l = c.to_linear();
    mats.add(StandardMaterial { base_color: c, emissive: LinearRgba::rgb(l.red * glow, l.green * glow, l.blue * glow), unlit: glow > 0.0, ..default() })
}

/// The dial's rotation in ship space: its face (+y of the meshes) towards the pilot's eye, the
/// dial's nose at the top as the pilot sees it (the ship's up projected onto the face).
pub(super) fn dial_rot(eye: Vec3, centre: Vec3) -> Quat {
    let n = (eye - centre).normalize_or(Vec3::Y);
    let fwd = (Vec3::Y - n * Vec3::Y.dot(n)).normalize_or(Vec3::NEG_Z);
    let right = fwd.cross(n).normalize_or(Vec3::X);
    // Mesh frame: x right, y the face normal, -z the dial's "nose up".
    Quat::from_mat3(&Mat3::from_cols(right, n, -fwd))
}

fn spawn_dial(mut commands: Commands, trial: Res<StarterShip>, ships: Query<&crate::starter_ship::helm::HelmView>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let Some(ship) = trial.ship else { return };
    let seat = trial.geo.anchor("seat").at.as_vec3();
    let eye = ships.get(ship).map(|h| h.eye.as_vec3()).unwrap_or(seat + Vec3::new(0.0, 1.35, -0.05));
    let look = DialLook {
        contact: lamp(&mut mats, Color::srgb(0.25, 0.95, 0.35), 3.0),
        near: lamp(&mut mats, Color::srgb(1.0, 0.62, 0.10), 3.0),
        clear: lamp(&mut mats, Color::srgb(0.75, 0.9, 1.0), 1.5),
        unknown: lamp(&mut mats, Color::srgb(0.22, 0.22, 0.25), 0.0),
        green: lamp(&mut mats, Color::srgb(0.25, 0.95, 0.35), 3.0),
        amber: lamp(&mut mats, Color::srgb(1.0, 0.62, 0.10), 3.0),
        red: lamp(&mut mats, Color::srgb(1.0, 0.15, 0.1), 3.0),
        off: lamp(&mut mats, Color::srgb(0.12, 0.13, 0.12), 0.0),
    };
    let dark = mats.add(StandardMaterial { base_color: Color::srgb(0.08, 0.09, 0.10), perceptual_roughness: 0.7, ..default() });
    let body = mats.add(StandardMaterial { base_color: Color::srgb(0.95, 0.50, 0.15), perceptual_roughness: 0.55, ..default() });
    let white = lamp(&mut mats, Color::srgb(0.95, 0.95, 0.9), 2.0);
    let yellow = lamp(&mut mats, Color::srgb(0.98, 0.85, 0.15), 2.5);
    let grid = lamp(&mut mats, Color::srgb(0.25, 0.4, 0.45), 1.0);
    let ball = meshes.add(Sphere::new(1.0).mesh().ico(1).unwrap());
    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let disc = meshes.add(Cylinder::new(1.0, 1.0));
    let ring = meshes.add(Torus::new(0.94, 1.0));
    let centre = seat + DEPLOYED;
    let rot = dial_rot(eye, centre);
    let face = |x: f32, z: f32, lift: f32| Vec3::new(x, lift, z);
    commands.entity(ship).with_children(|c| {
        c.spawn((Part::Root, Transform::from_translation(seat + STOWED).with_rotation(rot), Visibility::Hidden, Name::new("landing scope")))
            .with_children(|d| {
                // Housing: an orange plate carrying the dark dial, the bars, the bubble and the
                // landed lamp; a post down the back into the pod.
                d.spawn((Mesh3d(cube.clone()), MeshMaterial3d(body.clone()), Transform::from_xyz(0.0, -0.016, 0.02).with_scale(Vec3::new(2.0 * DIAL_R + 0.15, 0.03, 2.0 * DIAL_R + 0.17))));
                d.spawn((Mesh3d(disc.clone()), MeshMaterial3d(dark.clone()), Transform::from_xyz(0.0, 0.001, 0.0).with_scale(Vec3::new(DIAL_R, 0.004, DIAL_R))));
                d.spawn((Mesh3d(cube.clone()), MeshMaterial3d(body.clone()), Transform::from_xyz(0.0, -0.045, DIAL_R + 0.2).with_scale(Vec3::new(0.05, 0.04, 0.3))));
                // Range rings at half and full range, the hull's outline cross on the centre.
                for r in [0.5, 1.0] {
                    d.spawn((Mesh3d(ring.clone()), MeshMaterial3d(grid.clone()), Transform::from_translation(face(0.0, 0.0, 0.004)).with_scale(Vec3::new(DIAL_R * r, 0.002, DIAL_R * r))));
                }
                d.spawn((Mesh3d(cube.clone()), MeshMaterial3d(grid.clone()), Transform::from_translation(face(0.0, 0.0, 0.004)).with_scale(Vec3::new(0.003, 0.002, DIAL_R * 1.8))));
                d.spawn((Mesh3d(cube.clone()), MeshMaterial3d(grid.clone()), Transform::from_translation(face(0.0, 0.0, 0.004)).with_scale(Vec3::new(DIAL_R * 1.8, 0.002, 0.003))));
                // Nose mark: a small white wedge at the top of the dial.
                d.spawn((Mesh3d(cube.clone()), MeshMaterial3d(white.clone()), Transform::from_translation(face(0.0, -DIAL_R - 0.012, 0.004)).with_scale(Vec3::new(0.012, 0.004, 0.012))));
                for i in 0..4 {
                    d.spawn((Part::Foot(i), Mesh3d(ball.clone()), MeshMaterial3d(look.unknown.clone()), Transform::from_translation(face(0.0, 0.0, 0.008)).with_scale(Vec3::splat(0.011))));
                }
                d.spawn((Part::Pad, Mesh3d(ring.clone()), MeshMaterial3d(yellow.clone()), Transform::from_translation(face(0.0, 0.0, 0.006)).with_scale(Vec3::new(0.02, 0.002, 0.02)), Visibility::Hidden));
                d.spawn((Part::Drift, Mesh3d(cube.clone()), MeshMaterial3d(white.clone()), Transform::from_translation(face(0.0, 0.0, 0.01)).with_scale(Vec3::new(0.004, 0.003, 0.001))));
                // Bars beside the dial: height (port), descent (starboard), on dark backs.
                for x in [-(DIAL_R + 0.04), DIAL_R + 0.04] {
                    d.spawn((Mesh3d(cube.clone()), MeshMaterial3d(dark.clone()), Transform::from_translation(face(x, 0.0, 0.001)).with_scale(Vec3::new(0.024, 0.002, 2.0 * DIAL_R))));
                }
                d.spawn((Part::Height, Mesh3d(cube.clone()), MeshMaterial3d(look.clear.clone()), Transform::from_translation(face(-(DIAL_R + 0.04), 0.0, 0.004)).with_scale(Vec3::new(0.014, 0.004, 0.001))));
                d.spawn((Part::Descent, Mesh3d(cube.clone()), MeshMaterial3d(look.green.clone()), Transform::from_translation(face(DIAL_R + 0.04, 0.0, 0.004)).with_scale(Vec3::new(0.014, 0.004, 0.001))));
                // Level bubble in a small dark well below the dial.
                d.spawn((Mesh3d(disc.clone()), MeshMaterial3d(dark.clone()), Transform::from_translation(face(0.0, DIAL_R + 0.045, 0.001)).with_scale(Vec3::new(0.035, 0.004, 0.035))));
                d.spawn((Part::Bubble, Mesh3d(ball.clone()), MeshMaterial3d(look.green.clone()), Transform::from_translation(face(0.0, DIAL_R + 0.045, 0.004)).with_scale(Vec3::splat(0.01)), Visibility::Hidden));
                d.spawn((Part::North, Mesh3d(ball.clone()), MeshMaterial3d(look.red.clone()), Transform::from_translation(face(0.0, -DIAL_R, 0.006)).with_scale(Vec3::splat(0.007)), Visibility::Hidden));
                d.spawn((Part::Landed, Mesh3d(ball.clone()), MeshMaterial3d(look.off.clone()), Transform::from_translation(face(0.0, -DIAL_R - 0.045, 0.006)).with_scale(Vec3::splat(0.016))));
            });
    });
    commands.insert_resource(look);
}

/// Dial position (m on the instrument, x right, z down the dial) of a ship-relative top-down point
/// (m, x starboard, y nose); pinned to the rim beyond range.
fn on_dial(p: DVec2) -> (Vec2, bool) {
    let k = DIAL_R as f64 / DIAL_RANGE_M;
    let d = p * k;
    let r = DIAL_R as f64 * 0.95;
    let (d, inside) = if d.length() > r { (d.normalize_or_zero() * r, false) } else { (d, true) };
    (Vec2::new(d.x as f32, -d.y as f32), inside)
}

#[allow(clippy::type_complexity)]
fn draw_dial(
    trial: Res<StarterShip>,
    look: Option<Res<DialLook>>,
    old: Res<super::terrain_table::OldLook>,
    scopes: Query<&LandingScope>,
    mut parts: Query<(&Part, &mut Transform, &mut Visibility, Option<&mut MeshMaterial3d<StandardMaterial>>)>,
) {
    let (Some(ship), Some(look)) = (trial.ship, look) else { return };
    let Ok(scope) = scopes.get(ship) else { return };
    let seat = trial.geo.anchor("seat").at.as_vec3();
    // Ease in and out so the rise reads as a mechanism.
    let t = scope.deploy.clamp(0.0, 1.0) as f32;
    let s = t * t * (3.0 - 2.0 * t);
    let r = scope.readout.as_ref();
    for (part, mut tr, mut vis, mat) in &mut parts {
        let mut show = true;
        let set_mat = |h: &Handle<StandardMaterial>| {
            if let Some(mut m) = mat {
                if m.0 != *h {
                    m.0 = h.clone();
                }
            }
        };
        match *part {
            Part::Root => {
                tr.translation = seat + STOWED.lerp(DEPLOYED, s);
                show = scope.deploy > 0.0 && old.0;
            }
            Part::Foot(i) => match r.and_then(|r| r.feet.get(i)) {
                Some(f) => {
                    let (at, _) = on_dial(f.at);
                    tr.translation = Vec3::new(at.x, 0.008, at.y);
                    set_mat(match f.state {
                        FootState::Contact => &look.contact,
                        FootState::Near => &look.near,
                        FootState::Clear => &look.clear,
                        FootState::Unknown => &look.unknown,
                    });
                }
                None => show = false,
            },
            Part::Pad => match r.and_then(|r| r.pad) {
                Some(p) => {
                    let (at, inside) = on_dial(p.at);
                    let size = if inside { (p.radius / DIAL_RANGE_M) as f32 * DIAL_R } else { 0.012 };
                    tr.translation = Vec3::new(at.x, 0.006, at.y);
                    tr.scale = Vec3::new(size.max(0.006), 0.002, size.max(0.006));
                }
                None => show = false,
            },
            Part::Drift => {
                // 1 m/s = a third of the dial's radius, at most to the rim.
                let d = r.map_or(DVec2::ZERO, |r| r.drift);
                let len = ((d.length() as f32) * DIAL_R / 3.0).min(DIAL_R);
                let dir = Vec2::new(d.x as f32, -d.y as f32).normalize_or_zero();
                tr.translation = Vec3::new(dir.x * len * 0.5, 0.01, dir.y * len * 0.5);
                tr.rotation = Quat::from_rotation_y(-dir.y.atan2(dir.x));
                tr.scale = Vec3::new(len.max(0.002), 0.003, 0.004);
                show = len > 0.003;
            }
            Part::Height => match r.and_then(|r| r.height) {
                // Log scale, 0 to 60 m over the bar's length, from the bottom.
                Some(h) => {
                    let f = ((1.0 + h.max(0.0)).ln() / 61f64.ln()).min(1.0) as f32;
                    let len = (2.0 * DIAL_R * f).max(0.003);
                    tr.translation.z = DIAL_R - len * 0.5;
                    tr.scale.z = len;
                    set_mat(if h <= landing_aid::CONTACT_M { &look.contact } else if h <= landing_aid::NEAR_M { &look.near } else { &look.clear });
                }
                None => show = false,
            },
            Part::Descent => {
                // 0 to 5 m/s over the bar's length; green below 1, amber below 2.5, red above.
                let v = r.map_or(0.0, |r| r.descent);
                let len = (2.0 * DIAL_R * (v.clamp(0.0, 5.0) / 5.0) as f32).max(0.003);
                tr.translation.z = -DIAL_R + len * 0.5;
                tr.scale.z = len;
                set_mat(if v < 1.0 { &look.green } else if v < 2.5 { &look.amber } else { &look.red });
                show = r.is_some();
            }
            Part::Bubble => match r.and_then(|r| r.slope_deg.map(|s| (s, r.downhill))) {
                Some((slope, downhill)) => {
                    // The bubble floats to the high side; full well at 15 deg.
                    let up = -downhill.unwrap_or(DVec2::ZERO) * (slope / 15.0).min(1.0) * 0.022;
                    tr.translation = Vec3::new(up.x as f32, 0.004, DIAL_R + 0.045 - up.y as f32);
                    set_mat(if slope < 5.0 { &look.green } else if slope < 10.0 { &look.amber } else { &look.red });
                }
                None => show = false,
            },
            Part::North => match r.and_then(|r| r.heading_deg) {
                Some(h) => {
                    // North sits at -heading from the nose, clockwise.
                    let a = (-h).to_radians();
                    tr.translation = Vec3::new((a.sin() as f32) * DIAL_R, 0.006, -(a.cos() as f32) * DIAL_R);
                }
                None => show = false,
            },
            Part::Landed => set_mat(if scope.landed { &look.green } else { &look.off }),
        }
        let want = if show { if *part == Part::Root { Visibility::Visible } else { Visibility::Inherited } } else { Visibility::Hidden };
        vis.set_if_neq(want);
    }
}
