//! Crew feedback for the flight trial (#344): what the pilot and the engineer see and hear about
//! the stopping margin and lost engine power. Read-only: it reads `TrialSnapshot`, writes only
//! its own state, and never touches simulation, pump controls or networking.
//!
//! Registration (the integration, #345): `feedback::plugin` everywhere the trial runs (logic,
//! headless-safe), `feedback::window_plugin` in windowed runs after `audio::plugin` (it needs the
//! synthesized audio source). Both work against any `TrialSnapshot` resource, so a synthetic one
//! is enough to try them.

pub mod cues;
pub mod estimate;
pub mod view;

use crate::crew_trial::{CrewTrial, TrialSnapshot, TrialStations, StationId};
use bevy::prelude::*;
pub use cues::{Cue, CueTracker};
pub use estimate::{stopping_estimate, Stopping, Why};
pub use view::{EngineerLines, PilotLines, Show, Tone};

/// Pending cues are never more than this many (a stuck audio side must not pile them up).
const MAX_PENDING_CUES: usize = 4;

/// The cue state machine and the cues waiting for the audio side.
#[derive(Resource, Default)]
pub struct FeedbackState {
    pub tracker: CueTracker,
    pub cues: Vec<Cue>,
    generation: Option<u32>,
    last_tick: Option<u64>,
}

/// The words on screen, rewritten only when they change.
#[derive(Resource, Default, Clone, PartialEq)]
pub struct FeedbackView {
    pub pilot: PilotLines,
    pub engineer: EngineerLines,
}

/// Logic only (no window, no audio): cue state and the view words, in the fixed step after the
/// integration wrote the snapshot of the tick.
pub fn plugin(app: &mut App) {
    app.init_resource::<FeedbackState>().init_resource::<FeedbackView>();
    app.add_systems(FixedUpdate, update_state.in_set(crate::phases::Fx::Effects));
}

fn update_state(snap: Option<Res<TrialSnapshot>>, trial: Option<Res<CrewTrial>>, time: Res<Time<Fixed>>, mut st: ResMut<FeedbackState>, mut view: ResMut<FeedbackView>) {
    let (Some(snap), Some(_)) = (snap, trial) else { return };
    let new_attempt = st.generation != Some(snap.generation);
    if !new_attempt && st.last_tick == Some(snap.tick) {
        return;
    }
    let ticks = if new_attempt { 0 } else { st.last_tick.map_or(1, |t| snap.tick.saturating_sub(t).max(1)) };
    if new_attempt {
        // A retry: nothing of the earlier attempt may still sound.
        st.cues.clear();
    }
    st.generation = Some(snap.generation);
    st.last_tick = Some(snap.tick);
    let dt = ticks as f64 * time.timestep().as_secs_f64();
    let cue = st.tracker.step(snap.generation, view::observed(&snap), dt);
    if let Some(cue) = cue {
        if st.cues.len() >= MAX_PENDING_CUES {
            st.cues.remove(0);
        }
        st.cues.push(cue);
    }
    let shown = st.tracker.indication();
    let (pilot, engineer) = (view::pilot_lines(&snap, shown), view::engineer_lines(&snap, shown));
    if view.pilot != pilot {
        view.pilot = pilot;
    }
    if view.engineer != engineer {
        view.engineer = engineer;
    }
}

// ---- Window: panels and sound ----

use crate::audio::{Sound, SynthAudio};
use crate::crew_hud::{abs, edit, set_display, set_text, set_text_colour};
use crate::ui_theme as theme;
use avian3d::prelude::{ColliderTransform, Position, Rotation};
use bevy::audio::{AudioSink, AudioSinkPlayback, PlaybackMode, Volume};

pub fn window_plugin(app: &mut App) {
    app.add_systems(Startup, (spawn_panels, load_sounds));
    app.add_systems(Update, (update_panels, play_cues, hum).chain().in_set(crate::phases::Frame::Hud));
}

#[derive(Component)]
struct PanelRoot(bool);
/// A text line of the pilot panel (0 range, 1 closing, 2 stop, 3 reason).
#[derive(Component)]
struct PilotLine(usize);
/// A text line of the engineer panel (0 power, 1 core, 2 flow, 3 constraint).
#[derive(Component)]
struct EngineerLine(usize);
#[derive(Component)]
struct Hum;

#[derive(Resource)]
struct CueSounds {
    onset: Handle<SynthAudio>,
    recovery: Handle<SynthAudio>,
}

/// Quiet start values. TODO(initiator): volumes.
const ONSET_VOL: f32 = 0.07;
const CUT_VOL: f32 = 0.1;
const RECOVERY_VOL: f32 = 0.07;
const HUM_VOL: f32 = 0.04;

fn tone_colour(t: Tone) -> Color {
    match t {
        Tone::Plain => theme::INK,
        Tone::Dim => theme::DIM,
        Tone::Good => theme::GOOD,
        Tone::Warn => theme::GOLD,
        Tone::Bad => theme::BAD,
    }
}

fn spawn_panels(mut commands: Commands) {
    let panel = |pilot: bool| Node {
        right: if pilot { px(theme::MARGIN) } else { px(0) },
        top: if pilot { percent(30.0) } else { percent(35.0) },
        left: if pilot { Val::Auto } else { px(theme::MARGIN) },
        flex_direction: FlexDirection::Column,
        row_gap: px(2),
        padding: UiRect::axes(px(10), px(8)),
        display: Display::None,
        ..abs()
    };
    let font = |size: f32| TextFont { font_size: FontSize::Px(size), ..default() };
    commands.spawn((PanelRoot(true), panel(true), BackgroundColor(theme::PANEL))).with_children(|p| {
        for i in 0..4 {
            p.spawn((PilotLine(i), Text::new(""), font(if i == 2 { theme::LARGE } else { theme::BODY }), TextColor(theme::INK), TextLayout::no_wrap(), Node::default()));
        }
    });
    commands.spawn((PanelRoot(false), panel(false), BackgroundColor(theme::PANEL))).with_children(|p| {
        for i in 0..4 {
            p.spawn((EngineerLine(i), Text::new(""), font(theme::BODY), TextColor(theme::INK), TextLayout::no_wrap()));
        }
    });
}

fn load_sounds(mut commands: Commands, assets: Option<ResMut<Assets<SynthAudio>>>) {
    let Some(mut assets) = assets else { return };
    // The pitch falls when power is lost and rises when it returns; the alarm beep stays unused.
    commands.insert_resource(CueSounds { onset: assets.add(SynthAudio(Sound::SweepDown)), recovery: assets.add(SynthAudio(Sound::SweepUp)) });
    commands.spawn((AudioPlayer(assets.add(SynthAudio(Sound::ReactorHum))), PlaybackSettings { mode: PlaybackMode::Loop, volume: Volume::Linear(0.0), ..default() }, Hum));
}

/// The local walker's ship-local position when aboard the trial ship.
fn local_pos(pl: &crate::walker::Player, stations: &TrialStations, ships: &Query<(&Position, &Rotation)>, floors: &Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<crate::walker::CabinFloor>>) -> Option<bevy::math::DVec3> {
    let ship = stations.ship?;
    if pl.ship != Some(ship) {
        return None;
    }
    let body = ships.get(ship).ok()?;
    Some(crate::walker::cabin_frame(ship, body, floors).to_local(pl.w.pos))
}

#[allow(clippy::too_many_arguments)]
fn update_panels(
    view: Res<FeedbackView>,
    trial: Option<Res<CrewTrial>>,
    stations: Option<Res<TrialStations>>,
    players: Query<&crate::walker::Player>,
    ships: Query<(&Position, &Rotation)>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<crate::walker::CabinFloor>>,
    mut roots: Query<(&PanelRoot, &mut Node), (Without<PilotLine>, Without<EngineerLine>)>,
    mut pilot: Query<(&PilotLine, &mut Text, &mut TextColor, &mut Node), (Without<PanelRoot>, Without<EngineerLine>)>,
    mut engineer: Query<(&EngineerLine, &mut Text, &mut TextColor), (Without<PanelRoot>, Without<PilotLine>)>,
    mut shown: Local<Show>,
) {
    let show = match (trial, players.single().ok()) {
        (Some(_), Some(pl)) => {
            let default_stations = TrialStations::default();
            let stations = stations.as_deref().unwrap_or(&default_stations);
            view::show_for(pl.seated, local_pos(pl, stations, &ships, &floors), stations.station(StationId::PumpPanel))
        }
        _ => Show::default(),
    };
    if show != *shown {
        *shown = show;
        for (r, mut node) in &mut roots {
            set_display(&mut node, if (r.0 && show.pilot) || (!r.0 && show.engineer) { Display::Flex } else { Display::None });
        }
    }
    // Hidden panels need no text; the setters write only the lines whose text or colour differ.
    if !(show.pilot || show.engineer) {
        return;
    }
    if show.pilot {
        let p = &view.pilot;
        for (l, mut text, mut col, mut node) in &mut pilot {
            let line = match l.0 {
                0 => Some(&p.range),
                1 => Some(&p.closing),
                2 => Some(&p.stop),
                _ => p.reason.as_ref(),
            };
            edit(&mut node, |n| n.display = if line.is_some() { Display::Flex } else { Display::None });
            if let Some(line) = line {
                set_text(&mut text, &line.text);
                set_text_colour(&mut col, tone_colour(line.tone));
            }
        }
    }
    if show.engineer {
        let e = &view.engineer;
        for (l, mut text, mut col) in &mut engineer {
            let line = [&e.power, &e.temperature, &e.flow, &e.constraint][l.0.min(3)];
            set_text(&mut text, &line.text);
            set_text_colour(&mut col, tone_colour(line.tone));
        }
    }
}

fn aboard(players: &Query<&crate::walker::Player>) -> bool {
    players.single().is_ok_and(|p| p.seated || p.ship.is_some())
}

fn play_cues(mut commands: Commands, mut state: ResMut<FeedbackState>, sounds: Option<Res<CueSounds>>, settings: Res<crate::settings::Settings>, players: Query<&crate::walker::Player>) {
    if state.cues.is_empty() {
        return;
    }
    let cues = std::mem::take(&mut state.cues);
    let (Some(sounds), true) = (sounds, aboard(&players)) else { return };
    for cue in cues {
        let (h, v) = match cue {
            Cue::Onset(c) => (&sounds.onset, if c == crate::crew_trial::Constraint::Cut { CUT_VOL } else { ONSET_VOL }),
            Cue::Recovered => (&sounds.recovery, RECOVERY_VOL),
        };
        commands.spawn((AudioPlayer(h.clone()), PlaybackSettings { mode: PlaybackMode::Despawn, volume: Volume::Linear(v * settings.master()), ..default() }));
    }
}

/// A restrained drone that follows the core temperature (level and pitch), heard aboard only.
fn hum(snap: Option<Res<TrialSnapshot>>, trial: Option<Res<CrewTrial>>, settings: Res<crate::settings::Settings>, players: Query<&crate::walker::Player>, mut loops: Query<&mut AudioSink, With<Hum>>) {
    let temp = match (snap, trial) {
        (Some(s), Some(_)) => s.temperature,
        _ => f64::NAN,
    };
    let level = if aboard(&players) { HUM_VOL * view::hum_level(temp) } else { 0.0 };
    for mut sink in &mut loops {
        sink.set_volume(Volume::Linear(crate::audio::loop_volume(level, &settings)));
        sink.set_speed(crate::audio_slice::reactor_hum_speed(if temp.is_finite() { temp } else { 0.0 }));
    }
}
