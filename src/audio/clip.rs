//! Decoded sounds. A clip can start playing while the rest of it is still being decoded.

use super::decode;
use super::stream::RATE;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Arc, OnceLock};

/// A quarter second. It's the first thing a key press waits for, so it's kept small.
const CHUNK: usize = RATE as usize / 4;

pub struct Clip {
    chunks: Box<[OnceLock<Box<[[i16; 2]]>>]>,
    ready: AtomicUsize,
    done: AtomicBool,
}

impl Clip {
    /// `frames` is the length measured when the sound was added.
    fn empty(frames: usize) -> Self {
        Self {
            chunks: (0..frames / CHUNK + 2).map(|_| OnceLock::new()).collect(),
            ready: AtomicUsize::new(0),
            done: AtomicBool::new(false),
        }
    }

    /// Starts decoding in the background and returns at once.
    pub fn load(path: PathBuf, frames: usize) -> Arc<Self> {
        let clip = Arc::new(Self::empty(frames));
        let filling = clip.clone();
        let spawned = std::thread::Builder::new().name("decode".into()).spawn(move || {
            let mut writer = Writer { clip: &filling, chunk: Vec::with_capacity(CHUNK), next: 0 };
            if let Err(e) = decode::decode(&path, |f| writer.push(f)) {
                crate::log!("decoding {} failed: {e}", path.display());
            }
            writer.flush();
            filling.done.store(true, Release);
        });
        if spawned.is_err() {
            clip.done.store(true, Release);
        }
        clip
    }

    #[cfg(test)]
    pub fn from_frames(frames: &[[f32; 2]]) -> Arc<Self> {
        let clip = Self::empty(frames.len());
        let mut w = Writer { clip: &clip, chunk: Vec::new(), next: 0 };
        w.push(frames);
        w.flush();
        clip.done.store(true, Release);
        Arc::new(clip)
    }

    pub fn ready(&self) -> usize {
        self.ready.load(Acquire)
    }

    pub fn is_done(&self) -> bool {
        self.done.load(Acquire)
    }

    pub fn bytes(&self) -> usize {
        self.ready() * 4
    }

    /// The frame at `i`, which must be below `ready()`.
    pub fn frame(&self, i: usize) -> [f32; 2] {
        match self.chunks[i / CHUNK].get() {
            Some(c) => c[i % CHUNK].map(|v| v as f32 / 32768.0),
            None => [0.0; 2],
        }
    }
}

struct Writer<'a> {
    clip: &'a Clip,
    chunk: Vec<[i16; 2]>,
    next: usize,
}

impl Writer<'_> {
    fn push(&mut self, frames: &[[f32; 2]]) -> bool {
        for f in frames {
            self.chunk.push(f.map(|v| (v * 32767.0).round().clamp(-32768.0, 32767.0) as i16));
            if self.chunk.len() == CHUNK {
                self.flush();
            }
        }
        self.next < self.clip.chunks.len()
    }

    fn flush(&mut self) {
        if self.chunk.is_empty() || self.next >= self.clip.chunks.len() {
            return;
        }
        let n = self.chunk.len();
        let full = std::mem::replace(&mut self.chunk, Vec::with_capacity(CHUNK));
        let _ = self.clip.chunks[self.next].set(full.into_boxed_slice());
        self.next += 1;
        self.clip.ready.fetch_add(n, Release);
    }
}

/// Recently played clips, so that mashing a key doesn't decode the file again each time.
#[derive(Default)]
pub struct Cache {
    clips: Vec<(String, Arc<Clip>)>,
}

const CACHE_BYTES: usize = 32 << 20;

impl Cache {
    pub fn get(&mut self, dir: &Path, file: &str, frames: usize) -> Arc<Clip> {
        if let Some(i) = self.clips.iter().position(|(f, _)| f == file) {
            let entry = self.clips.remove(i);
            let clip = entry.1.clone();
            self.clips.push(entry);
            return clip;
        }
        let clip = Clip::load(dir.join(file), frames);
        self.clips.push((file.to_string(), clip.clone()));
        self.trim();
        clip
    }

    /// Drops the least recently played clips once they add up to too much.
    fn trim(&mut self) {
        let mut total: usize = self.clips.iter().map(|(_, c)| c.bytes()).sum();
        while total > CACHE_BYTES && self.clips.len() > 1 {
            total -= self.clips.remove(0).1.bytes();
        }
    }

    pub fn forget(&mut self, file: &str) {
        self.clips.retain(|(f, _)| f != file);
    }
}

/// What the app needs to know about a sound without keeping it in memory.
#[derive(Debug, Clone, PartialEq)]
pub struct Scan {
    pub frames: usize,
    /// Loudest point in each slice of the sound, 0 to 255.
    pub peaks: Vec<u8>,
    /// Gain that brings it to the same loudness as the others.
    pub level: f32,
}

pub const PEAKS: usize = 96;
/// Half an hour. Anything longer is a podcast, not a sound effect.
const LONGEST: usize = RATE as usize * 60 * 30;

pub fn scan(path: &Path) -> Result<Scan, String> {
    const BLOCK: usize = RATE as usize / 100;
    let (mut frames, mut too_long) = (0usize, false);
    // Peak and energy of every 10 ms.
    let mut blocks: Vec<(f32, f32)> = Vec::new();
    let (mut peak, mut energy, mut n) = (0.0f32, 0.0f32, 0usize);
    decode::decode(path, |chunk| {
        for f in chunk {
            peak = peak.max(f[0].abs()).max(f[1].abs());
            energy += (f[0] * f[0] + f[1] * f[1]) * 0.5;
            n += 1;
            if n == BLOCK {
                blocks.push((peak, energy / n as f32));
                (peak, energy, n) = (0.0, 0.0, 0);
            }
        }
        frames += chunk.len();
        too_long = frames > LONGEST;
        !too_long
    })?;
    if too_long {
        return Err("It's longer than 30 minutes.".into());
    }
    if n > 0 {
        blocks.push((peak, energy / n as f32));
    }
    let per = (blocks.len() as f32 / PEAKS as f32).max(f32::MIN_POSITIVE);
    let peaks = (0..PEAKS)
        .map(|i| {
            let a = ((i as f32 * per) as usize).min(blocks.len() - 1);
            let b = (((i + 1) as f32 * per) as usize).clamp(a + 1, blocks.len());
            let p = blocks[a..b].iter().map(|b| b.0).fold(0.0, f32::max);
            (p.min(1.0) * 255.0).round() as u8
        })
        .collect();
    Ok(Scan { frames, peaks, level: level(&blocks) })
}

/// Loudness of the parts that aren't near silence, compared to a comfortable target.
fn level(blocks: &[(f32, f32)]) -> f32 {
    const TARGET_DB: f32 = -18.0;
    let loudest = blocks.iter().map(|b| b.1).fold(0.0, f32::max);
    let gate = loudest * 0.01;
    let (sum, n) = blocks.iter().filter(|b| b.1 > gate).fold((0.0, 0), |(s, n), b| (s + b.1, n + 1));
    if n == 0 || sum <= 1e-9 {
        return 1.0;
    }
    let db = 10.0 * (sum / n as f32).log10();
    10f32.powf((TARGET_DB - db).clamp(-14.0, 14.0) / 20.0)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Writes a 16-bit WAV, so that tests need no sound files in the repository.
    pub fn wav(path: &Path, rate: u32, frames: &[[f32; 2]]) {
        let len = frames.len() as u32 * 4;
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + len).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(rate.to_le_bytes());
        b.extend((rate * 4).to_le_bytes());
        b.extend(4u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend(len.to_le_bytes());
        for f in frames {
            for v in f {
                b.extend(((v * 32767.0) as i16).to_le_bytes());
            }
        }
        std::fs::write(path, b).unwrap();
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("eternal-voice-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    fn tone(amp: f32, rate: u32, secs: f32) -> Vec<[f32; 2]> {
        (0..(rate as f32 * secs) as usize)
            .map(|i| [(i as f32 * 500.0 * std::f32::consts::TAU / rate as f32).sin() * amp; 2])
            .collect()
    }

    #[test]
    fn scans_length_shape_and_loudness() {
        let path = temp("scan.wav");
        let mut f = tone(0.5, 44_100, 1.0);
        f.extend(vec![[0.0; 2]; 44_100]);
        wav(&path, 44_100, &f);
        let s = scan(&path).unwrap();
        assert!((s.frames as i64 - 96_000).abs() < 50, "{}", s.frames);
        assert!(s.peaks[10] > 120 && s.peaks[10] < 135, "{}", s.peaks[10]);
        assert_eq!(s.peaks[80], 0);
        // A sine at 0.5 is -9 dB RMS, and the silent half must not count.
        let db = 20.0 * s.level.log10();
        assert!((db + 9.0).abs() < 0.3, "{db}");
    }

    #[test]
    fn plays_back_what_it_decoded() {
        let path = temp("load.wav");
        let f = tone(0.5, 48_000, 0.9);
        wav(&path, 48_000, &f);
        let clip = Clip::load(path, f.len());
        while !clip.is_done() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(clip.ready(), f.len());
        let worst = (0..f.len()).map(|i| (clip.frame(i)[0] - f[i][0]).abs()).fold(0.0, f32::max);
        assert!(worst < 0.0002, "{worst}");
    }

    #[test]
    fn rejects_files_that_are_not_audio() {
        let path = temp("notes.mp3");
        std::fs::write(&path, "just some text").unwrap();
        assert!(scan(&path).is_err());
    }

    #[test]
    fn a_very_short_sound_still_has_a_full_shape() {
        let path = temp("tick.wav");
        wav(&path, 48_000, &tone(0.8, 48_000, 0.02));
        assert_eq!(scan(&path).unwrap().peaks.len(), PEAKS);
    }
}
