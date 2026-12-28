//! Spike frontier-port: the planned port as boxes one can walk on, `--start=frontier_port`.
//! One player only: the town's state is not shared over the network.
use crate::Layer;
use crate::daynight::Sun;
use crate::env::{PlanetRes, from_v3, to_v3};
use crate::origin::{WorldPos, WorldPose};
use crate::walker::ship_frame;
use crate::walker::Player;
use avian3d::prelude::*;
use bevy::math::{DMat3, DQuat, DVec2, DVec3, dvec2};
use bevy::prelude::*;
use frontier_core::ground::Ground;
use frontier_core::layout::built::Built;
use frontier_core::layout::{Layout, Programme, Role, Way};
use frontier_core::measure::plan_sound;
use frontier_core::story::{Clues, Stage};
use frontier_core::town::{Act, LumpAt, Spot, Town};
use std::collections::VecDeque;

pub const PLACE: &str = "frontier_port";
const PEOPLE: usize = 12;
const TOWN_SEED: u64 = 1;
/// How long a trip away is.
const AWAY_DAYS: u32 = 10;

#[derive(Resource)]
pub struct Port {
    /// Leaked: one port per run of a spike, and the stage borrows both.
    pub stage: Stage<'static>,
    pub town: Town,
    dir: DVec3,
    east: DVec3,
    north: DVec3,
    radius: f64,
    centre: DVec3,
    /// What the player noticed last, newest at the end.
    pub noticed: VecDeque<String>,
    /// Keeps a line from coming back while one stands beside its thing.
    here: Vec<&'static str>,
    pub walls: usize,
}

impl Port {
    pub fn layout(&self) -> &'static Layout {
        self.stage.layout
    }
    pub fn built(&self) -> &'static Built {
        self.stage.built
    }
    pub fn up(&self, q: DVec2) -> DVec3 {
        (self.dir * self.radius + self.east * q.x + self.north * q.y).normalize()
    }
    /// World position over plan point `q` at plan height `z`.
    pub fn world(&self, q: DVec2, z: f64) -> DVec3 {
        self.centre + self.up(q) * (self.radius + z)
    }
    /// The plan point under a world position.
    pub fn plan_at(&self, p: DVec3) -> DVec2 {
        let d = p - self.centre;
        let d = d * (self.radius / d.dot(self.dir));
        dvec2(d.dot(self.east), d.dot(self.north))
    }
    /// Axes at `q`: x right of `heading`, y up, z back.
    fn turn(&self, q: DVec2, heading: DVec2) -> DQuat {
        let up = self.up(q);
        let ahead = self.east * heading.x + self.north * heading.y;
        let ahead = (ahead - up * ahead.dot(up)).normalize();
        DQuat::from_mat3(&DMat3::from_cols(ahead.cross(up), up, -ahead))
    }

    /// What can be done from where someone stands.
    pub fn offer(&self, q: DVec2) -> Option<(Act, &'static str)> {
        let t = &self.town;
        let near = |p: DVec2| q.distance(p) < 5.0;
        if near(self.stage.spot(Spot::Shed)) && !t.in_the_open && t.lump_at != LumpAt::Gone {
            Some((Act::AskLamplighter, "knock at the shed and ask"))
        } else if near(self.stage.tap) || near(self.stage.spot(Spot::Shed)) {
            Some(if t.tap_open { (Act::ShutTap, "shut the tap") } else { (Act::OpenTap, "open the tap") })
        } else if near(self.stage.spot(Spot::Catcher)) && !t.catcher_wide {
            Some((Act::WidenCatcher, "crank the fog catcher's sails wide"))
        } else {
            None
        }
    }

    pub fn act(&mut self, a: Act) {
        self.town.act(a);
        self.say(format!("> {a:?}"));
    }

    pub fn leave_and_return(&mut self) {
        self.town.advance(AWAY_DAYS);
        self.here.clear();
        self.say(format!("> away for {AWAY_DAYS} days, now day {}", self.town.day));
    }

    pub fn start_over(&mut self) {
        self.town = Town::new(TOWN_SEED, PEOPLE, self.stage.homes());
        self.noticed.clear();
        self.here.clear();
    }

    fn say(&mut self, line: String) {
        self.noticed.push_back(line);
        while self.noticed.len() > 7 {
            self.noticed.pop_front();
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_systems(FixedUpdate, (build.run_if(not(resource_exists::<Port>)), notice.run_if(resource_exists::<Port>)).chain().in_set(crate::phases::Fx::Effects));
}

pub fn window_plugin(app: &mut App) {
    app.add_systems(Startup, spawn_text);
    app.add_systems(Update, (keys, (move_people, show_state), draw_text).chain().in_set(crate::phases::Frame::World).run_if(resource_exists::<Port>));
}

/// A box of the port: middle, axes, full size, colour, whether it stops a walker.
struct Block(DVec3, DQuat, DVec3, Color, bool);

fn blocks(p: &Port) -> Vec<Block> {
    let l = p.layout();
    let g = &p.built().ground;
    let mut v = Vec::new();
    for b in &l.buildings {
        let rot = p.turn(b.at, b.axes().1);
        let low = b.ground_span(g).0 - 1.5;
        let wide = DVec3::new(2.0 * b.half.x, 1.0, 2.0 * b.half.y);
        let mut storey = |from: f64, to: f64, grow: f64, c: Color| {
            v.push(Block(p.world(b.at, (from + to) / 2.0), rot, DVec3::new(wide.x + grow, to - from, wide.z + grow), c, true));
        };
        storey(low, b.floor, 0.6, Color::srgb(0.42, 0.40, 0.40));
        storey(b.floor, b.roof(), 0.0, match b.role {
            Role::Dock => Color::srgb(0.86, 0.32, 0.18),
            Role::Canteen => Color::srgb(0.94, 0.62, 0.22),
            Role::Store => Color::srgb(0.44, 0.66, 0.24),
            Role::Workshop => Color::srgb(0.12, 0.66, 0.66),
            Role::Condenser => Color::srgb(0.32, 0.50, 0.90),
            Role::Shed => Color::srgb(0.74, 0.30, 0.74),
            Role::Home => Color::srgb(0.90, 0.85, 0.76),
        });
        let door = b.at + b.axes().1 * b.half.y;
        v.push(Block(p.world(door, b.floor + 1.05), rot, DVec3::new(1.2, 2.1, 0.12), Color::srgb(0.16, 0.12, 0.12), false));
    }
    for path in &l.paths {
        for (q, z) in path.pts.windows(2).zip(path.z.windows(2)) {
            let run = q[1] - q[0];
            if run.length() < 0.05 {
                continue;
            }
            let mid = (q[0] + q[1]) / 2.0;
            let flat = p.turn(mid, run);
            let pitch = DQuat::from_rotation_x((z[1] - z[0]).atan2(run.length()));
            let rot = flat * pitch;
            // Deep enough to reach the ground on its low side; a little long, so bends have no gap.
            let deep = 2.0;
            let size = DVec3::new(2.0 * path.way.half_width(), deep, run.length().hypot(z[1] - z[0]) + 0.4);
            let c = if path.way == Way::Trail { Color::srgb(0.50, 0.40, 0.30) } else { Color::srgb(0.70, 0.60, 0.48) };
            v.push(Block(p.world(mid, (z[0] + z[1]) / 2.0) - rot * DVec3::Y * (deep / 2.0), rot, size, c, false));
        }
    }
    for q in l.pipe.windows(2) {
        let (a, b) = (p.world(q[0], g.height(q[0]) + 0.35), p.world(q[1], g.height(q[1]) + 0.35));
        let run = q[1] - q[0];
        if run.length() < 0.05 {
            continue;
        }
        let rot = p.turn(q[0], run) * DQuat::from_rotation_x((g.height(q[1]) - g.height(q[0])).atan2(run.length()));
        v.push(Block((a + b) / 2.0, rot, DVec3::new(0.25, 0.25, a.distance(b) + 0.1), Color::srgb(0.25, 0.42, 0.85), false));
    }
    v
}

/// The ground as measured, wherever the port raises it: ways with their banks. Boxes alone leave
/// upright edges beside a way, and a walker who comes at one from the side hangs there.
fn earthworks(p: &Port, bare: &Ground) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    use frontier_core::ground::N;
    let z = &p.built().ground.z;
    let verts = (0..N * N).map(|k| p.world(Ground::at(k), z[k]) - p.world(DVec2::ZERO, 0.0)).collect();
    let mut tris = Vec::new();
    for j in 0..N - 1 {
        for i in 0..N - 1 {
            let c = [j * N + i, j * N + i + 1, (j + 1) * N + i + 1, (j + 1) * N + i];
            if c.iter().any(|&k| z[k] > bare.z[k] + 0.02) {
                let [a, b, c, d] = c.map(|k| k as u32);
                tris.extend([[a, b, c], [a, c, d]]);
            }
        }
    }
    (verts, tris)
}

fn build(mut commands: Commands, planet: Res<PlanetRes>, meshes: Option<ResMut<Assets<Mesh>>>, mats: Option<ResMut<Assets<StandardMaterial>>>) {
    let path = format!("{}/frontier/port.json", crate::content_dir());
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"));
    let num = |i: usize| v["dir"][i].as_f64().expect("port.json: dir");
    let dir = DVec3::new(num(0), num(1), num(2)).normalize();
    let g = Ground::bare(&planet.pgen, to_v3(dir));
    let (l, m, b, _) = plan_sound(&g, Programme::default(), v["seed"].as_u64().expect("port.json: seed"), 8);
    let print = format!("{:016x}", l.print());
    if v["print"].as_str() != Some(&print) {
        warn!("frontier: this port is not the exported one ({print}, port.json says {})", v["print"]);
    }
    let (east, north) = planet_core::look::tangent_frame(to_v3(dir));
    let (l, b): (&'static Layout, &'static Built) = (Box::leak(Box::new(l)), Box::leak(Box::new(b)));
    let stage = Stage::new(l, b, Clues::Beats).expect("an accepted port has every place the matter needs");
    let mut port = Port {
        town: Town::new(TOWN_SEED, PEOPLE, stage.homes()),
        stage,
        dir,
        east: from_v3(east),
        north: from_v3(north),
        radius: planet.radius,
        centre: planet.centre,
        noticed: VecDeque::new(),
        here: Vec::new(),
        walls: 0,
    };
    let mut art = meshes.zip(mats);
    for Block(at, rot, size, colour, solid) in blocks(&port) {
        if solid {
            port.walls += 1;
            commands.spawn((RigidBody::Static, Collider::cuboid(size.x as f32, size.y as f32, size.z as f32), Position(at), Rotation(rot.as_quat()), CollisionLayers::new(Layer::World, LayerMask::ALL)));
        }
        if let Some((meshes, mats)) = &mut art {
            commands.spawn((Mesh3d(meshes.add(Cuboid::from_size(size.as_vec3()))), MeshMaterial3d(mats.add(StandardMaterial { base_color: colour, perceptual_roughness: 0.9, ..default() })), Transform::from_rotation(rot.as_quat()), WorldPos(at)));
        }
    }
    let (verts, tris) = earthworks(&port, &g);
    let at = port.world(DVec2::ZERO, 0.0);
    if let Some((meshes, mats)) = &mut art {
        use bevy::{asset::RenderAssetUsages, mesh::{Indices, PrimitiveTopology}};
        // Own corners for every triangle, so each face is flat.
        let flat: Vec<Vec3> = tris.iter().flatten().map(|&i| verts[i as usize].as_vec3()).collect();
        let n = flat.len() as u32;
        let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default()).with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, flat).with_inserted_indices(Indices::U32((0..n).collect())).with_duplicated_vertices().with_computed_flat_normals();
        commands.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(mats.add(StandardMaterial { base_color: Color::srgb(0.52, 0.45, 0.34), perceptual_roughness: 1.0, ..default() })), Transform::default(), WorldPos(at)));
    }
    commands.spawn((RigidBody::Static, Collider::trimesh(verts, tris), Position(at), Rotation::default(), CollisionLayers::new(Layer::World, LayerMask::ALL)));
    if let Some((meshes, mats)) = &mut art {
        let body = meshes.add(Capsule3d::new(0.3, 1.1));
        for i in 0..port.town.people.len() {
            let mat = mats.add(StandardMaterial { base_color: Color::hsl(i as f32 * 137.5 % 360.0, 0.55, 0.55), ..default() });
            commands.spawn((Resident(i), Mesh3d(body.clone()), MeshMaterial3d(mat), Transform::default(), WorldPose { pos: port.centre, ..default() }));
        }
        let ball = meshes.add(Sphere::new(0.5));
        let plank = meshes.add(Cuboid::from_length(1.0));
        let mut piece = |part: Part, mesh: &Handle<Mesh>, m: StandardMaterial| {
            commands.spawn((part, Mesh3d(mesh.clone()), MeshMaterial3d(mats.add(m)), Transform::default(), WorldPose { pos: port.centre, ..default() }, Visibility::Hidden));
        };
        piece(Part::Lump, &ball, StandardMaterial { base_color: Color::srgb(0.88, 0.90, 0.80), emissive: LinearRgba::rgb(0.25, 0.27, 0.2), ..default() });
        piece(Part::Rope, &plank, StandardMaterial::from_color(Color::srgb(0.3, 0.2, 0.1)));
        piece(Part::Banner, &plank, StandardMaterial::from_color(Color::srgb(0.98, 0.90, 0.2)));
        piece(Part::Shutter, &plank, StandardMaterial::from_color(Color::srgb(0.12, 0.12, 0.14)));
        piece(Part::Sails, &plank, StandardMaterial::from_color(Color::srgb(0.95, 0.95, 0.98)));
        piece(Part::Lantern, &ball, StandardMaterial { base_color: Color::srgb(1.0, 0.85, 0.5), emissive: LinearRgba::rgb(60.0, 42.0, 15.0), ..default() });
        for i in 0..12 {
            piece(Part::Lamp(i), &ball, StandardMaterial { base_color: Color::srgb(1.0, 0.85, 0.5), emissive: LinearRgba::rgb(40.0, 28.0, 10.0), ..default() });
        }
    }
    println!("frontier: {} as {:?}, print {print}, {} boxes in the way, faults {:?}", v["site"], port.layout().method, port.walls, m.broken());
    commands.insert_resource(port);
}

fn hour(sun: &Sun) -> f64 {
    sun.hour.unwrap_or(12.0)
}

/// Lines for what the walker comes near enough to, the same rule the bots use.
fn notice(mut port: ResMut<Port>, sun: Res<Sun>, players: Query<&Player>, ships: Query<(&Position, &Rotation), With<crate::ship::Ship>>) {
    let (Ok(pl), Ok((p, r))) = (players.single(), ships.single()) else { return };
    if pl.ship.is_some() || pl.seated {
        return;
    }
    let q = port.plan_at(pl.world_pos(ship_frame(p, r)));
    if port.stage.outside(q) {
        return;
    }
    let seen: Vec<_> = port.stage.sights(&port.town, hour(&sun)).into_iter().filter(|s| port.stage.notices(q, s)).collect();
    for s in &seen {
        if !port.here.contains(&s.key) {
            port.say(s.text.clone());
        }
    }
    port.here = seen.iter().map(|s| s.key).collect();
}

#[derive(Component)]
struct Resident(usize);

#[derive(Component, Clone, Copy)]
enum Part {
    Lump,
    Rope,
    Banner,
    Shutter,
    Sails,
    Lamp(usize),
    /// The port's one big lamp, under the lump.
    Lantern,
}

fn move_people(port: Res<Port>, sun: Res<Sun>, mut q: Query<(&Resident, &mut WorldPose, &mut Visibility)>) {
    for (r, mut at, mut vis) in &mut q {
        let (p, doing, _) = port.stage.whereabouts(&port.town, r.0, hour(&sun));
        at.pos = port.world(p, port.built().ground.height(p) + 0.9);
        at.rot = port.turn(p, DVec2::Y);
        *vis = if doing == frontier_core::town::Doing::Sleeping { Visibility::Hidden } else { Visibility::Visible };
    }
}

fn show_state(port: Res<Port>, sun: Res<Sun>, mut q: Query<(&Part, &mut WorldPose, &mut Transform, &mut Visibility)>) {
    let (t, l, g) = (&port.town, port.layout(), &port.built().ground);
    let night = !(6.0..18.5).contains(&hour(&sun));
    let shed = port.stage.spot(Spot::Shed);
    let (high, across) = t.lump_shape();
    let below = if t.lump_at == LumpAt::Lantern { l.plaza.at } else { l.find(Role::Shed).map_or(shed, |b| b.at) };
    let (dock, catcher) = (l.find(Role::Dock).expect("dock"), l.find(Role::Condenser).expect("catcher"));
    let streets: Vec<(DVec2, f64)> = l.paths.iter().filter(|p| p.way != Way::Trail).flat_map(|p| p.pts.iter().copied().zip(p.z.iter().copied()).step_by(9)).collect();
    for (part, mut at, mut tr, mut vis) in &mut q {
        let mut put = |on: bool, q: DVec2, z: f64, heading: DVec2, size: DVec3| {
            *vis = if on { Visibility::Visible } else { Visibility::Hidden };
            at.pos = port.world(q, z);
            at.rot = port.turn(q, heading);
            tr.scale = size.as_vec3();
        };
        let front = |b: &frontier_core::layout::Building, out: f64| b.at + b.axes().1 * (b.half.y + out);
        match *part {
            Part::Lump => match t.lump_at {
                LumpAt::Gone => put(true, l.lookout.at, l.lookout.level + 90.0, DVec2::Y, DVec3::splat(5.0)),
                LumpAt::InShed => put(false, below, 0.0, DVec2::Y, DVec3::ONE),
                LumpAt::Grounded => put(true, shed, g.height(shed) + 0.8, DVec2::Y, DVec3::new(across, 1.4, across)),
                _ => put(true, below, g.height(below) + high, DVec2::Y, DVec3::splat(across)),
            },
            Part::Rope => put(matches!(t.lump_at, LumpAt::OverShed | LumpAt::Lantern), below, g.height(below) + high / 2.0, DVec2::Y, DVec3::new(0.08, high, 0.08)),
            Part::Lantern => put(night && t.lump_at == LumpAt::Lantern, below, g.height(below) + high - across / 2.0 - 0.8, DVec2::Y, DVec3::splat(1.6)),
            Part::Banner => put(t.price < 0.8, front(dock, 0.2), dock.roof() + 1.2, dock.axes().1, DVec3::new(2.0 * dock.half.x, 2.2, 0.1)),
            Part::Shutter => put(!t.dock_open(hour(&sun)), front(dock, 0.15), dock.floor + 2.0, dock.axes().1, DVec3::new(5.0, 2.0, 0.1)),
            Part::Sails => put(true, catcher.at, catcher.roof() + 4.0, catcher.axes().1, DVec3::new(if t.catcher_wide { 18.0 } else { 6.0 }, 8.0, 0.2)),
            Part::Lamp(i) => match streets.get(i * streets.len() / 12) {
                Some(&(q, z)) => put(night && t.lamps_lit() && t.lump_at != LumpAt::Lantern, q, z + 3.5, DVec2::Y, DVec3::splat(0.5)),
                None => put(false, l.plaza.at, 0.0, DVec2::Y, DVec3::ONE),
            },
        }
    }
}

/// Where a part is drawn, for runs that check their own pictures.
pub fn lump_report(w: &mut World) -> String {
    let mut q = w.query::<(&Part, &WorldPose, &GlobalTransform, &Visibility, &ViewVisibility)>();
    let port = w.resource::<Port>();
    q.iter(w).filter(|p| matches!(p.0, Part::Lump)).map(|(_, at, t, v, seen)| {
        let q = port.plan_at(at.pos);
        format!("lump {:?} at {:.0} {:.0}, {:.0} m up, size {:.1}, {v:?}, drawn {}", port.town.lump_at, q.x, q.y, (at.pos - port.centre).length() - port.radius - port.built().ground.height(q), t.scale().x, seen.get())
    }).collect()
}

fn player_at(port: &Port, players: &Query<&Player>) -> Option<DVec2> {
    let p = players.single().ok()?;
    (p.ship.is_none() && !p.seated).then(|| port.plan_at(p.w.pos))
}

/// Raw keys: a spike adds nothing to the bindings players keep.
fn keys(k: Res<ButtonInput<KeyCode>>, mut port: ResMut<Port>, players: Query<&Player>) {
    if k.just_pressed(KeyCode::Digit9) && let Some((a, _)) = player_at(&port, &players).and_then(|q| port.offer(q)) {
        port.act(a);
    }
    if k.just_pressed(KeyCode::Digit0) {
        port.leave_and_return();
    }
    if k.just_pressed(KeyCode::F11) {
        port.start_over();
    }
}

#[derive(Component)]
struct PortText;

fn spawn_text(mut commands: Commands) {
    commands.spawn((
        PortText,
        Text::new(""),
        TextFont { font_size: bevy::text::FontSize::Px(15.0), ..default() },
        TextColor(Color::srgb(1.0, 0.95, 0.82)),
        Node { position_type: PositionType::Absolute, right: px(16), top: px(120), width: px(430), padding: UiRect::all(px(10)), ..default() },
        BackgroundColor(Color::srgba(0.08, 0.07, 0.10, 0.75)),
    ));
}

fn draw_text(port: Res<Port>, sun: Res<Sun>, players: Query<&Player>, mut text: Query<&mut Text, With<PortText>>) {
    let Ok(mut t) = text.single_mut() else { return };
    let h = hour(&sun);
    let mut s = format!("PORT  day {}  {:02}:{:02}\n0 fly off for {AWAY_DAYS} days   F11 start over\n", port.town.day, h as u32, (h.fract() * 60.0) as u32);
    if let Some((_, what)) = player_at(&port, &players).and_then(|q| port.offer(q)) {
        s.push_str(&format!("9 {what}\n"));
    }
    for line in &port.noticed {
        s.push_str(&format!("\n{line}"));
    }
    if t.0 != s {
        t.0 = s;
    }
}
