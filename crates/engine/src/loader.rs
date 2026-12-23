//! Opens audio files on a helper thread.
//!
//! Opening a file means reading its header and probing the format. On a slow disk or USB
//! stick that can take tens of milliseconds, and the engine thread must never wait for it:
//! pre-waits, follow triggers and GO all run on that thread. So the engine only *asks* for a
//! file here and picks the opened file up on a later tick, without ever blocking.
//!
//! Short sounds that play a counted number of times ("this 0.2 s ding, 3×") are also written
//! out here as one longer sound: ding-ding-ding. Looping them live can't count reliably, because
//! kira decodes ~0.34 s ahead and has then already mixed the next few rounds.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};

use kira::sound::streaming::{Decoder, StreamingSoundData};
use kira::sound::FromFileError;
use kira::Frame;

use crate::analysis;
use crate::show::Cue;

pub type Data = StreamingSoundData<FromFileError>;

/// A counted repeat with a pass shorter than this is written out in full (seconds).
const WRITE_OUT_BELOW: f64 = 5.0;

/// What to open. For a counted repeat the trim and the count are part of the request, because
/// the result depends on them.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub path: PathBuf,
    /// Trim-in, trim-out and count; None for a cue that plays once, loops, or vamps.
    repeat: Option<(f64, Option<f64>, u32)>,
}

impl Want {
    pub fn new(path: PathBuf, cue: &Cue) -> Self {
        let vamping = cue.vamp.is_some_and(|v| v.on && v.b > v.a);
        let repeat = (cue.play_count > 1 && !vamping).then_some((cue.trim_in, cue.trim_out, cue.play_count));
        Self { path, repeat }
    }
}

/// The passes of a repeat that was written out as one sound.
#[derive(Debug, Clone, Copy)]
pub struct Passes {
    /// Where one pass starts in the file, seconds (the trim-in point).
    pub start: f64,
    /// Length of one pass, seconds.
    pub len: f64,
    pub count: u32,
}

pub struct Opened {
    pub data: Data,
    /// Set when `data` already holds every pass; then it must not be trimmed or looped again.
    pub passes: Option<Passes>,
}

pub type LoadResult = (Want, Result<Opened, String>);

pub struct Loader {
    requests: Sender<Want>,
    results: Receiver<LoadResult>,
}

impl Loader {
    pub fn new() -> Self {
        let (req_tx, req_rx) = channel::<Want>();
        let (res_tx, res_rx) = channel::<LoadResult>();
        std::thread::Builder::new()
            .name("cueplay-file-loader".into())
            .spawn(move || {
                // Ends by itself when the engine (and so the request sender) is dropped.
                while let Ok(want) = req_rx.recv() {
                    let result = open(&want);
                    if res_tx.send((want, result)).is_err() {
                        break;
                    }
                }
            })
            .expect("could not start the file loader thread");
        Self { requests: req_tx, results: res_rx }
    }

    /// Asks for a file to be opened. Never blocks.
    pub fn request(&self, want: Want) {
        let _ = self.requests.send(want);
    }

    /// One finished file, if any. Never blocks.
    pub fn try_recv(&self) -> Option<LoadResult> {
        match self.results.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }
}

impl Default for Loader {
    fn default() -> Self {
        Self::new()
    }
}

fn open(want: &Want) -> Result<Opened, String> {
    let name = want.path.display();
    let data = StreamingSoundData::from_file(&want.path).map_err(|e| format!("cannot open {name}: {e}"))?;
    if let Some((trim_in, trim_out, count)) = want.repeat {
        let file_len = data.unsliced_duration().as_secs_f64();
        let start = trim_in.clamp(0.0, file_len);
        let end = trim_out.unwrap_or(file_len).clamp(start, file_len);
        if end > start && end - start < WRITE_OUT_BELOW {
            return written_out(&want.path, start, end, count).map_err(|e| format!("cannot open {name}: {e}"));
        }
    }
    Ok(Opened { data, passes: None })
}

/// Decodes one pass into memory and offers it `count` times in a row as one sound.
fn written_out(path: &Path, start: f64, end: f64, count: u32) -> Result<Opened, analysis::AnalysisError> {
    let (sample_rate, frames) = analysis::decode_region(path, start, end)?;
    let passes = Passes { start, len: frames.len() as f64 / f64::from(sample_rate), count };
    let data = StreamingSoundData::from_decoder(Repeated { sample_rate, frames, count: count as usize, at: 0 });
    Ok(Opened { data, passes: Some(passes) })
}

/// One pass in memory, played `count` times. Exact to the sample.
struct Repeated {
    sample_rate: u32,
    frames: Vec<Frame>,
    count: usize,
    at: usize,
}

impl Decoder for Repeated {
    type Error = FromFileError;

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn num_frames(&self) -> usize {
        self.frames.len() * self.count
    }

    fn decode(&mut self) -> Result<Vec<Frame>, Self::Error> {
        let n = (self.num_frames() - self.at).min(2048);
        let chunk = (self.at..self.at + n).map(|i| self.frames[i % self.frames.len()]).collect();
        self.at += n;
        Ok(chunk)
    }

    fn seek(&mut self, index: usize) -> Result<usize, Self::Error> {
        self.at = index.min(self.num_frames());
        Ok(self.at)
    }
}
