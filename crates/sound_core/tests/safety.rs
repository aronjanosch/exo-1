use sound_core::*;
use std::time::Instant;

const RATE: usize = SAMPLE_RATE as usize;

/// `frames` stereo frames, interleaved.
fn render(s: &mut ShipSound, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; 2 * frames];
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
        hull: Hull { stress: 1.0, hear: Hear::HERE },
        reactor: Reactor { running: true, load: 1.0, hear: Hear::HERE },
        junction: Junction { damage: 1.0, load: 1.0, heat: 1.0, hear: Hear::HERE },
        ramp: Motor { moving: true, hear: Hear::HERE },
        door: Motor { moving: true, hear: Hear::HERE },
        extinguisher: Extinguisher { spraying: true, dry: false, on_fire: true, hear: Hear::HERE },
        fire: Fire { intensity: 1.0, hear: Hear::HERE },
        alarm: Alarm { level: AlarmLevel::Danger, hear: Hear::HERE },
    };
    let mut s = ShipSound::new(7);
    s.set_state(&state);
    for i in 0..40 {
        s.event(Event::Impact { speed_mps: 12.0, mass_kg: 240.0, hear: Hear::HERE });
        s.event(Event::Latch { latch: [Latch::Secure, Latch::Release, Latch::Refused][i % 3], hear: Hear::HERE });
        s.event(Event::Landing { sink_mps: 8.0, hear: Hear::HERE });
        s.event(Event::Sparks { strength: 1.0, hear: Hear::HERE });
        s.event(Event::ReactorStart { hear: Hear::HERE });
        s.event(Event::Coffee { hear: Hear::HERE });
    }
    (s, state)
}

fn every_event(x: f32, hear: Hear) -> [Event; 11] {
    [
        Event::Catch { speed_mps: x, mass_kg: x, hear },
        Event::SetDown { mass_kg: x, hear },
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
        s.set_mix(Mix { set_down_db: x, latch_db: y, catch_db: y, slam_db: x, lasting_db: y, slam_mps: x });
        for barrier in [Barrier::Clear, Barrier::Door { open: x }, Barrier::Hull, Barrier::Outside] {
            let hear = Hear::new(y, barrier);
            s.set_state(&ShipState {
                volume: if i % 3 == 0 { x } else { 1.0 },
                engines: Engines { on: i % 5 != 0, effort: x, jets: y, hear },
                slides: (0..i as u32 % 7).map(|c| Slide { case: c % 5, speed_mps: x, mass_kg: y, hear }).collect(),
                hull: Hull { stress: x, hear },
                reactor: Reactor { running: i % 4 != 0, load: y, hear },
                junction: Junction { damage: x, load: y, heat: x, hear },
                ramp: Motor { moving: i % 3 == 0, hear },
                door: Motor { moving: i % 2 == 0, hear },
                extinguisher: Extinguisher { spraying: i % 4 < 2, dry: i % 6 < 2, on_fire: i % 3 == 0, hear },
                fire: Fire { intensity: y, hear },
                alarm: Alarm { level: [AlarmLevel::Off, AlarmLevel::Warn, AlarmLevel::Danger][i / 2 % 3], hear },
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
    // Engines, reactor, junction, four slides, the one-shot pool, ramp, door, extinguisher, fire,
    // alarm and coffee; the hull creaks when it will.
    assert_eq!(s.active_voices(), 3 + 4 + 16 + 6);
    // Plus three groans and a plate.
    const MOST: usize = 3 + 4 + 16 + 6 + 4;
    for i in 0..200 {
        state.slides = (i..i + 9).map(|case| Slide { case, speed_mps: 3.0, mass_kg: 60.0, hear: Hear::HERE }).collect();
        state.ramp.moving = i % 2 == 0;
        state.door.moving = i % 3 == 0;
        state.extinguisher.dry = i % 5 < 2;
        state.alarm.level = if i % 7 < 3 { AlarmLevel::Warn } else { AlarmLevel::Danger };
        s.set_state(&state);
        s.event(Event::Coffee { hear: Hear::HERE });
        s.event(Event::Impact { speed_mps: 6.0, mass_kg: 60.0, hear: Hear::HERE });
        bounded(&render(&mut s, 735));
        s.event(Event::Sparks { strength: 1.0, hear: Hear::HERE });
        s.event(Event::Scram { hear: Hear::HERE });
        assert!(s.active_voices() <= MOST);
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

/// The reactor humming, against the same ship with it standing: they differ only in the hum.
fn hum_pair() -> [(ShipSound, ShipState); 2] {
    [true, false].map(|running| {
        let state = ShipState { volume: 1.0, reactor: Reactor { running, load: 0.8, hear: Hear::HERE }, ..Default::default() };
        let mut s = ShipSound::new(5);
        s.set_state(&state);
        (s, state)
    })
}

#[test]
fn scram_cuts_the_hum_and_a_lagging_state_does_not_bring_it_back() {
    let [(mut on, on_state), (mut off, off_state)] = hum_pair();
    assert!(render(&mut on, RATE) != render(&mut off, RATE));
    on.event(Event::Scram { hear: Hear::HERE });
    off.event(Event::Scram { hear: Hear::HERE });
    render(&mut on, RATE / 20);
    render(&mut off, RATE / 20);
    // The game has not caught up: `running` stays true for nearly the whole SCRAM.
    for _ in 0..80 {
        on.set_state(&on_state);
        off.set_state(&off_state);
        assert!(render(&mut on, 735) == render(&mut off, 735));
    }
    // A state that says so after the SCRAM brings the reactor back.
    render(&mut on, RATE);
    render(&mut off, RATE);
    assert!(render(&mut on, RATE) == render(&mut off, RATE));
    on.set_state(&on_state);
    assert!(render(&mut on, 2 * RATE) != render(&mut off, 2 * RATE));
}

#[test]
fn a_reactor_start_ends_the_wait_after_a_scram() {
    let [(mut s, state), _] = hum_pair();
    s.event(Event::Scram { hear: Hear::HERE });
    render(&mut s, RATE / 10);
    s.event(Event::ReactorStart { hear: Hear::HERE });
    s.set_state(&state);
    // The reactor, the start and the breaker with its ticks.
    assert_eq!(s.active_voices(), 3);
}

#[test]
fn scram_ducks_the_engines_and_lets_them_back() {
    let state = ShipState { volume: 1.0, engines: Engines { on: true, effort: 1.0, jets: 0.0, hear: Hear::HERE }, ..Default::default() };
    let mut pair = [ShipSound::new(5), ShipSound::new(5)];
    for s in &mut pair {
        s.set_state(&state);
        render(s, 3 * RATE);
    }
    let [mut hit, mut calm] = pair;
    // Outside, the breaker itself is as good as silent.
    hit.event(Event::Scram { hear: Hear::new(10_000.0, Barrier::Outside) });
    let loud = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    render(&mut hit, RATE / 20);
    render(&mut calm, RATE / 20);
    assert!(loud(&render(&mut hit, RATE)) < 0.1 * loud(&render(&mut calm, RATE)));
    render(&mut hit, RATE);
    render(&mut calm, RATE);
    let apart = render(&mut hit, RATE).iter().zip(render(&mut calm, RATE)).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(apart < 1e-3, "{apart}");
}

#[test]
fn only_a_case_that_newly_breaks_loose_knocks() {
    let slides = |cases: &[u32]| ShipState { volume: 1.0, slides: cases.iter().map(|&case| Slide { case, mass_kg: 60.0, ..Default::default() }).collect(), ..Default::default() };
    let mut s = ShipSound::new(2);
    // Already sliding when the listener joins: the scrape, no knock.
    s.set_state(&slides(&[1]));
    assert_eq!(s.active_voices(), 1);
    s.set_state(&slides(&[1, 2]));
    assert_eq!(s.active_voices(), 3);
    render(&mut s, RATE);
    assert_eq!(s.active_voices(), 2);
    // Flickering out of the list and back.
    for _ in 0..20 {
        s.set_state(&slides(&[1]));
        render(&mut s, 2000);
        s.set_state(&slides(&[1, 2]));
        render(&mut s, 2000);
        assert_eq!(s.active_voices(), 2);
    }
    // Gone for good, with a state every frame as the game sends it, then loose again.
    for _ in 0..60 {
        s.set_state(&slides(&[1]));
        render(&mut s, RATE / 60);
    }
    s.set_state(&slides(&[1, 2]));
    assert_eq!(s.active_voices(), 3);
}

#[test]
fn a_state_repeated_every_frame_starts_nothing_anew() {
    let run = |every_frame: bool| {
        let (_, mut state) = busy();
        state.slides.truncate(2);
        let mut s = ShipSound::new(13);
        s.set_state(&ShipState { volume: 1.0, ..Default::default() });
        let mut out = Vec::new();
        for phase in 0..3 {
            state.ramp.moving = phase == 0;
            state.door.moving = phase == 1;
            state.extinguisher.dry = phase > 0;
            state.alarm.level = [AlarmLevel::Warn, AlarmLevel::Danger, AlarmLevel::Off][phase];
            for frame in 0..90 {
                if every_frame || frame == 0 {
                    s.set_state(&state);
                }
                out.extend(render(&mut s, RATE / 60));
            }
        }
        out
    };
    assert!(run(true) == run(false));
}

#[test]
fn stopped_machines_fall_silent_and_stay_so() {
    let mut state = busy().1;
    let mut s = ShipSound::new(4);
    s.set_state(&state);
    render(&mut s, RATE);
    state = ShipState { volume: 1.0, ..Default::default() };
    state.extinguisher.dry = true;
    for _ in 0..600 {
        s.set_state(&state);
        render(&mut s, RATE / 60);
    }
    assert_eq!(s.active_voices(), 0);
    assert!(render(&mut s, 1000).iter().all(|&x| x == 0.0));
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
            state.hull = Hull { stress: step as f32 / 4.0, hear: Hear::HERE };
            state.reactor = Reactor { running: step != 2, load: step as f32 / 5.0, hear: Hear::HERE };
            state.junction = Junction { damage: (step % 4) as f32 / 3.0, load: 0.5, heat: step as f32 / 6.0, hear: Hear::HERE };
            state.ramp = Motor { moving: step % 2 == 0, hear: Hear::HERE };
            state.door = Motor { moving: step % 3 == 1, hear: Hear::HERE };
            state.extinguisher = Extinguisher { spraying: step != 4, dry: step >= 3, on_fire: step == 1, hear: Hear::HERE };
            state.fire = Fire { intensity: step as f32 / 5.0, hear: Hear::HERE };
            state.alarm = Alarm { level: [AlarmLevel::Warn, AlarmLevel::Danger, AlarmLevel::Off][step % 3], hear: Hear::HERE };
            s.set_state(&state);
            // The mix moving under it too.
            s.set_mix(Mix { lasting_db: -3.0 * step as f32, latch_db: step as f32, ..Default::default() });
            // Rooms too, one of them changing under a sound.
            let room = [Room::Hold, Room::Corridor, Room::Mess, Room::Outside][step % 4];
            for e in every_event(5.0, Hear::HERE.in_room(room)) {
                // One SCRAM in the middle, so the drones are also heard.
                if step == 4 || !matches!(e, Event::Scram { .. }) {
                    s.event(e);
                }
            }
            let end = out.len() + 14_000;
            while out.len() < end {
                let n = (*sizes.next().unwrap()).min((end - out.len()) / 2);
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

/// Energy at the left and the right ear.
fn ears(x: &[f32]) -> (f32, f32) {
    x.chunks_exact(2).fold((0.0, 0.0), |(l, r), f| (l + f[0] * f[0], r + f[1] * f[1]))
}

fn latch_from(dir: [f32; 3]) -> (ShipSound, ShotId) {
    let mut s = ShipSound::new(8);
    let id = s.event(Event::Latch { latch: Latch::Secure, hear: Hear::HERE.toward(dir) }).expect("a latch sounds");
    (s, id)
}

#[test]
fn a_source_is_louder_on_its_side_and_turning_around_swaps_it() {
    let (l, r) = ears(&render(&mut latch_from([-1.0, 0.0, 0.0]).0, RATE / 2));
    assert!(l > 3.0 * r, "left source: {l} {r}");
    let (l2, r2) = ears(&render(&mut latch_from([1.0, 0.0, 0.0]).0, RATE / 2));
    assert!(r2 > 3.0 * l2, "turned around: {l2} {r2}");
    let centred = render(&mut latch_from([0.0; 3]).0, RATE / 2);
    assert!(centred.chunks_exact(2).all(|f| f[0] == f[1]) && centred.iter().any(|&x| x != 0.0));

    // The head turns while it sounds.
    let (mut s, id) = latch_from([0.0; 3]);
    assert!(s.update_shot(id, Hear::HERE.toward([-1.0, 0.0, 0.0])));
    render(&mut s, RATE / 20);
    let (l, r) = ears(&render(&mut s, RATE / 10));
    assert!(l > r, "moved left: {l} {r}");
    render(&mut s, 3 * RATE);
    assert!(!s.update_shot(id, Hear::HERE), "it has ended");
}

#[test]
fn hostile_directions_stay_finite() {
    let values = [f32::NAN, f32::INFINITY, -1e38, 1e38, 0.0, 1e-40, -3.0];
    let (mut s, state) = busy();
    for (i, &x) in values.iter().cycle().take(60).enumerate() {
        let dir = [x, values[(i + 1) % values.len()], values[(i + 3) % values.len()]];
        let hear = Hear::new(0.0, Barrier::Clear).toward(dir);
        let mut state = state.clone();
        state.engines.hear = hear;
        state.slides.iter_mut().for_each(|c| c.hear = hear);
        s.set_state(&state);
        if let Some(id) = s.event(Event::Impact { speed_mps: 8.0, mass_kg: 60.0, hear }) {
            s.update_shot(id, hear);
        }
        bounded(&render(&mut s, 400));
    }
}

const ROOMS: [Room; 4] = [Room::Hold, Room::Corridor, Room::Mess, Room::Outside];

#[test]
fn rooms_fed_hard_stay_bounded_and_die_to_silence() {
    let (mut s, mut state) = busy();
    for i in 0..1200 {
        let hear = Hear::HERE.in_room(ROOMS[i / 7 % 4]);
        state.slides.truncate(3);
        state.slides.iter_mut().for_each(|c| c.hear = hear);
        state.engines.hear = hear;
        state.hull.hear = hear;
        s.set_state(&state);
        for e in [Event::Impact { speed_mps: 20.0, mass_kg: 240.0, hear }, Event::Latch { latch: Latch::Secure, hear }] {
            s.event(e);
        }
        bounded(&render(&mut s, 735));
    }
    s.set_state(&ShipState { volume: 1.0, ..Default::default() });
    // The longest voice, then the longest tail.
    render(&mut s, 14 * RATE);
    assert_eq!(s.active_voices(), 0);
    let after = render(&mut s, RATE);
    assert!(after.iter().all(|&x| x == 0.0), "a room still sounds");
}

#[test]
fn a_room_answers_after_the_sound_has_gone() {
    let tail = |room| {
        let mut s = ShipSound::new(9);
        s.event(Event::Latch { latch: Latch::Secure, hear: Hear::HERE.in_room(room) });
        render(&mut s, RATE);
        ears(&render(&mut s, RATE / 2)).0
    };
    assert!(tail(Room::Hold) > 100.0 * tail(Room::Dry) + 1e-3);
}

#[test]
fn switching_takes_leaves_a_sounding_shot_alone_and_changes_the_next() {
    let run = |switch: bool, again: bool| {
        let mut s = ShipSound::new(12);
        let hit = Event::Impact { speed_mps: 9.0, mass_kg: 60.0, hear: Hear::HERE.in_room(Room::Hold) };
        s.event(hit);
        let mut out = render(&mut s, RATE / 10);
        if switch {
            for part in Part::ALL {
                s.set_take(part, Take::B);
            }
        }
        out.extend(render(&mut s, 3 * RATE));
        if again {
            s.event(hit);
            out.extend(render(&mut s, RATE));
        }
        bounded(&out);
        out
    };
    assert!(run(false, false) == run(true, false));
    assert!(run(false, true) != run(true, true));
    let mut s = ShipSound::new(1);
    assert!(!s.set_take(Part::Ramp, Take::B) && s.take(Part::Ramp) == Take::A, "there is no ramp take B yet");
}

/// Peak and loudest 100 ms (RMS) of the left ear.
fn loudness(x: &[f32]) -> (f32, f32) {
    let left: Vec<f32> = x.iter().step_by(2).copied().collect();
    let loud = left.windows(RATE / 10).step_by(RATE / 40).map(|w| (w.iter().map(|v| v * v).sum::<f32>() / w.len() as f32).sqrt()).fold(0.0, f32::max);
    (left.iter().fold(0.0, |m, v| m.max(v.abs())), loud)
}

/// Putting a case down is the most frequent and most careful thing a player does.
#[test]
fn a_hit_is_heard_by_its_speed_between_the_set_down_and_the_hardest_slam() {
    let hear = Hear::new(2.0, Barrier::Clear).in_room(Room::Hold);
    let heard = |event: Event| {
        // Mean over seeds: every hit is drawn anew.
        let (mut peak, mut loud) = (0.0, 0.0);
        for seed in 0..6 {
            let mut s = ShipSound::new(seed);
            s.event(event);
            let (p, l) = loudness(&render(&mut s, RATE));
            (peak, loud) = (peak + p / 6.0, loud + l / 6.0);
        }
        (peak, loud)
    };
    let hit = |speed_mps: f32| heard(Event::Impact { speed_mps, mass_kg: 60.0, hear });
    let mut s = ShipSound::new(1);
    s.set_state(&ShipState { volume: 1.0, engines: Engines { on: true, effort: 0.2, jets: 0.05, hear }, ..Default::default() });
    render(&mut s, 3 * RATE);
    let db = |(p, l): (f32, f32)| (20.0 * p.log10(), 20.0 * l.log10());
    let cruise = db(loudness(&render(&mut s, 4 * RATE)));
    println!("2 m in the hold, peak / loudest 100 ms in dBFS\nengines cruise: {cruise:.1?}");
    let speeds = [1.0, 2.0, 3.0, 4.4, 5.7, 10.0, 18.0];
    let hits = speeds.map(|v| db(hit(v)));
    for (v, h) in speeds.iter().zip(hits) {
        println!("hit {v} m/s: {h:.1?}");
    }
    let catch = db(heard(Event::Catch { speed_mps: 2.0, mass_kg: 60.0, hear }));
    println!("catch: {catch:.1?}");
    // Jitter stays under the engines, a flight hit is over them, and speed keeps telling.
    assert!(hits[0].1 < cruise.1 && hits[1].1 > cruise.1 + 3.0, "{hits:?} {cruise:?}");
    assert!(hits.windows(2).all(|h| h[1].1 > h[0].1 + 0.5) && hits[6].1 > hits[1].1 + 15.0, "{hits:?}");
    for mass_kg in [15.0, 60.0, 240.0] {
        let set_down = db(heard(Event::SetDown { mass_kg, hear }));
        println!("set-down {mass_kg} kg: {set_down:.1?}");
        assert!(set_down.1 < hits[2].1 - 12.0 && set_down.1 < cruise.1 - 3.0, "{set_down:?} {hits:?} {cruise:?}");
        assert!(catch.1 > set_down.1 + 10.0 && catch.1 < hits[2].1, "{catch:?} {set_down:?} {hits:?}");
    }
}
