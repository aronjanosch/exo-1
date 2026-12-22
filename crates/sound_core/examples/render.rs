//! Renders every voice to WAV with a spectrogram and `metrics.md`, for checking without ears:
//! `cargo run -p sound_core --release --example render -- <outdir>`
#[path = "support/fft.rs"]
mod fft;
#[path = "support/image.rs"]
mod image;
#[path = "support/measure.rs"]
mod measure;
#[path = "support/spectrogram.rs"]
mod spectrogram;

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
    let mut out = vec![0.0; (seconds * 60.0) as usize * FRAME];
    for (i, chunk) in out.chunks_mut(FRAME).enumerate() {
        frame(&mut s, i as f32 / 60.0);
        s.render(chunk);
    }
    out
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
    scene(9.0, |s, t| s.set_state(&loud(|st| st.engines = Engines { on: (0.3..6.3).contains(&t), effort, jets, hear })))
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

/// What the pilot gets, and whether a slam stands out from the scrape of the same crate.
fn comparisons(md: &mut impl Write) -> std::io::Result<()> {
    let (near, bridge) = (Hear::new(2.0, Barrier::Clear), Hear::new(20.0, Barrier::Hull));
    writeln!(md, "\n## Bridge (20 m, hull)\n\n| sound | peak | loud |\n|---|---|---|")?;
    let rows = [
        ("engines cruise (3 m, clear, for reference)", engines(0.2, 0.05)),
        ("latch secure", once(1.2, Event::Latch { latch: Latch::Secure, hear: bridge })),
        ("latch refused", once(1.2, Event::Latch { latch: Latch::Refused, hear: bridge })),
        ("slide 4 m/s 60 kg", slide(4.0, 60.0, bridge)),
        ("impact 6 m/s 60 kg", slam(6.0, 60.0, bridge)),
    ];
    for (name, samples) in rows {
        let (peak, loud) = levels(&samples);
        writeln!(md, "| {name} | {peak:.1} | {loud:.1} |")?;
    }
    writeln!(md, "\n## Slam over scrape (same crate, slide at 4 m/s; dB the impact is above it)\n\n| where | kg | impact m/s | peak | loud | impact peak dBFS |\n|---|---|---|---|---|---|")?;
    for (place, hear) in [("2 m", near), ("bridge", bridge)] {
        for mass in [15.0, 60.0, 240.0] {
            let (slide_peak, slide_loud) = levels(&slide(4.0, mass, hear));
            for speed in [4.0, 6.0] {
                let (peak, loud) = levels(&slam(speed, mass, hear));
                writeln!(md, "| {place} | {mass} | {speed} | {:+.1} | {:+.1} | {peak:.1} |", peak - slide_peak, loud - slide_loud)?;
            }
        }
    }
    Ok(())
}

fn write_wav(path: &Path, samples: &[f32]) -> std::io::Result<()> {
    let data = (samples.len() * 2) as u32;
    let mut f = Vec::with_capacity(44 + data as usize);
    f.extend_from_slice(b"RIFF");
    f.extend_from_slice(&(36 + data).to_le_bytes());
    f.extend_from_slice(b"WAVEfmt ");
    f.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 1] {
        f.extend_from_slice(&v.to_le_bytes());
    }
    f.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    f.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    for v in [2u16, 16] {
        f.extend_from_slice(&v.to_le_bytes());
    }
    f.extend_from_slice(b"data");
    f.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        f.extend_from_slice(&((s * i16::MAX as f32).round() as i16).to_le_bytes());
    }
    std::fs::write(path, f)
}

/// Seconds it takes to render 10 s with every implemented voice busy.
fn speed() -> f64 {
    let state = loud(|st| {
        st.engines = Engines { on: true, effort: 1.0, jets: 1.0, hear: Hear::HERE };
        st.slides = (0..4).map(|case| Slide { case, speed_mps: 8.0, mass_kg: 240.0, hear: Hear::HERE }).collect();
    });
    let mut s = ShipSound::new(1);
    let mut chunk = [0.0; FRAME];
    let start = std::time::Instant::now();
    for i in 0..600 {
        s.set_state(&state);
        // Keeps the one-shot pool full.
        s.event(Event::Impact { speed_mps: 12.0, mass_kg: 240.0, hear: Hear::HERE });
        s.event(Event::Latch { latch: [Latch::Secure, Latch::Release, Latch::Refused][i % 3], hear: Hear::HERE });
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
    let near = Hear::new(2.0, Barrier::Clear);
    let impact = |speed_mps, mass_kg| once(2.6, Event::Impact { speed_mps, mass_kg, hear: near });
    let latch = |latch, hear| once(1.2, Event::Latch { latch, hear });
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
    ];

    let mut md = std::fs::File::create(dir.join("metrics.md"))?;
    writeln!(md, "Levels in dBFS. `loud` is the RMS of the loudest 400 ms. LUFS is ITU-R BS.1770, gated, over 400 ms blocks (every file is long enough).\n")?;
    writeln!(md, "| file | s | peak | RMS | loud | LUFS | n>=0.99 | max step | <150 | 150-600 | 600-2500 | >2500 | centroid Hz |")?;
    writeln!(md, "|---|---|---|---|---|---|---|---|---|---|---|---|---|")?;
    let mut overview = image::Image::new(3 * 520, 4 * 248);
    for (name, samples) in &files {
        write_wav(&dir.join(format!("{name}.wav")), samples)?;
        spectrogram::spectrogram(&format!("{name}.wav"), samples, 800, 360).save(&dir.join(format!("{name}.png")))?;
        let grid = ["slide_slow_light", "slide_medium", "slide_fast_heavy", "impact_soft", "impact_medium", "impact_hard", "latch_secure", "latch_release", "latch_refused", "engines_cruise", "engines_half", "engines_full"];
        if let Some(i) = grid.iter().position(|g| g == name) {
            overview.paste(&spectrogram::spectrogram(name, samples, 420, 200), i % 3 * 520, i / 3 * 248);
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
    overview.save(&dir.join("overview.png"))?;
    writeln!(md, "\nRender speed: 10 s with engines, 4 slides and a full one-shot pool: {:.0}x real time.", 10.0 / speed())?;
    print!("{}", std::fs::read_to_string(dir.join("metrics.md"))?);
    Ok(())
}
