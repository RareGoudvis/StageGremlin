//! Helpers shared by the engine tests: a mock audio device and small sine files.

use std::path::{Path, PathBuf};

use cueplay_engine::kira::backend::mock::{MockBackend, MockBackendSettings};
use cueplay_engine::kira::AudioManagerSettings;
use cueplay_engine::show::{Cue, Section, Show};
use cueplay_engine::Engine;

const RATE: u32 = 48_000;

pub fn write_sine(path: &Path, secs: f32, amp: f32, rate: u32) {
    let spec = hound::WavSpec { channels: 2, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..(secs * rate as f32) as u32 {
        let s = (amp * (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / rate as f32).sin() * i16::MAX as f32) as i16;
        w.write_sample(s).unwrap();
        w.write_sample(s).unwrap();
    }
    w.finalize().unwrap();
}

pub fn engine() -> Engine<MockBackend> {
    let settings = AudioManagerSettings {
        backend_settings: MockBackendSettings { sample_rate: RATE },
        // One mock `process()` call renders exactly one 10 ms tick of audio.
        internal_buffer_size: (RATE / 100) as usize,
        ..Default::default()
    };
    Engine::new(settings, -1.0).unwrap()
}

/// Runs the mock audio thread for `secs` of audio, ticking the engine as the host would.
/// Before each tick it waits until the loader thread has opened the files it was asked for:
/// on a busy machine the loader can take longer than a tick, and the tests are about timing in the
/// show, not about how fast this laptop opens a file. `tick(0.0)` collects the loader's results
/// without moving the show's clock.
pub fn run(e: &mut Engine<MockBackend>, secs: f64) {
    let steps = (secs * 100.0) as usize; // 10 ms ticks
    for _ in 0..steps {
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while e.loader_busy() && std::time::Instant::now() < give_up {
            std::thread::sleep(std::time::Duration::from_millis(1));
            e.tick(0.0);
        }
        e.backend_mut().on_start_processing();
        e.backend_mut().process();
        // At the speed of a real sound card. Streaming sounds decode on a background thread (kira's);
        // with a faster clock, a decoder that needs 20 ms to wake up looks like a gap of 0.2 s, and the
        // tests fail now and then on a busy laptop. The tests run side by side, so this costs seconds.
        std::thread::sleep(std::time::Duration::from_millis(10));
        e.tick(0.01);
    }
}

pub fn show_with(dir: &Path, cues: Vec<Cue>) -> (Show, PathBuf) {
    let mut s = Show { sections: vec![Section { cues, ..Section::new("Act 1") }], ..Default::default() };
    s.settings.double_go_ms = 0;
    s.renumber();
    (s, dir.to_path_buf())
}

pub fn cue(dir: &Path, name: &str, secs: f32) -> Cue {
    let p = dir.join(format!("{name}.wav"));
    write_sine(&p, secs, 0.3, RATE);
    Cue::from_file(&p)
}
