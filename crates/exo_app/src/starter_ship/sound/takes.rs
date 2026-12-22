//! Developer keys (#396, debug builds): each sound's take A or B, switched in play, and the choice
//! of all five on screen for a few seconds, so one screenshot reports it (on a Mac the F keys may
//! need Fn). Shift with the slam's key
//! shoves the nearest loose case instead. Takes are this process's ears only.
use super::{CueLog, ShipAudio};
use crate::controls::{Actions, Tap};
use crate::dev::DevMenu;
use crate::net_live::Net;
use bevy::prelude::*;
use sound_core::{Part, ShipSound, Take};
use std::sync::PoisonError;

const KEYS: [Tap; 5] = [Tap::TakeSlam, Tap::TakeLatch, Tap::TakeEngines, Tap::TakeCoffee, Tap::TakeRamp];
/// How long the line stays up (s).
const SHOWN_S: f64 = 4.0;

#[derive(Resource, Default)]
pub struct TakeLine {
    pub text: String,
    until: f64,
}

#[derive(Component)]
pub struct Banner;

/// `SLAM B "ringing gong" | latch A | ...`: the one just pressed in capitals, with its take's name.
fn line(mixer: &ShipSound, pressed: Part) -> String {
    let parts = Part::ALL.map(|p| {
        let take = mixer.take(p);
        if p != pressed {
            return format!("{} {take:?}", p.name());
        }
        let name = p.name().to_uppercase();
        match (p.take_name(Take::B), p.take_name(take)) {
            (Some(_), Some(title)) => format!("{name} {take:?} \"{title}\""),
            _ => format!("{name} {take:?} (no take B yet)"),
        }
    });
    parts.join(" | ")
}

pub fn switch(mut actions: ResMut<Actions>, mut menu: ResMut<DevMenu>, mut shown: ResMut<TakeLine>, mut log: ResMut<CueLog>, audio: Res<ShipAudio>, net: Option<Res<Net>>, time: Res<Time>) {
    let shift = actions.run;
    for (key, part) in KEYS.into_iter().zip(Part::ALL) {
        // Taken in every build, so the key reaches nothing else; acted on in dev builds only.
        if !actions.take_tap(key) || !cfg!(debug_assertions) {
            continue;
        }
        let text = if shift && part == Part::Slam {
            if net.as_deref().is_some_and(|n| !n.cfg.host) {
                "only the host can shove a case".to_string()
            } else {
                menu.shove = true;
                "shoving the nearest loose case".to_string()
            }
        } else {
            let mut mixer = audio.mixer.lock().unwrap_or_else(PoisonError::into_inner);
            let other = if mixer.take(part) == Take::A { Take::B } else { Take::A };
            mixer.set_take(part, other);
            line(&mixer, part)
        };
        println!("sound: takes: {text}");
        log.lines.push_back(format!("sound: takes: {text}"));
        *shown = TakeLine { text, until: time.elapsed_secs_f64() + SHOWN_S };
    }
}

pub fn banner(mut commands: Commands, shown: Res<TakeLine>, time: Res<Time>, mut banners: Query<(Entity, &mut Text), With<Banner>>) {
    let up = !shown.text.is_empty() && time.elapsed_secs_f64() < shown.until;
    match banners.single_mut() {
        Ok((e, _)) if !up => commands.entity(e).despawn(),
        Ok((_, mut text)) => {
            if text.0 != shown.text {
                text.0.clone_from(&shown.text);
            }
        }
        Err(_) if up => {
            let row = Node { position_type: PositionType::Absolute, top: Val::Percent(14.0), width: Val::Percent(100.0), justify_content: JustifyContent::Center, ..default() };
            commands.spawn(row).with_children(|c| {
                c.spawn((Banner, Text::new(shown.text.clone()), TextFont { font_size: FontSize::Px(22.0), ..default() }, TextColor(Color::srgb(1.0, 0.93, 0.6)), BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.75))));
            });
        }
        Err(_) => {}
    }
}
