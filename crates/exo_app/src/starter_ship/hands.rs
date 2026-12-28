//! Looking around at the helm (#399): while the key or the right mouse button is held the mouse turns
//! the pilot's head instead of the ship, and a click works the switch in view. A switch sends the same
//! tap as its key, so `gear.rs` and `ship_control` need not know who pressed it.
use super::desk;
use super::StarterShip;
use crate::controls::{Actions, Bindings, Controls, Tap};
use crate::phases::{Frame, Fx};
use crate::ship::Ship;
use crate::starter_ship::helm::HelmView;
use crate::walker::Player;
use bevy::math::{DVec2, DVec3};
use bevy::prelude::*;

/// How far the head turns (rad): over the shoulder, down to the lap, up to the roof.
const YAW: f64 = 2.3;
const DOWN: f64 = -1.15;
const UP: f64 = 0.9;
/// A switch is in hand when the view points this close to it (rad); the nearest one counts.
const NEAR: f64 = 0.075;
/// Seconds the head takes to follow the mouse, and to come back once the key is let go.
const FOLLOW_S: f64 = 0.03;
const BACK_S: f64 = 0.10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Start,
    Display { land: bool },
    /// 1 ASSIST, 2 GEAR, 3 HOVER.
    Rocker(u8),
}

impl Switch {
    pub const ALL: [Switch; 4] = [Switch::Start, Switch::Rocker(1), Switch::Rocker(2), Switch::Rocker(3)];

    fn tap(self) -> Option<Tap> {
        Some(match self {
            Switch::Display { .. } => return None,
            Switch::Start => Tap::DriveStart,
            Switch::Rocker(1) => Tap::Decoupled,
            Switch::Rocker(2) => Tap::Gear,
            Switch::Rocker(_) => Tap::HoverAssist,
        })
    }

    /// Centre in seat space (m).
    pub fn at(self) -> DVec3 {
        match self {
            Switch::Display { land } => desk::pane(land),
            Switch::Start => desk::start_cap(false),
            Switch::Rocker(i) => desk::rocker(i, true),
        }
        .translation
        .as_dvec3()
    }

    fn label(self, ship: &Ship, hands: &Hands) -> String {
        let on = |on: bool| if on { "ON" } else { "OFF" };
        match self {
            Switch::Display { land } => format!("PAGE   >   {}", hands.pages[usize::from(land)].next().name()),
            Switch::Start => format!("DRIVE  {}", if ship.drive.on { "ON" } else { "START" }),
            Switch::Rocker(1) => format!("ASSIST  {}", on(ship.sc.modes.coupled)),
            Switch::Rocker(2) => format!("GEAR  {}", if ship.gear.down { "DOWN" } else { "UP" }),
            Switch::Rocker(_) => format!("HOVER  {}", on(ship.sc.modes.grav_comp)),
        }
    }
}

#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct Hands {
    pub looking: bool,
    pub pages: [display_core::helm::Page; 2],
    /// Where the mouse asks the head to look, and where it is (x pitch, y yaw to port, rad).
    want: DVec2,
    pub head: DVec2,
    pub over: Option<Switch>,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Hands>();
    app.add_systems(FixedUpdate, look.after(crate::controls::resolve_actions).in_set(Fx::Input));
    app.add_systems(Update, turn_head.before(crate::view::update_camera).in_set(Frame::Camera));
}

pub fn window_plugin(app: &mut App) {
    app.add_systems(PostStartup, spawn_label);
    app.add_systems(Update, label.in_set(Frame::Hud));
}

/// The switch nearest to the middle of the view.
pub fn pick(view: &HelmView, seat: DVec3, head: DVec2) -> Option<Switch> {
    let (eye, rot) = view.local_pose(DVec2::ZERO, head);
    let ahead = rot * DVec3::NEG_Z;
    let off = |s: Switch| ahead.angle_between(seat + s.at() - eye);
    let physical = Switch::ALL.into_iter().min_by(|a, b| off(*a).total_cmp(&off(*b))).filter(|s| off(*s) < NEAR);
    physical.or_else(|| {
        [false, true].into_iter().find_map(|land| {
            let pane = desk::pane(land);
            let inv = pane.rotation.as_dquat().normalize().inverse();
            let dir = inv * ahead;
            let origin = inv * (eye - seat - pane.translation.as_dvec3());
            if dir.z >= -1e-6 || origin.z <= 0.0 {
                return None;
            }
            let hit = origin - dir * (origin.z / dir.z);
            (hit.truncate().abs().cmple(desk::PANE * 0.5).all()).then_some(Switch::Display { land })
        })
    })
}

#[allow(clippy::too_many_arguments)]
fn look(mut actions: ResMut<Actions>, mut controls: ResMut<Controls>, bindings: Res<Bindings>, trial: Res<StarterShip>, view: Option<Res<crate::view::ViewState>>, players: Query<&Player>, mut ships: Query<(&mut Ship, &HelmView)>, mut hands: ResMut<Hands>) {
    let outside = view.is_some_and(|v| v.exterior.on || v.orbit);
    let seated = players.single().is_ok_and(|p| p.seated && p.ship == trial.ship);
    let looking = seated && !outside && (actions.look_around || controls.secondary_held);
    if !looking {
        if hands.looking || hands.over.is_some() {
            (hands.looking, hands.over, hands.want) = (false, None, DVec2::ZERO);
        }
        return;
    }
    let Some((mut ship, helm)) = trial.ship.and_then(|e| ships.get_mut(e).ok()) else { return };
    if !hands.looking {
        // The ship stops turning: nobody steers while the hand is off the stick.
        ship.stick = Default::default();
        hands.looking = true;
    }
    let m = std::mem::take(&mut actions.look);
    let k = bindings.mouse.walker_sensitivity;
    hands.want.x = (hands.want.x - m.y as f64 * k).clamp(DOWN, UP);
    hands.want.y = (hands.want.y - m.x as f64 * k).clamp(-YAW, YAW);
    hands.over = pick(helm, trial.geo.anchor("seat").at, hands.want);
    if std::mem::take(&mut controls.click)
        && let Some(s) = hands.over
    {
        if let Switch::Display { land } = s {
            let page = &mut hands.pages[usize::from(land)];
            *page = page.next();
        } else if let Some(tap) = s.tap() {
            actions.press(tap);
        }
    }
}

fn turn_head(time: Res<Time>, mut hands: ResMut<Hands>) {
    if hands.head == hands.want {
        return;
    }
    let tau = if hands.looking { FOLLOW_S } else { BACK_S };
    let to = hands.want - hands.head;
    let step = to * (1.0 - (-time.delta_secs_f64() / tau).exp());
    hands.head = if to.length() < 1e-4 { hands.want } else { hands.head + step };
}

#[derive(Component)]
struct SwitchLabel;
/// The middle of the view while looking around: what it lies on is in hand.
#[derive(Component)]
struct Dot;

fn spawn_label(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn((Dot, Node { position_type: PositionType::Absolute, left: percent(50), top: percent(50), width: px(8), height: px(8), margin: UiRect { left: px(-4), top: px(-4), ..default() }, border_radius: BorderRadius::MAX, ..default() }, BackgroundColor(Color::WHITE), Visibility::Hidden, Pickable::IGNORE));
    commands
        .spawn((Node { position_type: PositionType::Absolute, width: percent(100), top: percent(54), justify_content: JustifyContent::Center, ..default() }, Pickable::IGNORE))
        .with_children(|c| {
            c.spawn((SwitchLabel, Text::default(), TextFont { font: assets.load("fonts/chakra_petch/ChakraPetch-Bold.ttf").into(), font_size: FontSize::Px(20.0), ..default() }, TextShadow::default(), TextColor(Color::srgb(1.0, 0.76, 0.40)), Visibility::Hidden));
        });
}

fn label(hands: Res<Hands>, trial: Res<StarterShip>, ships: Query<&Ship>, mut labels: Query<(&mut Text, &mut Visibility), With<SwitchLabel>>, mut dots: Query<&mut Visibility, (With<Dot>, Without<SwitchLabel>)>) {
    for mut v in &mut dots {
        v.set_if_neq(if hands.looking { Visibility::Inherited } else { Visibility::Hidden });
    }
    let ship = trial.ship.and_then(|e| ships.get(e).ok());
    for (mut t, mut v) in &mut labels {
        let text = hands.over.zip(ship).map(|(s, ship)| s.label(ship, &hands));
        v.set_if_neq(if text.is_some() { Visibility::Inherited } else { Visibility::Hidden });
        if let Some(s) = text
            && t.0 != s
        {
            t.0 = s;
        }
    }
}
