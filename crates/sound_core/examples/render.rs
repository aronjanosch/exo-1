//! Renders every voice to WAV with a spectrogram and `metrics.md`, for checking without ears:
//! `cargo run -p sound_core --release --example render -- <outdir>`
//! The takes (both of slam and latch, in their rooms) go to `<outdir>/takes`; `-- <outdir> takes`
//! renders only those, `-- <outdir> table` only the loudness table (`loudness.md`).
#[path = "support/fft.rs"]
mod fft;
#[path = "support/image.rs"]
mod image;
#[path = "support/measure.rs"]
mod measure;
#[path = "support/spectrogram.rs"]
mod spectrogram;
#[path = "support/table.rs"]
mod table;
#[path = "support/takes.rs"]
mod takes;

use sound_core::*;
use std::io::Write;
use std::path::{Path, PathBuf};

const RATE: usize = SAMPLE_RATE as usize;
/// The game's frame rate: state changes arrive this often.
const FRAME: usize = RATE / 60;

/// Run `seconds` of game frames; `frame` gets the time and fills the state.
fn scene(seconds: f32, mut frame: impl FnMut(&mut ShipSound, f32)) -> Vec<f32> {
    let mut s = ShipSound::new(396);
    s.set_state(&ShipState { volume: 1.0, ..Default::default() });
    let mut out = vec![0.0; (seconds * 60.0) as usize * FRAME * 2];
    for (i, chunk) in out.chunks_mut(FRAME * 2).enumerate() {
        frame(&mut s, i as f32 / 60.0);
        s.render(chunk);
    }
    left(&out)
}

/// The left ear: every source here is centred, so it is the whole mix.
fn left(stereo: &[f32]) -> Vec<f32> {
    stereo.iter().step_by(2).copied().collect()
}

fn loud(state: impl FnOnce(&mut ShipState)) -> ShipState {
    let mut s = ShipState { volume: 1.0, ..Default::default() };
    state(&mut s);
    s
}

fn slide(speed: f32, mass: f32, hear: Hear) -> Vec<f32> {
    scene(3.2, |s, t| {
        s.set_state(&loud(|st| {
            if (0.25..2.45).contains(&t) {
                let speed_mps = speed * (0.4 + (t - 0.25) * 3.0).min(1.0);
                st.slides.push(Slide { case: 1, speed_mps, mass_kg: mass, hear });
            }
        }))
    })
}

fn once(seconds: f32, event: Event) -> Vec<f32> {
    let mut sent = false;
    scene(seconds, |s, t| {
        if t >= 0.2 && !sent {
            s.event(event);
            sent = true;
        }
    })
}

fn engines(effort: f32, jets: f32) -> Vec<f32> {
    let hear = Hear::new(3.0, Barrier::Clear);
    scene(9.0, |s, t| s.set_state(&loud(|st| st.engines = Engines { on: (0.3..6.3).contains(&t), effort, jets, hear, ..Default::default() })))
}

fn bridge() -> Vec<f32> {
    let hear = Hear::new(20.0, Barrier::Hull);
    let mut hit = false;
    scene(4.0, |s, t| {
        s.set_state(&loud(|st| {
            if (0.25..1.8).contains(&t) {
                st.slides.push(Slide { case: 1, speed_mps: 4.0, mass_kg: 60.0, hear });
            }
        }));
        if t >= 1.8 && !hit {
            s.event(Event::Impact { speed_mps: 6.0, mass_kg: 60.0, hear });
            hit = true;
        }
    })
}

fn levels(samples: &[f32]) -> (f64, f64) {
    let m = measure::measure(samples);
    (m.peak_db, m.loud_db)
}

fn slam(speed_mps: f32, mass_kg: f32, hear: Hear) -> Vec<f32> {
    once(2.8, Event::Impact { speed_mps, mass_kg, hear })
}

fn engines_full(hear: Hear) -> impl FnMut(&mut ShipState) {
    move |st| st.engines = Engines { on: true, effort: 1.0, jets: 0.5, hear, ..Default::default() }
}

/// Full power, a case breaks loose slowly, gathers speed and hits.
fn bridge_break_loose() -> Vec<f32> {
    let hear = Hear::new(20.0, Barrier::Hull);
    let mut hit = false;
    scene(6.0, |s, t| {
        s.set_state(&loud(|st| {
            engines_full(hear)(st);
            if (2.0..4.2).contains(&t) {
                st.slides.push(Slide { case: 1, speed_mps: 0.05 + 4.0 * ((t - 2.0) / 1.5).min(1.0), mass_kg: 60.0, hear });
            }
        }));
        if t >= 4.2 && !hit {
            s.event(Event::Impact { speed_mps: 6.0, mass_kg: 60.0, hear });
            hit = true;
        }
    })
}

/// Short sounds against the engines, band by band.
fn over_engines(md: &mut impl Write) -> std::io::Result<()> {
    let bridge = Hear::new(20.0, Barrier::Hull);
    // A case that breaks loose and does not move yet: the knock alone.
    let knock = scene(1.5, |s, t| s.set_state(&loud(|st| {
        if t >= 0.3 {
            st.slides.push(Slide { case: 1, speed_mps: 0.0, mass_kg: 60.0, hear: bridge });
        }
    })));
    let engines = |hear| scene(8.0, |s, _| s.set_state(&loud(engines_full(hear))));
    let worst = engines(Hear::new(3.0, Barrier::Clear));
    let through = engines(bridge);
    writeln!(md, "\n## Over full engines (loudest 46 ms per band, dBFS)\n\nEngines through the hull is what a game would send to the bridge (20 m, Hull). Engines at 3 m clear is the worst case. All other rows are heard on the bridge.\n\n| sound | peak | 150-600 | 600-2500 |\n|---|---|---|---|")?;
    let rows = [
        ("break-loose knock", knock),
        ("latch secure", once(1.2, Event::Latch { latch: Latch::Secure, hear: bridge })),
        ("latch refused", once(1.2, Event::Latch { latch: Latch::Refused, hear: bridge })),
        ("junction bad (0.8 / 0.7 / 0.5)", junction(0.8, 0.7, 0.5, bridge)),
        ("full engines, through the hull", through),
        ("full engines, 3 m clear", worst),
    ];
    for (name, x) in rows {
        writeln!(md, "| {name} | {:.1} | {:.1} | {:.1} |", levels(&x).0, measure::band_db(&x, 150.0, 600.0), measure::band_db(&x, 600.0, 2500.0))?;
    }
    writeln!(md, "\n## Scrape alone (2 m, from 0.6 s on, so without the knock)\n\n| file | peak | loud |\n|---|---|---|")?;
    let near = Hear::new(2.0, Barrier::Clear);
    for (name, speed, mass) in [("slow light", 0.6, 15.0), ("medium", 2.5, 60.0), ("fast heavy", 6.5, 240.0)] {
        let (peak, loud) = levels(&slide(speed, mass, near)[RATE * 3 / 5..]);
        writeln!(md, "| {name} | {peak:.1} | {loud:.1} |")?;
    }
    Ok(())
}

/// What the pilot gets, and whether a slam stands out from the scrape of the same crate.
fn comparisons(md: &mut impl Write) -> std::io::Result<()> {
    let (near, bridge) = (Hear::new(2.0, Barrier::Clear), Hear::new(20.0, Barrier::Hull));
    writeln!(md, "\n## Bridge (20 m, hull)\n\n| sound | peak | loud |\n|---|---|---|")?;
    let rows = [
        ("engines cruise (3 m, clear, for reference)", engines(0.2, 0.05)),
        ("latch secure", once(1.2, Event::Latch { latch: Latch::Secure, hear: bridge })),
        ("latch refused", once(1.2, Event::Latch { latch: Latch::Refused, hear: bridge })),
        ("slide 4 m/s 60 kg, breaking loose included", slide(4.0, 60.0, bridge)),
        ("impact 6 m/s 60 kg", slam(6.0, 60.0, bridge)),
        ("reactor load 0.3", reactor(0.3, bridge)),
        ("junction bad (damage 0.8, load 0.7, heat 0.5)", junction(0.8, 0.7, 0.5, bridge)),
        ("sparks 1.0", once(1.8, Event::Sparks { strength: 1.0, hear: bridge })),
        ("landing 3 m/s", once(3.5, Event::Landing { sink_mps: 3.0, hear: bridge })),
    ];
    for (name, samples) in rows {
        let (peak, loud) = levels(&samples);
        writeln!(md, "| {name} | {peak:.1} | {loud:.1} |")?;
    }
    writeln!(md, "\n## Slam over scrape (same crate, slide at 4 m/s; dB the impact is above it)\n\n| where | kg | impact m/s | peak | loud | impact peak dBFS |\n|---|---|---|---|---|---|")?;
    for (place, hear) in [("2 m", near), ("bridge", bridge)] {
        for mass in [15.0, 60.0, 240.0] {
            let (slide_peak, slide_loud) = levels(&slide(4.0, mass, hear)[RATE * 3 / 5..]);
            for speed in [4.0, 6.0] {
                let (peak, loud) = levels(&slam(speed, mass, hear));
                writeln!(md, "| {place} | {mass} | {speed} | {:+.1} | {:+.1} | {peak:.1} |", peak - slide_peak, loud - slide_loud)?;
            }
        }
    }
    Ok(())
}

fn hull(stress: f32) -> Vec<f32> {
    let hear = Hear::new(3.0, Barrier::Clear);
    scene(10.0, |s, t| s.set_state(&loud(|st| st.hull = Hull { stress: if (0.3..8.0).contains(&t) { stress } else { 0.0 }, hear })))
}

fn reactor(load: f32, hear: Hear) -> Vec<f32> {
    scene(10.0, |s, t| s.set_state(&loud(|st| st.reactor = Reactor { running: (0.3..5.5).contains(&t), load, hear, ..Default::default() })))
}

fn junction(damage: f32, load: f32, heat: f32, hear: Hear) -> Vec<f32> {
    let on = |x: f32, t: f32| if (0.3..4.3).contains(&t) { x } else { 0.0 };
    scene(5.0, |s, t| s.set_state(&loud(|st| st.junction = Junction { damage: on(damage, t), load, heat: on(heat, t), hear })))
}

fn reactor_start() -> Vec<f32> {
    let hear = Hear::new(3.0, Barrier::Clear);
    let mut sent = false;
    scene(6.5, |s, t| {
        if t >= 0.3 {
            if !sent {
                s.event(Event::ReactorStart { hear });
                sent = true;
            }
            s.set_state(&loud(|st| st.reactor = Reactor { running: true, load: 0.3, hear, ..Default::default() }));
        }
    })
}

/// Engines and reactor running, then the breaker.
fn reactor_scram() -> Vec<f32> {
    let hear = Hear::new(3.0, Barrier::Clear);
    let mut sent = false;
    scene(9.0, |s, t| {
        if t >= 3.0 && !sent {
            s.event(Event::Scram { hear });
            sent = true;
        }
        s.set_state(&loud(|st| {
            st.engines = Engines { on: true, effort: 0.5, jets: 0.0, hear, ..Default::default() };
            st.reactor = Reactor { running: t < 3.0, load: 0.6, hear, ..Default::default() };
        }))
    })
}

/// Start, run, stop.
fn motor(hear: Hear, ramp: bool) -> Vec<f32> {
    let run = if ramp { 4.0 } else { 1.6 };
    scene(run + 2.0, |s, t| {
        s.set_state(&loud(|st| {
            let m = Motor { moving: (0.3..0.3 + run).contains(&t), hear };
            if ramp { st.ramp = m } else { st.door = m }
        }))
    })
}

fn extinguisher(on_fire: bool, dry: bool) -> Vec<f32> {
    let hear = Hear::new(2.0, Barrier::Clear);
    scene(4.0, |s, t| {
        s.set_state(&loud(|st| {
            let held = (0.3..3.0).contains(&t);
            st.extinguisher = Extinguisher { spraying: held, dry: held && dry, on_fire, hear };
        }))
    })
}

fn fire(intensity: f32) -> Vec<f32> {
    let hear = Hear::new(2.0, Barrier::Clear);
    scene(7.0, |s, t| s.set_state(&loud(|st| st.fire = Fire { intensity: if (0.3..5.5).contains(&t) { intensity } else { 0.0 }, hear })))
}

fn alarm(level: AlarmLevel, hear: Hear) -> Vec<f32> {
    scene(7.0, |s, t| s.set_state(&loud(|st| st.alarm = Alarm { level: if (0.3..5.9).contains(&t) { level } else { AlarmLevel::Off }, hear })))
}

fn coffee(hear: Hear) -> Vec<f32> {
    once(9.2, Event::Coffee { hear })
}

/// Who stands where in the key scene.
struct Listener {
    engines: Hear,
    hull: Hear,
    reactor: Hear,
    junction: Hear,
    cargo: Hear,
    mess: Hear,
}

fn pilot() -> Listener {
    let through = |m| Hear::new(m, Barrier::Hull);
    Listener { engines: through(20.0), hull: Hear::new(4.0, Barrier::Clear), reactor: through(18.0), junction: through(14.0), cargo: through(20.0), mess: Hear::new(8.0, Barrier::Door { open: 0.5 }) }
}

fn below_deck() -> Listener {
    let near = |m| Hear::new(m, Barrier::Clear);
    Listener { engines: near(9.0), hull: near(3.0), reactor: near(7.0), junction: near(5.0), cargo: near(4.0), mess: Hear::new(14.0, Barrier::Hull) }
}

/// The round's key scene: calm, a hard turn, a case loose, the slam, the fault, the catch, coffee.
fn key_scene(l: Listener) -> Vec<f32> {
    let events = [
        (20.0, Event::Impact { speed_mps: 6.0, mass_kg: 60.0, hear: l.cargo }),
        (20.15, Event::Sparks { strength: 0.9, hear: l.junction }),
        (22.0, Event::Latch { latch: Latch::Refused, hear: l.cargo }),
        (27.0, Event::Latch { latch: Latch::Secure, hear: l.cargo }),
        (48.0, Event::Coffee { hear: l.mess }),
    ];
    let mut next = 0;
    let ramp = |t: f32, from: f32, to: f32| ((t - from) / (to - from)).clamp(0.0, 1.0);
    scene(60.0, |s, t| {
        while events.get(next).is_some_and(|e| t >= e.0) {
            s.event(events[next].1);
            next += 1;
        }
        // Into the turn at 15 s, eased off from 27.5 s.
        let turn = ramp(t, 15.0, 15.8) - ramp(t, 27.5, 30.0);
        let effort = 0.2 + 0.8 * turn;
        s.set_state(&loud(|st| {
            st.engines = Engines { on: true, effort, jets: 0.05 + 0.95 * turn, hear: l.engines, ..Default::default() };
            st.hull = Hull { stress: 0.8 * (ramp(t, 15.0, 18.0) - ramp(t, 27.5, 30.0)), hear: l.hull };
            st.reactor = Reactor { running: true, load: 0.3 + 0.4 * turn, hear: l.reactor, ..Default::default() };
            let damage = if (20.15..45.0).contains(&t) { 0.6 } else { 0.0 };
            st.junction = Junction { damage, load: effort, heat: 0.0, hear: l.junction };
            let speed = if (17.0..20.0).contains(&t) {
                Some(0.3 + 3.7 * ramp(t, 17.0, 19.6))
            } else if (23.0..24.6).contains(&t) {
                // It slides back a bit.
                Some(0.9)
            } else {
                None
            };
            if let Some(speed_mps) = speed {
                st.slides.push(Slide { case: 1, speed_mps, mass_kg: 60.0, hear: l.cargo });
            }
        }))
    })
}

/// Levels of a key scene over time.
fn timeline(md: &mut impl Write, name: &str, x: &[f32]) -> std::io::Result<()> {
    writeln!(md, "\n## {name}\n\n| s | loudest 400 ms | peak |\n|---|---|---|")?;
    for (i, w) in x.chunks(5 * RATE).enumerate() {
        let (peak, loud) = levels(w);
        writeln!(md, "| {}-{} | {loud:.1} | {peak:.1} |", i * 5, i * 5 + 5)?;
    }
    writeln!(md, "\nSamples at or above 0.99: {}.", measure::measure(x).clipped)
}

/// The slam has to tower over the knock of the same case. The mixer's seed varies by the events
/// before, so this takes several.
fn slam_over_knock(md: &mut impl Write) -> std::io::Result<()> {
    let bridge = Hear::new(20.0, Barrier::Hull);
    writeln!(md, "\n## Slam over break-loose knock (bridge, 60 kg, 6 m/s)\n\n| take | knock peak | slam peak | above |\n|---|---|---|---|")?;
    for take in 0..6 {
        let one = |knock: bool| {
            let mut s = ShipSound::new(1000 + take);
            s.set_state(&ShipState { volume: 1.0, ..Default::default() });
            if knock {
                s.set_state(&loud(|st| st.slides.push(Slide { case: 1, speed_mps: 0.0, mass_kg: 60.0, hear: bridge })));
            } else {
                s.event(Event::Impact { speed_mps: 6.0, mass_kg: 60.0, hear: bridge });
            }
            let mut out = vec![0.0; RATE * 2];
            s.render(&mut out);
            levels(&left(&out)).0
        };
        let (k, i) = (one(true), one(false));
        writeln!(md, "| {take} | {k:.1} | {i:.1} | {:+.1} |", i - k)?;
    }
    Ok(())
}

/// The issue asks that these can be told apart.
fn spectra(md: &mut impl Write) -> std::io::Result<()> {
    let near = Hear::new(3.0, Barrier::Clear);
    writeln!(md, "\n## Slide, engines, reactor\n\n| sound | <150 | 150-600 | 600-2500 | >2500 | centroid Hz |\n|---|---|---|---|---|---|")?;
    let rows = [("slide 2.5 m/s 60 kg", slide(2.5, 60.0, near)), ("engines cruise", engines(0.2, 0.05)), ("reactor load 0.3", reactor(0.3, near))];
    for (name, samples) in rows {
        let m = measure::measure(&samples);
        let [a, b, c, d] = m.bands.map(|x| x * 100.0);
        writeln!(md, "| {name} | {a:.0}% | {b:.0}% | {c:.0}% | {d:.0}% | {:.0} |", m.centroid_hz)?;
    }
    Ok(())
}

fn write_wav(path: &Path, samples: &[f32]) -> std::io::Result<()> {
    let data = (samples.len() * 4) as u32;
    let mut f = Vec::with_capacity(44 + data as usize);
    f.extend_from_slice(b"RIFF");
    f.extend_from_slice(&(36 + data).to_le_bytes());
    f.extend_from_slice(b"WAVEfmt ");
    f.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 2] {
        f.extend_from_slice(&v.to_le_bytes());
    }
    f.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    f.extend_from_slice(&(SAMPLE_RATE * 4).to_le_bytes());
    for v in [4u16, 16] {
        f.extend_from_slice(&v.to_le_bytes());
    }
    f.extend_from_slice(b"data");
    f.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        // The measured signal in both ears.
        let v = ((s * i16::MAX as f32).round() as i16).to_le_bytes();
        f.extend_from_slice(&[v[0], v[1], v[0], v[1]]);
    }
    std::fs::write(path, f)
}

/// Seconds it takes to render 10 s with every implemented voice busy.
fn speed() -> f64 {
    let state = loud(|st| {
        st.engines = Engines { on: true, effort: 1.0, jets: 1.0, hear: Hear::HERE, ..Default::default() };
        st.slides = (0..4).map(|case| Slide { case, speed_mps: 8.0, mass_kg: 240.0, hear: Hear::HERE }).collect();
        st.hull = Hull { stress: 1.0, hear: Hear::HERE };
        st.reactor = Reactor { running: true, load: 1.0, hear: Hear::HERE, ..Default::default() };
        st.junction = Junction { damage: 1.0, load: 1.0, heat: 1.0, hear: Hear::HERE };
        st.ramp = Motor { moving: true, hear: Hear::HERE };
        st.door = Motor { moving: true, hear: Hear::HERE };
        st.extinguisher = Extinguisher { spraying: true, dry: false, on_fire: true, hear: Hear::HERE };
        st.fire = Fire { intensity: 1.0, hear: Hear::HERE };
        st.alarm = Alarm { level: AlarmLevel::Danger, hear: Hear::HERE };
    });
    let mut s = ShipSound::new(1);
    let mut chunk = [0.0; FRAME * 2];
    let start = std::time::Instant::now();
    for i in 0..600 {
        s.set_state(&state);
        s.event(Event::Coffee { hear: Hear::HERE });
        // Keeps the one-shot pool full.
        s.event(Event::Impact { speed_mps: 12.0, mass_kg: 240.0, hear: Hear::HERE });
        s.event(Event::Latch { latch: [Latch::Secure, Latch::Release, Latch::Refused][i % 3], hear: Hear::HERE });
        s.event([Event::Landing { sink_mps: 8.0, hear: Hear::HERE }, Event::Sparks { strength: 1.0, hear: Hear::HERE }, Event::ReactorStart { hear: Hear::HERE }][i % 3]);
        s.render(&mut chunk);
        std::hint::black_box(&chunk);
    }
    start.elapsed().as_secs_f64()
}

fn main() -> std::io::Result<()> {
    let Some(dir) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: render <outdir>");
        std::process::exit(2);
    };
    std::fs::create_dir_all(&dir)?;
    table::render(&dir)?;
    if std::env::args().nth(2).as_deref() == Some("table") {
        return Ok(());
    }
    takes::render(&dir.join("takes"))?;
    if std::env::args().nth(2).as_deref() == Some("takes") {
        return Ok(());
    }
    let near = Hear::new(2.0, Barrier::Clear);
    let impact = |speed_mps, mass_kg| once(2.6, Event::Impact { speed_mps, mass_kg, hear: near });
    let latch = |latch, hear| once(1.2, Event::Latch { latch, hear });
    let room = Hear::new(3.0, Barrier::Clear);
    let files: Vec<(&str, Vec<f32>)> = vec![
        ("slide_slow_light", slide(0.6, 15.0, near)),
        ("slide_medium", slide(2.5, 60.0, near)),
        ("slide_fast_heavy", slide(6.5, 240.0, near)),
        ("impact_soft", impact(1.0, 15.0)),
        ("impact_medium", impact(4.0, 60.0)),
        ("impact_hard", impact(11.0, 240.0)),
        ("latch_secure", latch(Latch::Secure, near)),
        ("latch_release", latch(Latch::Release, near)),
        ("latch_refused", latch(Latch::Refused, near)),
        ("latch_secure_bridge", latch(Latch::Secure, Hear::new(20.0, Barrier::Hull))),
        ("engines_cruise", engines(0.2, 0.05)),
        ("engines_half", engines(0.5, 0.25)),
        ("engines_full", engines(1.0, 0.7)),
        ("bridge_slide_impact", bridge()),
        ("bridge_break_loose", bridge_break_loose()),
        ("hull_low", hull(0.3)),
        ("hull_mid", hull(0.6)),
        ("hull_high", hull(1.0)),
        ("landing_soft", once(3.5, Event::Landing { sink_mps: 0.8, hear: room })),
        ("landing_medium", once(3.5, Event::Landing { sink_mps: 3.0, hear: room })),
        ("landing_hard", once(3.5, Event::Landing { sink_mps: 7.0, hear: room })),
        ("reactor_idle", reactor(0.0, room)),
        ("reactor_cruise", reactor(0.3, room)),
        ("reactor_full", reactor(1.0, room)),
        ("junction_light", junction(0.25, 0.5, 0.0, room)),
        ("junction_bad", junction(0.6, 0.7, 0.3, room)),
        ("junction_burning", junction(1.0, 1.0, 1.0, room)),
        ("reactor_start", reactor_start()),
        ("reactor_scram", reactor_scram()),
        ("sparks_weak", once(1.8, Event::Sparks { strength: 0.2, hear: room })),
        ("sparks_medium", once(1.8, Event::Sparks { strength: 0.5, hear: room })),
        ("sparks_hard", once(1.8, Event::Sparks { strength: 1.0, hear: room })),
        ("ramp", motor(near, true)),
        ("ramp_door_shut", motor(Hear::new(10.0, Barrier::Door { open: 0.0 }), true)),
        ("ramp_bridge", motor(Hear::new(20.0, Barrier::Hull), true)),
        ("door", motor(near, false)),
        ("door_door_shut", motor(Hear::new(10.0, Barrier::Door { open: 0.0 }), false)),
        ("door_bridge", motor(Hear::new(20.0, Barrier::Hull), false)),
        ("extinguisher_spray", extinguisher(false, false)),
        ("extinguisher_on_fire", extinguisher(true, false)),
        ("extinguisher_dry", extinguisher(false, true)),
        ("fire_low", fire(0.15)),
        ("fire_mid", fire(0.5)),
        ("fire_high", fire(1.0)),
        ("alarm_warn", alarm(AlarmLevel::Warn, near)),
        ("alarm_danger", alarm(AlarmLevel::Danger, near)),
        ("alarm_danger_door_shut", alarm(AlarmLevel::Danger, Hear::new(8.0, Barrier::Door { open: 0.0 }))),
        ("coffee_near", coffee(near)),
        ("coffee_mess_door", coffee(Hear::new(8.0, Barrier::Door { open: 0.0 }))),
        ("coffee_bridge", coffee(pilot().mess)),
        ("key_scene_bridge", key_scene(pilot())),
        ("key_scene_hold", key_scene(below_deck())),
    ];

    let mut md = std::fs::File::create(dir.join("metrics.md"))?;
    writeln!(md, "Levels in dBFS. `loud` is the RMS of the loudest 400 ms. LUFS is ITU-R BS.1770, gated, over 400 ms blocks (every file is long enough).\n")?;
    writeln!(md, "| file | s | peak | RMS | loud | LUFS | n>=0.99 | max step | <150 | 150-600 | 600-2500 | >2500 | centroid Hz |")?;
    writeln!(md, "|---|---|---|---|---|---|---|---|---|---|---|---|---|")?;
    let mut overview = image::Image::new(3 * 520, 4 * 248);
    let mut overview2 = image::Image::new(3 * 520, 6 * 248);
    let mut overview3 = image::Image::new(3 * 520, 6 * 248);
    for (name, samples) in &files {
        write_wav(&dir.join(format!("{name}.wav")), samples)?;
        spectrogram::spectrogram(&format!("{name}.wav"), samples, 800, 360).save(&dir.join(format!("{name}.png")))?;
        let grid = ["slide_slow_light", "slide_medium", "slide_fast_heavy", "impact_soft", "impact_medium", "impact_hard", "latch_secure", "latch_release", "latch_refused", "engines_cruise", "engines_half", "engines_full"];
        if let Some(i) = grid.iter().position(|g| g == name) {
            overview.paste(&spectrogram::spectrogram(name, samples, 420, 200), i % 3 * 520, i / 3 * 248);
        }
        let grid2 = ["hull_low", "hull_mid", "hull_high", "landing_soft", "landing_medium", "landing_hard", "reactor_idle", "reactor_cruise", "reactor_full", "junction_light", "junction_bad", "junction_burning", "sparks_weak", "sparks_medium", "sparks_hard", "reactor_start", "reactor_scram"];
        if let Some(i) = grid2.iter().position(|g| g == name) {
            overview2.paste(&spectrogram::spectrogram(name, samples, 420, 200), i % 3 * 520, i / 3 * 248);
        }
        let grid3 = ["ramp", "ramp_door_shut", "ramp_bridge", "door", "door_door_shut", "door_bridge", "extinguisher_spray", "extinguisher_on_fire", "extinguisher_dry", "fire_low", "fire_mid", "fire_high", "alarm_warn", "alarm_danger", "alarm_danger_door_shut", "coffee_near", "coffee_mess_door", "coffee_bridge"];
        if let Some(i) = grid3.iter().position(|g| g == name) {
            overview3.paste(&spectrogram::spectrogram(name, samples, 420, 200), i % 3 * 520, i / 3 * 248);
        }
        let m = measure::measure(samples);
        let [a, b, c, d] = m.bands.map(|x| x * 100.0);
        writeln!(
            md,
            "| {name} | {:.2} | {:.1} | {:.1} | {:.1} | {:.1} | {} | {:.3} | {a:.0}% | {b:.0}% | {c:.0}% | {d:.0}% | {:.0} |",
            m.seconds, m.peak_db, m.rms_db, m.loud_db, m.lufs, m.clipped, m.max_step, m.centroid_hz
        )?;
    }
    comparisons(&mut md)?;
    spectra(&mut md)?;
    over_engines(&mut md)?;
    slam_over_knock(&mut md)?;
    for (name, x) in files.iter().filter(|f| f.0.starts_with("key_scene")) {
        timeline(&mut md, name, x)?;
    }
    overview3.save(&dir.join("overview3.png"))?;
    overview2.save(&dir.join("overview2.png"))?;
    overview.save(&dir.join("overview.png"))?;
    writeln!(md, "\nRender speed: 10 s with every lasting voice, 4 slides and a full one-shot pool: {:.0}x real time.", 10.0 / speed())?;
    print!("{}", std::fs::read_to_string(dir.join("metrics.md"))?);
    Ok(())
}
