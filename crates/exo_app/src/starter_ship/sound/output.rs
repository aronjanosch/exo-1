//! Where the mixer's samples go: one endless Bevy audio source in a window run, a WAV file beside
//! the results in a headless scenario run.
use bevy::audio::{AddAudioSource, AudioSink, AudioSinkPlayback, ChannelCount, Decodable, PlaybackMode, SampleRate, Source, Volume};
use bevy::prelude::*;
use sound_core::{ShipSound, SAMPLE_RATE};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Samples rendered per lock, two per frame: about 6 ms.
const CHUNK: usize = 512;

pub type Mixer = Arc<Mutex<ShipSound>>;

#[derive(Asset, TypePath, Clone)]
pub struct ShipStream(Mixer);

pub struct Stream {
    mixer: Mixer,
    buf: [f32; CHUNK],
    at: usize,
}

impl Iterator for Stream {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.at >= CHUNK {
            // Waits rather than skips: the game holds the lock for a state or an event only.
            self.mixer.lock().unwrap_or_else(PoisonError::into_inner).render(&mut self.buf);
            self.at = 0;
        }
        let s = self.buf[self.at];
        self.at += 1;
        Some(s)
    }
}

impl Source for Stream {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        ChannelCount::new(2).unwrap()
    }
    fn sample_rate(&self) -> SampleRate {
        SampleRate::new(SAMPLE_RATE).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl Decodable for ShipStream {
    type Decoder = Stream;
    fn decoder(&self) -> Stream {
        Stream { mixer: self.0.clone(), buf: [0.0; CHUNK], at: CHUNK }
    }
}

#[derive(Component)]
struct ShipPlayer;

pub fn register(app: &mut App) {
    app.add_audio_source::<ShipStream>();
    app.add_systems(Startup, start);
    app.add_systems(Update, own_volume);
}

fn start(mut commands: Commands, audio: Res<super::ShipAudio>, mut assets: ResMut<Assets<ShipStream>>) {
    // `Once`, not `Loop`: the source never ends, and rodio's repeat would keep every sample.
    commands.spawn((AudioPlayer(assets.add(ShipStream(audio.mixer.clone()))), PlaybackSettings { mode: PlaybackMode::Once, ..default() }, ShipPlayer));
}

/// The mixer applies `Settings::master` itself; the global volume Bevy gave the sink at its start
/// would apply it twice.
fn own_volume(mut sinks: Query<&mut AudioSink, (With<ShipPlayer>, Added<AudioSink>)>) {
    for mut s in &mut sinks {
        s.set_volume(Volume::Linear(1.0));
    }
}

/// Stereo 16-bit PCM from interleaved samples.
pub fn write_wav(path: &Path, samples: &[i16]) -> std::io::Result<()> {
    let data = (samples.len() * 2) as u32;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    for v in [1u16, 2] {
        f.write_all(&v.to_le_bytes())?;
    }
    f.write_all(&SAMPLE_RATE.to_le_bytes())?;
    f.write_all(&(SAMPLE_RATE * 4).to_le_bytes())?;
    for v in [4u16, 16] {
        f.write_all(&v.to_le_bytes())?;
    }
    f.write_all(b"data")?;
    f.write_all(&data.to_le_bytes())?;
    for s in samples {
        f.write_all(&s.to_le_bytes())?;
    }
    f.flush()
}
