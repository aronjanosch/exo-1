//! Two wall instruments at the bridge threshold. The receiver only sees the ship's returns,
//! the chart only sees crew marks. Neither has access to the encounter catalogue.
use super::StarterShip;
use crate::discovery::{Contact, CrewMap, MapAction, Sensors};
use crate::displays::{Aboard, ActiveDisplay, Bare, DisplayAction, DisplayPanel, Panels, ReadOnly};
use crate::env::PlanetRes;
use crate::phases::Fx;
use crate::precision::Wide;
use avian3d::prelude::{Position, Rotation};
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::prelude::*;
use display_core::{button, canvas, column, label, row, Ink, Item, Panel, PanelId, Shape, TextFace, Tier, Tone};
use std::collections::BTreeMap;

pub const CHART: PanelId = PanelId::new("discovery_chart");
pub const SCOPE: PanelId = PanelId::new("discovery_scope");
const WATCH: PanelId = PanelId::new("discovery_watch");

#[derive(Resource, Default)]
struct Console {
    track: Option<u32>,
    mark: Option<u32>,
    draft: Option<(u32, String)>,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Console>();
    app.add_systems(PostStartup, mount);
    app.add_systems(FixedUpdate, (operate, draw).chain().in_set(Fx::Effects));
}

fn mount(mut commands: Commands, trial: Res<StarterShip>) {
    let Some(ship) = trial.ship else { return };
    let hatch = trial.geo.anchor("bridge_portal").at;
    for (id, name, x) in [(CHART, "Captain / chart & radio", -2.70), (SCOPE, "Science / receiver", 2.70)] {
        let at = hatch + DVec3::new(x, 1.50, 0.145);
        let rot = DQuat::IDENTITY;
        let panel = DisplayPanel { id, name: name.into(), size_m: DVec2::new(1.52, 0.95), centre: at, rot };
        commands.spawn((panel, Aboard::new(ship, at, rot), Visibility::default(), ChildOf(ship)));
    }
    // A narrow light strip between drive and landing. It leaves the glass above the desk clear.
    let at = trial.geo.anchor("seat").at + DVec3::new(0.0, 1.00, -1.12);
    let rot = DQuat::from_rotation_x(-0.19);
    let panel = DisplayPanel { id: WATCH, name: "Watch".into(), size_m: DVec2::new(0.40, 0.065), centre: at, rot };
    commands.spawn((panel, Aboard::new(ship, at, rot), Bare, ReadOnly, Visibility::default(), ChildOf(ship)));
}

fn operate(
    mut clicks: MessageReader<DisplayAction>,
    active: Res<ActiveDisplay>,
    panels: Query<&DisplayPanel>,
    mut ui: ResMut<Console>,
    chart: Res<CrewMap>,
    sensor: Res<Sensors>,
    mut out: MessageWriter<MapAction>,
) {
    let Some(screen) = active.using().and_then(|e| panels.get(e).ok()).map(|d| &d.id).filter(|&id| *id == SCOPE || *id == CHART) else {
        if ui.draft.is_some() {
            ui.draft = None;
        }
        return;
    };
    let science = *screen == SCOPE;
    for click in clicks.read().filter(|c| &c.panel == screen) {
        let action = click.action.as_str();
        if !science && let Some((id, text)) = &mut ui.draft {
            match action {
                "cancel" => ui.draft = None,
                "back" => { text.pop(); }
                "save" if !text.trim().is_empty() && chart.contacts.contains_key(id) => {
                    out.write(MapAction::Rename(*id, text.trim().into()));
                    ui.draft = None;
                }
                _ if text.len() < 24 => {
                    if let Some(key) = action.strip_prefix("key/").and_then(|k| k.chars().next())
                        && (key.is_ascii_alphanumeric() || key == ' ') {
                        text.push(key);
                    }
                }
                _ => {}
            }
            continue;
        }
        let contacts = if science { &sensor.returns } else { &chart.contacts };
        let controls = ui.bypass_change_detection();
        let local = if science { &mut controls.track } else { &mut controls.mark };
        if let Some(id) = action.strip_prefix("select/").and_then(|s| s.parse().ok()).filter(|id| contacts.contains_key(id)) {
            *local = Some(id);
            ui.set_changed();
            continue;
        }
        let selected = local.filter(|id| contacts.contains_key(id));
        match (science, action, selected) {
            (true, "scan", _) if sensor.cooldown_s <= 0.0 => { out.write(MapAction::Scan); }
            (true, "mark", Some(id)) if sensor.blank_s <= 0.0 && may_mark(id, &sensor, &chart) => {
                out.write(MapAction::Mark(id));
                ui.mark = Some(id);
            }
            (false, "name", Some(id)) => ui.draft = Some((id, String::new())),
            (false, "course", Some(id)) => {
                out.write(MapAction::SetDestination((chart.destination != Some(id)).then_some(id)));
            }
            _ => {}
        }
    }
}

fn may_mark(id: u32, sensor: &Sensors, chart: &CrewMap) -> bool {
    sensor.returns.get(&id).is_some_and(|r| !r.stale && (r.confirmed || !chart.contacts.get(&id).is_some_and(|m| m.confirmed)))
}

fn keyboard(text: &str) -> Panel {
    let mut rows = vec![label(format!("NEW NAME   {text}_")).mono().text_size(26.0)];
    for keys in ["1234567890", "QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM"] {
        rows.push(row(6.0, keys.chars().map(|key| button(key.to_string(), format!("key/{key}")).enabled(text.len() < 24)).collect()));
    }
    rows.push(row(6.0, vec![
        button("CANCEL", "cancel"),
        button("SPACE", "key/ ").enabled(text.len() < 24),
        button("ERASE", "back").enabled(!text.is_empty()),
        button("SAVE", "save").tone(Tone::Good).enabled(!text.trim().is_empty()),
    ]));
    Panel::screen(Tier::M, "CREW CHART", "NAME", column(8.0, rows)).status(format!("{} / 24", text.len()), Tone::Normal)
}

const MINT: Ink = Ink::Rgb([153, 245, 209]);
const AMBER: Ink = Ink::Rgb([255, 187, 92]);
const IVORY: Ink = Ink::Rgb([255, 241, 215]);
const GRID: Ink = Ink::Rgb([52, 107, 108]);

struct Projection {
    origin: DVec3,
    right: DVec3,
    nose: DVec3,
}

impl Projection {
    fn offset(&self, c: &Contact) -> DVec2 {
        let delta = c.position - self.origin;
        DVec2::new(delta.dot(self.right), -delta.dot(self.nose))
    }

    fn turn(&self, c: &Contact) -> String {
        let p = self.offset(c);
        let angle = p.x.atan2(-p.y).to_degrees();
        if p.length() < 10.0 { "OVERHEAD".into() }
        else if angle.abs() < 2.0 { "AHEAD".into() }
        else { format!("{} {:.0}°", if angle < 0.0 { "LEFT" } else { "RIGHT" }, angle.abs()) }
    }
}

fn distance(m: f64) -> String {
    if m < 1000.0 { format!("{m:.0} M") } else { format!("{:.1} KM", m / 1000.0) }
}

/// Bearing-only signals live on a rim. Never plot the arbitrary range of a passive fix as a precise dot.
fn plot(view: &Projection, contacts: &BTreeMap<u32, Contact>, selected: Option<u32>, science: bool) -> Item {
    let center = DVec2::splat(112.0);
    let line = |a: DVec2, b: DVec2, width, ink| Shape::Line { a: a.to_array(), b: b.to_array(), width, ink, dash: None };
    let ring = |p: DVec2, r, color| Shape::Circle { cx: p.x, cy: p.y, r, fill: None, stroke: Some((color, 2.0)) };
    let mut shapes = vec![Shape::Rect { x: 0.0, y: 0.0, w: 224.0, h: 224.0, fill: Some(Ink::Rgb([10, 28, 34])), outline: Some((GRID, 2.0)) }];
    for r in [48.0, 96.0] { shapes.push(ring(center, r, GRID)); }
    for d in [DVec2::X, DVec2::Y] { shapes.push(line(center - d * 103.0, center + d * 103.0, 1.0, GRID)); }
    for sign in [-1.0, 1.0] {
        if science {
            shapes.push(line(center, center + DVec2::new(sign * 48.0, -83.14), 2.0, Ink::WarnDim));
        }
        shapes.push(line(center - DVec2::Y * 7.0, center + DVec2::new(sign * 6.0, 6.0), 3.0, IVORY));
    }
    let range = contacts.values().filter(|c| c.confirmed).map(|c| view.offset(c).length()).fold(500.0_f64, f64::max);
    let scale = (range / 500.0).ceil() * 500.0;
    for (&id, c) in contacts {
        let offset = view.offset(c);
        let ink = if c.stale { Ink::Fg2 } else if c.confirmed { MINT } else { AMBER };
        let point = center + if c.confirmed { offset * (96.0 / scale) } else { offset.normalize_or_zero() * 96.0 };
        if selected == Some(id) {
            shapes.push(line(center, point, 2.0, ink));
            shapes.push(ring(point, 12.0, IVORY));
        }
        if c.confirmed {
            shapes.push(Shape::Circle { cx: point.x, cy: point.y, r: 5.0, fill: Some(ink), stroke: None });
        } else {
            shapes.push(ring(point, 6.0, ink));
        }
    }
    shapes.push(Shape::Text { x: 7.0, y: 2.0, w: 48.0, h: 20.0, text: "BOW".into(), size: 16.0, face: TextFace::Mono, ink: MINT, centred: false });
    shapes.push(Shape::TextRight { x: 124.0, y: 201.0, w: 94.0, h: 20.0, text: distance(scale), size: 16.0, face: TextFace::Mono, ink: MINT });
    canvas(224.0, 224.0, shapes, None).fixed(224.0)
}

fn short(text: &str, n: usize) -> String {
    if text.chars().count() <= n { text.into() } else { format!("{}..", text.chars().take(n-2).collect::<String>()) }
}

fn console(view: &Projection, sensor: &Sensors, chart: &CrewMap, selected: Option<u32>, science: bool) -> Panel {
    let contacts = if science { &sensor.returns } else { &chart.contacts };
    let picked = selected.and_then(|id| contacts.get(&id));
    let mut items = Vec::new();
    for (&id, c) in contacts {
        let prefix = if chart.destination == Some(id) { "> " } else if c.stale { "OLD " } else if !c.confirmed { "? " } else { "" };
        let tone = if selected == Some(id) { Tone::Good } else if !c.confirmed && !c.stale { Tone::Warn } else { Tone::Normal };
        items.push(button(format!("{prefix}{}", short(&c.name, 21)), format!("select/{id}")).fixed(34.0).tone(tone));
    }
    if items.is_empty() {
        let lines = if !science {
            ["No marks yet", "Use the right-hand receiver", "and choose MARK."]
        } else if sensor.blank_s > 0.0 {
            ["Transmitting", "Passive receiver muted", "Your pulse can be heard."]
        } else {
            ["Listening", "Change course for a new view.", "Rock blocks an active pulse."]
        };
        items.extend(lines.map(|s| label(s).fixed(34.0)));
    }
    let display = row(12.0, vec![plot(view, contacts, selected, science), column(4.0, items)]).fixed(224.0);
    let detail = if let Some(c) = picked {
        let fix = if c.confirmed { distance(c.position.distance(view.origin)) } else { format!("EST +/- {}", distance(c.uncertainty_m)) };
        format!("{}   /   {}   /   {}", view.turn(c), fix, if c.stale { "LAST KNOWN" } else if c.confirmed { "FIX" } else { "BEARING" })
    } else if science {
        "PULSE   /   30° EACH SIDE   /   4 KM   /   EMITS SIGNAL".into()
    } else {
        "BOW UP   /   RINGS SHOW BEARINGS ONLY".into()
    };
    let controls = if science {
        let pulse = if sensor.cooldown_s > 0.0 { format!("COOLING {:.0} S", sensor.cooldown_s.ceil()) } else { "PULSE FORWARD".into() };
        vec![
            button(pulse, "scan").tone(Tone::Warn).enabled(sensor.cooldown_s <= 0.0),
            button("MARK", "mark").enabled(sensor.blank_s <= 0.0 && selected.is_some_and(|id| may_mark(id, sensor, chart))),
        ]
    } else {
        let on_course = selected.is_some() && chart.destination == selected;
        vec![
            button("NAME", "name").enabled(picked.is_some()),
            button(if on_course { "CLEAR COURSE" } else { "SET COURSE" }, "course").enabled(picked.is_some()),
        ]
    };
    let note = if science {
        if sensor.blank_s > 0.0 { format!("PASSIVE MUTED   /   {:.1} S", sensor.blank_s) }
        else { "PULSE   /   EMITS A SIGNAL   /   3 S PASSIVE GAP".into() }
    } else if sensor.radio.is_empty() {
        "RADIO   /   Channel open".into()
    } else {
        format!("RADIO   /   {}", short(&sensor.radio, 47))
    };
    let panel = column(4.0, vec![display, label(detail).mono().fixed(24.0), label(note).mono().text_size(18.0).fixed(24.0), row(8.0, controls)]);
    let (title, tag) = if science { ("RECEIVER", "SCI") } else { ("CREW CHART", "CMD") };
    let screen = Panel::screen(Tier::M, title, tag, panel);
    if sensor.warning {
        screen.status("RADAR", Tone::Bad)
    } else if science {
        screen.status(if sensor.blank_s > 0.0 { "MUTED" } else { "PASSIVE" }, Tone::Normal)
    } else {
        screen.status(if contacts.len() == 1 { "1 MARK".into() } else { format!("{} MARKS", contacts.len()) }, Tone::Normal)
    }
}

fn watch(sensor: &Sensors) -> Panel {
    let (text, ink) = if sensor.warning {
        ("RADAR CONTACT".into(), Ink::Bad)
    } else if sensor.blank_s > 0.0 {
        ("RX MUTED".into(), AMBER)
    } else {
        (format!("RX   {:02} SIGNALS", sensor.returns.len()), MINT)
    };
    let line = Shape::Text { x: 0.0, y: 0.0, w: 400.0, h: 65.0, text, size: 42.0, face: TextFace::Mono, ink, centred: true };
    Panel::new(400.0, 65.0, canvas(400.0, 65.0, vec![line], None)).with_padding(0.0).on_glass()
}

#[allow(clippy::too_many_arguments)]
fn draw(
    time: Res<Time>,
    trial: Res<StarterShip>,
    ships: Query<(&Position, &Rotation)>,
    planet: Res<PlanetRes>,
    mut ui: ResMut<Console>,
    chart: Res<CrewMap>,
    sensor: Res<Sensors>,
    mut panels: ResMut<Panels>,
    mut next: Local<f64>,
) {
    let now = time.elapsed_secs_f64();
    if now < *next && !ui.is_changed() && !chart.is_changed() {
        return;
    }
    *next = now + 0.2;
    let Some((pos, rot)) = trial.ship.and_then(|e| ships.get(e).ok()) else { return };
    let (right, nose) = flight_core::landing_aid::horizon_basis(rot.0.wide(), planet.up(pos.0));
    let view = Projection { origin: pos.0, right, nose };
    let ui = ui.bypass_change_detection();
    if ui.track.is_none_or(|id| !sensor.returns.contains_key(&id)) {
        ui.track = sensor.returns.keys().next().copied();
    }
    if ui.mark.is_none_or(|id| !chart.contacts.contains_key(&id)) {
        ui.mark = chart.destination.or_else(|| chart.contacts.keys().next().copied());
    }
    panels.set(SCOPE, console(&view, &sensor, &chart, ui.track, true));
    panels.set(CHART, if let Some((_, draft)) = &ui.draft { keyboard(draft) } else { console(&view, &sensor, &chart, ui.mark, false) });
    panels.set(WATCH, watch(&sensor));
}
