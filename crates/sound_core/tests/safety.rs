use sound_core::*;
use std::time::Instant;

const RATE: usize = SAMPLE_RATE as usize;

fn render(s: &mut ShipSound, n: usize) -> Vec<f32> {
    let mut out = vec![0.0; n];
    s.render(&mut out);
    out
}

fn bounded(out: &[f32]) {
    assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1.0));
}

/// Every implemented voice, at its loudest.
fn busy() -> (ShipSound, ShipState) {
    let state = ShipState {
        volume: 1.0,
        engines: Engines { on: true, effort: 1.0, jets: 1.0, hear: Hear::HERE },
        slides: (0..9).map(|case| Slide { case, speed_mps: 8.0, mass_kg: 240.0, hear: Hear::HERE }).collect(),
        ..Default::default()
    };
    let mut s = ShipSound::new(7);
    s.set_state(&state);
    for i in 0..40 {
        s.event(Event::Impact { speed_mps: 12.0, mass_kg: 240.0, hear: Hear::HERE });
        s.event(Event::Latch { latch: [Latch::Secure, Latch::Release, Latch::Refused][i % 3], hear: Hear::HERE });
    }
    (s, state)
}

fn every_event(x: f32, hear: Hear) -> [Event; 9] {
    [
        Event::Impact { speed_mps: x, mass_kg: x, hear },
        Event::Latch { latch: Latch::Secure, hear },
        Event::Latch { latch: Latch::Release, hear },
        Event::Latch { latch: Latch::Refused, hear },
        Event::Landing { sink_mps: x, hear },
        Event::ReactorStart { hear },
        Event::Scram { hear },
        Event::Sparks { strength: x, hear },
        Event::Coffee { hear },
    ]
}

#[test]
fn hostile_input_stays_finite_and_bounded() {
    let values = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1e30, -1.0, 0.0, 1e-40, 5.0, 1e30];
    let mut s = ShipSound::new(1);
    for (i, &x) in values.iter().cycle().take(90).enumerate() {
        let y = values[(i * 7 + 3) % values.len()];
        for barrier in [Barrier::Clear, Barrier::Door { open: x }, Barrier::Hull, Barrier::Outside] {
            let hear = Hear::new(y, barrier);
            s.set_state(&ShipState {
                volume: if i % 3 == 0 { x } else { 1.0 },
                engines: Engines { on: i % 5 != 0, effort: x, jets: y, hear },
                slides: (0..i as u32 % 7).map(|c| Slide { case: c % 5, speed_mps: x, mass_kg: y, hear }).collect(),
                hull: Hull { stress: x, hear },
                fire: Fire { intensity: y, hear },
                ..Default::default()
            });
            for e in every_event(x, hear) {
                s.event(e);
            }
            bounded(&render(&mut s, 257));
        }
    }
    bounded(&render(&mut s, RATE));
}

#[test]
fn voices_are_bounded_and_end() {
    let (mut s, mut state) = busy();
    // Engines, four slides, the one-shot pool.
    assert_eq!(s.active_voices(), 1 + 4 + 16);
    for i in 0..200 {
        state.slides = (i..i + 9).map(|case| Slide { case, speed_mps: 3.0, mass_kg: 60.0, hear: Hear::HERE }).collect();
        s.set_state(&state);
        s.event(Event::Impact { speed_mps: 6.0, mass_kg: 60.0, hear: Hear::HERE });
        bounded(&render(&mut s, 735));
        assert!(s.active_voices() <= 21);
    }
    s.set_state(&ShipState::default());
    render(&mut s, 10 * RATE);
    assert_eq!(s.active_voices(), 0);
    assert!(render(&mut s, 1000).iter().all(|&x| x == 0.0));
}

#[test]
fn default_and_reset_are_exactly_silent() {
    let mut s = ShipSound::new(3);
    s.set_state(&ShipState::default());
    assert!(render(&mut s, RATE).iter().all(|&x| x == 0.0));
    s.set_state(&ShipState { volume: 1.0, ..Default::default() });
    assert!(render(&mut s, RATE).iter().all(|&x| x == 0.0));

    let (mut s, state) = busy();
    render(&mut s, 5000);
    s.reset();
    assert_eq!(s.active_voices(), 0);
    assert!(render(&mut s, RATE).iter().all(|&x| x == 0.0));
    s.set_state(&state);
    assert!(render(&mut s, RATE).iter().any(|&x| x != 0.0));
}

#[test]
fn chunk_size_does_not_change_the_samples() {
    let run = |chunks: &[usize]| {
        let mut s = ShipSound::new(11);
        let mut out = Vec::new();
        let mut sizes = chunks.iter().cycle();
        let slide = |speed_mps| Slide { case: 4, speed_mps, mass_kg: 60.0, hear: Hear::new(6.0, Barrier::Door { open: 0.4 }) };
        // Calls happen at fixed sample positions, whatever the chunks in between.
        for step in 0..6 {
            let mut state = ShipState { volume: 1.0 - step as f32 * 0.1, ..Default::default() };
            state.engines = Engines { on: step != 3, effort: step as f32 / 5.0, jets: 0.5, hear: Hear::HERE };
            state.slides = if step % 3 == 2 { vec![] } else { vec![slide(1.0 + step as f32)] };
            s.set_state(&state);
            for e in every_event(5.0, Hear::HERE) {
                s.event(e);
            }
            let end = out.len() + 7000;
            while out.len() < end {
                let n = (*sizes.next().unwrap()).min(end - out.len());
                out.extend(render(&mut s, n));
            }
        }
        out
    };
    let whole = run(&[7000]);
    assert!(whole == run(&[1, 17, 256, 3, 1024]));
    assert!(whole == run(&[735]));
}

#[test]
fn renders_faster_than_real_time() {
    // Best of three: the machine is shared.
    let best = (0..3)
        .map(|_| {
            let (mut s, _) = busy();
            let start = Instant::now();
            // Within the life of the one-shots, so all of them play.
            render(&mut s, RATE / 2);
            start.elapsed().as_secs_f64()
        })
        .fold(f64::MAX, f64::min);
    assert!(best < 0.25, "0.5 s of audio took {best:.3} s");
}

#[test]
fn can_move_to_the_audio_thread() {
    fn send<T: Send>() {}
    send::<ShipSound>();
}
