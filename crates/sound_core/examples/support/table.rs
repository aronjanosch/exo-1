//! Every sound as heard from 2 m in the hold and from the pilot's seat: `loudness.md`.
use super::measure;
use sound_core::*;
use std::io::Write;
use std::path::Path;

const RATE: usize = SAMPLE_RATE as usize;
const SEEDS: u64 = 6;

/// Peak and loudest 100 ms (RMS), left ear, dBFS.
fn levels(x: &[f32]) -> (f64, f64) {
    let left: Vec<f32> = x.iter().step_by(2).copied().collect();
    let peak = left.iter().fold(1e-9f32, |m, v| m.max(v.abs()));
    let n = RATE / 10;
    let loud = left.windows(n).step_by(n / 4).map(|w| w.iter().map(|&v| f64::from(v * v)).sum::<f64>() / n as f64).fold(1e-12, f64::max);
    (20.0 * f64::from(peak).log10(), 10.0 * loud.log10())
}

enum Source {
    Once(fn(Hear) -> Event),
    /// A state that lasts, heard after `from_s`.
    Lasting(fn(Hear, &mut ShipState), f32),
}

/// Where the source is in the ship.
#[derive(Clone, Copy)]
enum At {
    /// Cargo, latches and whatever else is in the cargo bay (deck middle).
    Hold,
    Drive,
    Gear,
    Ramp,
    /// The plating beside whoever listens.
    Plating,
    Mess,
    /// The service door's doorway: the glue counts it to the upper deck.
    Door,
}

impl At {
    fn seat(self) -> (f32, Barrier, Room) {
        match self {
            At::Hold => (21.2, Barrier::Hull, Room::Hold),
            At::Drive => (25.3, Barrier::Hull, Room::Hold),
            At::Gear => (15.8, Barrier::Hull, Room::Hold),
            At::Ramp => (26.4, Barrier::Hull, Room::Hold),
            At::Plating => (3.5, Barrier::Clear, Room::Corridor),
            At::Mess => (10.3, Barrier::Clear, Room::Mess),
            At::Door => (16.2, Barrier::Clear, Room::Corridor),
        }
    }
}

/// Column 1: 2 m from the source, nothing between, the hold's room. Column 2: from the pilot's eye
/// (0, 5.45, -11.85) as the game's glue computes `Hear`, service door shut.
fn hear(at: At, pilot: bool) -> Hear {
    if !pilot {
        return Hear::new(2.0, Barrier::Clear).in_room(Room::Hold);
    }
    let (distance_m, barrier, room) = at.seat();
    Hear::new(distance_m, barrier).in_room(room)
}

fn play(source: &Source, take: Take, hear: Hear, seed: u64) -> (f64, f64) {
    let mut s = ShipSound::new(1000 + seed);
    for part in Part::ALL {
        if part.take_name(take).is_some() {
            s.set_take(part, take);
        }
    }
    let mut state = ShipState { volume: 1.0, ..Default::default() };
    s.set_state(&state);
    match source {
        Source::Once(event) => {
            s.event(event(hear));
            let mut out = vec![0.0; 2 * RATE * 9];
            s.render(&mut out);
            levels(&out)
        }
        Source::Lasting(set, from_s) => {
            set(hear, &mut state);
            let mut out = vec![0.0; 2 * RATE * 8];
            for chunk in out.chunks_mut(RATE / 60 * 2) {
                s.set_state(&state);
                s.render(chunk);
            }
            levels(&out[2 * (*from_s * RATE as f32) as usize..])
        }
    }
}

fn impact<const SPEED_DMS: u32, const KG: u32>(hear: Hear) -> Event {
    Event::Impact { speed_mps: SPEED_DMS as f32 / 10.0, mass_kg: KG as f32, hear }
}

fn engines<const EFFORT: u32>(hear: Hear, s: &mut ShipState) {
    s.engines = Engines { on: true, effort: EFFORT as f32 / 100.0, jets: 0.05, hear, ..Default::default() };
}

pub fn render(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut md = std::fs::File::create(dir.join("loudness.md"))?;
    use At::*;
    use Source::{Lasting, Once};
    let slide = |hear: Hear, s: &mut ShipState| s.slides = vec![Slide { case: 1, speed_mps: 2.5, mass_kg: 60.0, hear }];
    let rows: Vec<(&str, At, Source, bool)> = vec![
        ("set-down event, 15 kg", Hold, Once(|hear| Event::SetDown { mass_kg: 15.0, hear }), false),
        ("set-down event, 60 kg", Hold, Once(|hear| Event::SetDown { mass_kg: 60.0, hear }), false),
        ("set-down event, 240 kg", Hold, Once(|hear| Event::SetDown { mass_kg: 240.0, hear }), false),
        ("hit 1 m/s (jitter)", Hold, Once(impact::<10, 60>), false),
        ("hit 2 m/s (flight)", Hold, Once(impact::<20, 60>), false),
        ("hit 3 m/s", Hold, Once(impact::<30, 60>), true),
        ("hit 4.4 m/s", Hold, Once(impact::<44, 60>), true),
        ("hit 5.7 m/s (hardest flight hit)", Hold, Once(impact::<57, 60>), true),
        ("hit 8 m/s (throw)", Hold, Once(impact::<80, 60>), true),
        ("hit 10 m/s (shove)", Hold, Once(impact::<100, 60>), true),
        ("hit 18 m/s (hardest)", Hold, Once(impact::<180, 60>), true),
        ("catch", Hold, Once(|hear| Event::Catch { speed_mps: 2.0, mass_kg: 60.0, hear }), false),
        ("latch secure", Hold, Once(|hear| Event::Latch { latch: Latch::Secure, hear }), true),
        ("latch release", Hold, Once(|hear| Event::Latch { latch: Latch::Release, hear }), true),
        ("latch refused", Hold, Once(|hear| Event::Latch { latch: Latch::Refused, hear }), true),
        ("case breaks loose (knock)", Hold, Lasting(|hear, s| s.slides = vec![Slide { case: 1, speed_mps: 0.0, mass_kg: 60.0, hear }], 0.0), true),
        ("slide 2.5 m/s (after the knock)", Hold, Lasting(slide, 1.0), false),
        ("engines idle", Drive, Lasting(engines::<0>, 3.0), false),
        ("engines cruise", Drive, Lasting(engines::<20>, 3.0), false),
        ("engines full", Drive, Lasting(engines::<100>, 3.0), false),
        ("hull creaks, stress 0.5", Plating, Lasting(|hear, s| s.hull = Hull { stress: 0.5, hear }, 0.0), false),
        ("hull creaks, stress 1", Plating, Lasting(|hear, s| s.hull = Hull { stress: 1.0, hear }, 0.0), false),
        ("landing, soft 1 m/s", Gear, Once(|hear| Event::Landing { sink_mps: 1.0, hear }), false),
        ("landing, hard 6 m/s", Gear, Once(|hear| Event::Landing { sink_mps: 6.0, hear }), false),
        ("ramp", Ramp, Lasting(|hear, s| s.ramp = Motor { moving: true, hear }, 1.0), false),
        ("service door", Door, Lasting(|hear, s| s.door = Motor { moving: true, hear }, 0.0), false),
        ("coffee brew", Mess, Once(|hear| Event::Coffee { hear }), false),
        ("reactor hum and pot, load 0.3", Hold, Lasting(|hear, s| s.reactor = Reactor { running: true, load: 0.3, hear, hull: Hear::new(3.5, Barrier::Clear), ..Default::default() }, 3.0), false),
        ("dark ship: wind, ticks, creaks", Plating, Lasting(|hear, s| s.reactor = Reactor { dark: true, hull: hear, ..Default::default() }, 4.0), false),
        ("table thump", Hold, Once(|hear| Event::TableThump { hear }), false),
        ("start lamp 1", Hold, Once(|hear| Event::Lamp { step: 1, hear }), false),
        ("start lamp 5", Hold, Once(|hear| Event::Lamp { step: 5, hear }), false),
        ("charge whine, trap 0.6", Hold, Lasting(|hear, s| s.reactor = Reactor { trap: 0.6, stand: hear, ..Default::default() }, 1.0), false),
        ("reactor catches", Hold, Once(|hear| Event::ReactorStart { hear }), false),
        ("switch", Hold, Once(|hear| Event::Click { click: Click::Switch, hear }), false),
        ("lever", Hold, Once(|hear| Event::Click { click: Click::Lever, hear }), false),
        ("STOP cover", Hold, Once(|hear| Event::Click { click: Click::Cover, hear }), false),
        ("STOP", Hold, Once(|hear| Event::Scram { hear }), false),
        ("junction failing", Hold, Lasting(|hear, s| s.junction = Junction { damage: 0.8, load: 0.7, heat: 0.5, hear }, 0.0), false),
        ("sparks, hard", Hold, Once(|hear| Event::Sparks { strength: 1.0, hear }), false),
        ("fire, half", Hold, Lasting(|hear, s| s.fire = Fire { intensity: 0.5, hear }, 1.0), false),
        ("extinguisher", Hold, Lasting(|hear, s| s.extinguisher = Extinguisher { spraying: true, dry: false, on_fire: false, hear }, 0.0), false),
        ("alarm, warn", Hold, Lasting(|hear, s| s.alarm = Alarm { level: AlarmLevel::Warn, hear }, 0.0), false),
        ("alarm, danger", Hold, Lasting(|hear, s| s.alarm = Alarm { level: AlarmLevel::Danger, hear }, 0.0), false),
    ];
    writeln!(md, "Peak and loudest 100 ms (RMS), dBFS, left ear, mean over {SEEDS} seeds. Slam and latch: take A / take B.\n\n| sound | 2 m in the hold: peak | 100 ms | pilot's seat: peak | 100 ms |\n|---|---|---|---|---|")?;
    for (name, at, source, two) in &rows {
        let takes: &[Take] = if *two { &[Take::A, Take::B] } else { &[Take::A] };
        let mut cells = [String::new(), String::new(), String::new(), String::new()];
        for (i, &take) in takes.iter().enumerate() {
            for (place, pilot) in [false, true].into_iter().enumerate() {
                let (mut peak, mut loud) = (0.0, 0.0);
                for seed in 0..SEEDS {
                    let (p, l) = play(source, take, hear(*at, pilot), seed);
                    peak += p / SEEDS as f64;
                    loud += l / SEEDS as f64;
                }
                for (j, v) in [peak, loud].into_iter().enumerate() {
                    let gap = if i > 0 { " / " } else { "" };
                    cells[2 * place + j].push_str(&format!("{gap}{v:.0}"));
                }
            }
        }
        writeln!(md, "| {name} | {} | {} | {} | {} |", cells[0], cells[1], cells[2], cells[3])?;
    }
    writeln!(md, "\nPilot's seat, assumed per source (from the glue: distance from the pilot's eye, barrier, room): cargo bay {:?}; drive {:?}; landing gear {:?}; ramp {:?}; hull plating {:?}; mess {:?}; service door {:?}. Reactor, junction, fire, extinguisher and alarm are not wired into the starter ship yet: taken as in the cargo bay.", Hold.seat(), Drive.seat(), Gear.seat(), Ramp.seat(), Plating.seat(), Mess.seat(), Door.seat())?;
    // Is a set-down heard under the engines? Compared where the two differ, 2 m in the hold.
    let near = Hear::new(2.0, Barrier::Clear).in_room(Room::Hold);
    let band = |x: &[f32], lo, hi| measure::band_db(&x.iter().step_by(2).copied().collect::<Vec<_>>(), lo, hi);
    let mut s = ShipSound::new(1);
    s.event(Event::SetDown { mass_kg: 60.0, hear: near });
    let mut set_down = vec![0.0; RATE];
    s.render(&mut set_down);
    let mut s = ShipSound::new(1);
    s.set_state(&ShipState { volume: 1.0, engines: Engines { on: true, effort: 0.2, jets: 0.05, hear: near, ..Default::default() }, ..Default::default() });
    let mut cruise = vec![0.0; 2 * RATE * 4];
    s.render(&mut cruise);
    writeln!(md, "\nSet-down (60 kg) against cruise engines, loudest 46 ms per band (dBFS):\n\n| band Hz | set-down | engines |\n|---|---|---|")?;
    for (lo, hi) in [(20.0, 150.0), (150.0, 600.0), (600.0, 2500.0)] {
        writeln!(md, "| {lo}-{hi} | {:.1} | {:.1} |", band(&set_down, lo, hi), band(&cruise[2 * RATE..], lo, hi))?;
    }
    print!("{}", std::fs::read_to_string(dir.join("loudness.md"))?);
    Ok(())
}
