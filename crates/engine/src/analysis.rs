//! Loudness analysis (EBU R128) and waveform overview, done once on import.
//!
//! Integrated loudness is gated and averaged over the whole track, so a short loud
//! chorus barely moves it and silence is ignored. True peak is what the peak cap
//! in `show::norm_gain` protects against.

use std::fs::File;
use std::path::Path;

use ebur128::{EbuR128, Mode};
use kira::Frame;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::units::Timestamp;

use crate::show::Loudness;

/// Number of points in the waveform overview sent to the UI.
pub const WAVEFORM_POINTS: usize = 1200;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    pub loudness: Loudness,
    pub sample_rate: u32,
    pub channels: u32,
    /// Peak amplitude (0..1) per slice of the file, `WAVEFORM_POINTS` long.
    pub waveform: Vec<f32>,
}

#[derive(Debug, thiserror::Error)]
pub enum AnalysisError {
    #[error("could not open the file: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not decode the audio: {0}")]
    Decode(String),
    #[error("the file has no audio track")]
    NoAudio,
}

impl From<SymError> for AnalysisError {
    fn from(e: SymError) -> Self {
        AnalysisError::Decode(e.to_string())
    }
}

impl From<ebur128::Error> for AnalysisError {
    fn from(e: ebur128::Error) -> Self {
        AnalysisError::Decode(format!("{e:?}"))
    }
}

/// Decodes a file from `from` seconds (0 = the top) and hands every block of interleaved samples to
/// `block(rate, channels, samples)`, until that returns false or the file ends.
/// Compressed files can only jump to certain points, so a little before `from` is decoded and thrown away.
fn decode(path: &Path, from: f64, mut block: impl FnMut(u32, u32, &[f32]) -> Result<bool, AnalysisError>) -> Result<(), AnalysisError> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut reader = symphonia::default::get_probe().probe(&hint, mss, Default::default(), Default::default())?;
    let track = reader.default_track(TrackType::Audio).ok_or(AnalysisError::NoAudio)?;
    let params = match track.codec_params.as_ref() {
        Some(CodecParameters::Audio(p)) => p.clone(),
        _ => return Err(AnalysisError::NoAudio),
    };
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs().make_audio_decoder(&params, &Default::default())?;
    let mut rate = params.sample_rate.unwrap_or(0);
    let mut channels = 0u32;

    // Frames to throw away before `from`.
    let mut skip = (from * f64::from(rate)).round() as usize;
    if skip > 0 {
        let ts = Timestamp::new(skip as i64);
        // Can't jump in this file: decode from the top and throw the first part away.
        if let Ok(to) = reader.seek(SeekMode::Accurate, SeekTo::Timestamp { ts, track_id }) {
            skip -= (to.actual_ts.get().max(0) as usize).min(skip);
        } else {
            let _ = reader.seek(SeekMode::Accurate, SeekTo::Timestamp { ts: Timestamp::new(0), track_id });
        }
    }

    let mut buf: Vec<f32> = vec![];
    loop {
        let packet = match reader.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(b) => b,
            // A damaged packet: skip it like a player would.
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        if decoded.frames() == 0 {
            continue;
        }
        if channels == 0 {
            channels = decoded.num_planes() as u32;
            if rate == 0 {
                rate = decoded.spec().rate();
            }
            if channels == 0 || rate == 0 {
                return Err(AnalysisError::NoAudio);
            }
        }
        buf.clear();
        decoded.copy_to_vec_interleaved::<f32>(&mut buf);
        let drop = skip.min(decoded.frames());
        skip -= drop;
        let rest = &buf[drop * channels as usize..];
        if !rest.is_empty() && !block(rate, channels, rest)? {
            break;
        }
    }
    if channels == 0 {
        return Err(AnalysisError::NoAudio);
    }
    Ok(())
}

/// The samples between `start` and `end` (seconds), in stereo, plus the sample rate.
pub(crate) fn decode_region(path: &Path, start: f64, end: f64) -> Result<(u32, Vec<Frame>), AnalysisError> {
    let mut frames: Vec<Frame> = vec![];
    let mut sample_rate = 0;
    decode(path, start, |rate, channels, samples| {
        sample_rate = rate;
        let want = ((end - start) * f64::from(rate)).round() as usize;
        for f in samples.chunks_exact(channels as usize).take(want - frames.len()) {
            frames.push(Frame::new(f[0], *f.get(1).unwrap_or(&f[0])));
        }
        Ok(frames.len() < want)
    })?;
    if frames.is_empty() {
        return Err(AnalysisError::NoAudio);
    }
    Ok((sample_rate, frames))
}

/// When a file was last changed, in ms since 1970; None when it isn't there.
pub fn file_ms(path: &Path) -> Option<u64> {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    // A file system without times still says "it exists".
    let since = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    Some(since.map_or(0, |d| d.as_millis() as u64))
}

/// Decodes the whole file once and measures it.
pub fn analyze(path: &Path) -> Result<Analysis, AnalysisError> {
    // Read first: if the file changes while it is being measured, the result counts as old.
    let file_ms = file_ms(path);
    let mut ebu: Option<EbuR128> = None;
    let mut rate = 0u32;
    let mut channels = 0u32;
    let mut frames_total: u64 = 0;
    // Fine-grained peaks (one per BLOCK frames), downsampled at the end.
    const BLOCK: usize = 512;
    let mut fine: Vec<f32> = vec![];
    let mut block_peak = 0f32;
    let mut block_fill = 0usize;

    decode(path, 0.0, |r, ch, samples| {
        (rate, channels) = (r, ch);
        if ebu.is_none() {
            ebu = Some(EbuR128::new(ch, r, Mode::I | Mode::LRA | Mode::TRUE_PEAK)?);
        }
        if let Some(e) = ebu.as_mut() {
            e.add_frames_f32(samples)?;
        }
        for frame in samples.chunks_exact(ch as usize) {
            let p = frame.iter().fold(0f32, |m, s| m.max(s.abs()));
            block_peak = block_peak.max(p);
            block_fill += 1;
            if block_fill == BLOCK {
                fine.push(block_peak);
                block_peak = 0.0;
                block_fill = 0;
            }
        }
        frames_total += (samples.len() / ch as usize) as u64;
        Ok(true)
    })?;
    if block_fill > 0 {
        fine.push(block_peak);
    }

    let ebu = ebu.ok_or(AnalysisError::NoAudio)?;
    let mut tp = 0f64;
    for c in 0..channels {
        tp = tp.max(ebu.true_peak(c).unwrap_or(0.0));
    }
    // Silence, or a sound shorter than the 0.4 s that loudness needs, measures as "minus infinity".
    // JSON has no such number, so it is stored as "not known" (None / null) instead.
    let finite = |v: f64| Some(v).filter(|v| v.is_finite());

    Ok(Analysis {
        loudness: Loudness {
            lufs: ebu.loudness_global().ok().and_then(finite),
            true_peak_db: finite(20.0 * tp.log10()),
            lra: ebu.loudness_range().ok().and_then(finite).unwrap_or(0.0),
            duration: frames_total as f64 / f64::from(rate),
            file_ms,
        },
        sample_rate: rate,
        channels,
        waveform: downsample(&fine, WAVEFORM_POINTS),
    })
}

fn downsample(fine: &[f32], n: usize) -> Vec<f32> {
    if fine.is_empty() {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            let a = i * fine.len() / n;
            let b = ((i + 1) * fine.len() / n).max(a + 1).min(fine.len());
            fine[a.min(fine.len() - 1)..b].iter().fold(0f32, |m, &v| m.max(v))
        })
        .collect()
}
