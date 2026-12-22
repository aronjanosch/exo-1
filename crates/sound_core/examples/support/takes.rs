//! Both takes of the slam and the latch, several in a row, dry, in the hold and through the shut
//! door: stereo WAVs, a waveform over a spectrogram each, and `takes.md`.
use super::image::Image;
use super::{measure, spectrogram};
use sound_core::*;
use std::io::Write;
use std::path::Path;

const RATE: usize = SAMPLE_RATE as usize;
const WIDTH: usize = 1400;

/// Stereo, the events at their times.
fn take(part: Part, t: Take, seed: u64, seconds: f32, events: &[(f32, Event)]) -> Vec<f32> {
    let mut s = ShipSound::new(seed);
    s.set_take(part, t);
    let mut out = vec![0.0; (seconds * 60.0) as usize * (RATE / 60) * 2];
    let mut next = 0;
    for (i, chunk) in out.chunks_mut(RATE / 60 * 2).enumerate() {
        while events.get(next).is_some_and(|e| i as f32 / 60.0 >= e.0) {
            s.event(events[next].1);
            next += 1;
        }
        s.render(chunk);
    }
    out
}

fn left(x: &[f32]) -> Vec<f32> {
    x.iter().step_by(2).copied().collect()
}

fn peak(x: &[f32]) -> f64 {
    20.0 * f64::from(x.iter().fold(1e-9f32, |m, v| m.max(v.abs()))).log10()
}

/// The loudest window of `ms`, RMS in dB.
fn loudest(x: &[f32], ms: usize) -> f64 {
    let n = RATE * ms / 1000;
    let most = x.windows(n).step_by(n / 4).map(|w| w.iter().map(|&v| f64::from(v * v)).sum::<f64>() / n as f64).fold(1e-12, f64::max);
    10.0 * most.log10()
}

fn level(x: &[f32]) -> f64 {
    10.0 * (x.iter().map(|&v| f64::from(v * v)).sum::<f64>() / x.len() as f64).max(1e-12).log10()
}

fn picture(path: &Path, name: &str, x: &[f32]) -> std::io::Result<()> {
    const H: usize = 160;
    let spec = spectrogram::spectrogram(name, x, WIDTH, 320);
    let mut img = Image::new(spec.w, H + spec.h);
    for col in 0..WIDTH {
        let from = col * x.len() / WIDTH;
        let to = ((col + 1) * x.len() / WIDTH).max(from + 1).min(x.len());
        let (lo, hi) = x[from..to].iter().fold((0.0f32, 0.0f32), |(l, h), &v| (l.min(v), h.max(v)));
        let y = |v: f32| (H as f32 / 2.0 * (1.0 - v.clamp(-1.0, 1.0))) as usize;
        for row in y(hi)..=y(lo).min(H - 1) {
            img.set(44 + col, row, [120, 220, 255]);
        }
        img.set(44 + col, 0, [90, 40, 40]);
        img.set(44 + col, H - 1, [90, 40, 40]);
    }
    img.paste(&spec, 0, H);
    img.save(path)
}

fn wav(path: &Path, stereo: &[f32]) -> std::io::Result<()> {
    let data = (stereo.len() * 2) as u32;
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
    for s in stereo {
        f.extend_from_slice(&((s * i16::MAX as f32).round() as i16).to_le_bytes());
    }
    std::fs::write(path, f)
}

pub fn render(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut md = std::fs::File::create(dir.join("takes.md"))?;
    let places = [
        ("dry", Hear::new(2.0, Barrier::Clear)),
        ("hold", Hear::new(3.0, Barrier::Clear).in_room(Room::Hold)),
        ("bridge_door_shut", Hear::new(18.0, Barrier::Door { open: 0.0 }).in_room(Room::Hold)),
    ];
    writeln!(md, "Levels in dBFS, left ear. One event each, mean over 12 seeds.\n\n| sound | where | take | peak | loudest 100 ms | loudest 400 ms |\n|---|---|---|---|---|---|")?;
    let kinds: [(&str, Part, fn(Hear) -> Event); 4] = [
        ("slam", Part::Slam, |hear| Event::Impact { speed_mps: 7.0, mass_kg: 60.0, hear }),
        ("latch_secure", Part::Latch, |hear| Event::Latch { latch: Latch::Secure, hear }),
        ("latch_release", Part::Latch, |hear| Event::Latch { latch: Latch::Release, hear }),
        ("latch_refused", Part::Latch, |hear| Event::Latch { latch: Latch::Refused, hear }),
    ];
    for (name, part, event) in kinds {
        for (place, hear) in &places {
            for t in [Take::A, Take::B] {
                let mut m = [0.0; 3];
                for seed in 0..12 {
                    let x = left(&take(part, t, seed, 1.8, &[(0.0, event(*hear))]));
                    for (sum, v) in m.iter_mut().zip([peak(&x), loudest(&x, 100), loudest(&x, 400)]) {
                        *sum += v / 12.0;
                    }
                }
                writeln!(md, "| {name} | {place} | {t:?} {} | {:.1} | {:.1} | {:.1} |", part.take_name(t).unwrap_or("-"), m[0], m[1], m[2])?;
            }
        }
    }

    writeln!(md, "\n## Files\n\n| file | peak | n>=0.99 |\n|---|---|---|")?;
    for (place, hear) in &places {
        for t in [Take::A, Take::B] {
            let slam = |speed_mps| Event::Impact { speed_mps, mass_kg: 60.0, hear: *hear };
            let latch = |latch| Event::Latch { latch, hear: *hear };
            let files = [
                ("slam", Part::Slam, 12.0, vec![(0.2, slam(5.2)), (4.2, slam(6.0)), (8.2, slam(18.0))]),
                ("latch", Part::Latch, 10.5, vec![(0.2, latch(Latch::Secure)), (1.5, latch(Latch::Secure)), (2.8, latch(Latch::Secure)), (4.1, latch(Latch::Secure)), (6.3, latch(Latch::Release)), (8.3, latch(Latch::Refused))]),
                ("thud_gentle", Part::Slam, 2.0, vec![(0.2, slam(1.4))]),
            ];
            for (kind, part, seconds, events) in files {
                if kind == "thud_gentle" && t == Take::B {
                    continue;
                }
                let x = take(part, t, 396, seconds, &events);
                let name = format!("{kind}_{t:?}_{place}");
                wav(&dir.join(format!("{name}.wav")), &x)?;
                picture(&dir.join(format!("{name}.png")), &name, &left(&x))?;
                let m = measure::measure(&left(&x));
                writeln!(md, "| {name} | {:.1} | {} |", m.peak_db, m.clipped)?;
            }
        }
    }

    writeln!(md, "\n## The knock against its slam (hold, 60 kg)\n\n| take | knock, loudest 100 ms | slam, loudest 100 ms | peaks |\n|---|---|---|---|")?;
    let hold = places[1].1;
    for t in [Take::A, Take::B] {
        let mut s = ShipSound::new(5);
        s.set_take(Part::Slam, t);
        s.set_state(&ShipState { volume: 1.0, ..Default::default() });
        s.set_state(&ShipState { volume: 1.0, slides: vec![Slide { case: 1, speed_mps: 0.0, mass_kg: 60.0, hear: hold }], ..Default::default() });
        let mut knock = vec![0.0; RATE * 2];
        s.render(&mut knock);
        let slam = take(Part::Slam, t, 5, 1.0, &[(0.0, Event::Impact { speed_mps: 7.0, mass_kg: 60.0, hear: hold })]);
        writeln!(md, "| {t:?} | {:.1} | {:.1} | {:.1} / {:.1} |", loudest(&left(&knock), 100), loudest(&left(&slam), 100), peak(&knock), peak(&slam))?;
    }

    writeln!(md, "\n## Rooms (latch A from 3 m)\n\n| room | 0-0.2 s | 0.5-0.8 s | 1.0-1.5 s |\n|---|---|---|---|")?;
    for room in [Room::Dry, Room::Hold, Room::Corridor, Room::Mess, Room::Outside] {
        let hear = Hear::new(3.0, Barrier::Clear).in_room(room);
        let x = left(&take(Part::Latch, Take::A, 3, 2.0, &[(0.0, Event::Latch { latch: Latch::Secure, hear })]));
        writeln!(md, "| {room:?} | {:.1} | {:.1} | {:.1} |", level(&x[..RATE / 5]), level(&x[RATE / 2..RATE * 4 / 5]), level(&x[RATE..RATE * 3 / 2]))?;
    }

    // What the reverbs cost: the same busy ship, dry and with every room fed.
    let cost = |rooms: bool| {
        (0..5)
            .map(|_| {
                let mut s = ShipSound::new(1);
                let hear = |i: usize| if rooms { Hear::HERE.in_room([Room::Hold, Room::Corridor, Room::Mess, Room::Outside][i % 4]) } else { Hear::HERE };
                let mut chunk = vec![0.0; RATE / 60 * 2];
                let start = std::time::Instant::now();
                for i in 0..300 {
                    s.set_state(&ShipState {
                        volume: 1.0,
                        engines: Engines { on: true, effort: 1.0, jets: 1.0, hear: hear(i / 60), ..Default::default() },
                        slides: (0..4).map(|case| Slide { case, speed_mps: 6.0, mass_kg: 60.0, hear: hear(case as usize) }).collect(),
                        ..Default::default()
                    });
                    if i % 6 == 0 {
                        s.event(Event::Impact { speed_mps: 9.0, mass_kg: 60.0, hear: hear(i / 6) });
                        s.event(Event::Latch { latch: Latch::Secure, hear: hear(i / 6 + 1) });
                    }
                    s.render(&mut chunk);
                    std::hint::black_box(&chunk);
                }
                start.elapsed().as_secs_f64()
            })
            .fold(f64::MAX, f64::min)
    };
    let (dry, wet) = (cost(false), cost(true));
    writeln!(md, "\nRender time for 5 s of a busy ship: dry {:.0} ms, four rooms fed {:.0} ms (best of 5, shared machine).", dry * 1e3, wet * 1e3)?;
    print!("{}", std::fs::read_to_string(dir.join("takes.md"))?);
    Ok(())
}
