//! Turning any audio file into 48 kHz stereo.
//!
//! Symphonia reads the usual formats, and libopus decodes Opus, which Symphonia only unpacks.
//! Windows' own decoder handles the rest, such as WMA. On Linux, ffmpeg does, if it's installed.

use super::resample::Resampler;
use super::stream::RATE;
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

pub type Frame = [f32; 2];

/// Decodes `path` piece by piece. `sink` returns false when it has heard enough.
pub fn decode(path: &Path, mut sink: impl FnMut(&[Frame]) -> bool) -> Result<(), String> {
    let heard = std::cell::Cell::new(false);
    let mut counted = |f: &[Frame]| {
        heard.set(heard.get() || !f.is_empty());
        sink(f)
    };
    let silent = || Err("The file has no sound in it.".to_string());
    match with_symphonia(path, &mut counted) {
        Ok(()) if heard.get() => Ok(()),
        Ok(()) => silent(),
        // It broke off partway through, which is common in trimmed downloads. Keep what played.
        Err(_) if heard.get() => Ok(()),
        Err(reason) => {
            with_system(path, &mut counted).map_err(|_| reason)?;
            if heard.get() { Ok(()) } else { silent() }
        }
    }
}

/// Feeds frames of any rate through a resampler, but only when one is needed.
struct Output<'a> {
    rate: u32,
    resampler: Option<Resampler>,
    out: Vec<Frame>,
    sink: &'a mut dyn FnMut(&[Frame]) -> bool,
}

impl Output<'_> {
    fn push(&mut self, rate: u32, frames: &[Frame]) -> bool {
        if rate != self.rate {
            self.finish();
            self.rate = rate;
            self.resampler = (rate != RATE).then(|| Resampler::new(rate, RATE));
        }
        match &mut self.resampler {
            None => (self.sink)(frames),
            Some(r) => {
                self.out.clear();
                r.push(frames, &mut self.out);
                (self.sink)(&self.out)
            }
        }
    }

    fn finish(&mut self) {
        if let Some(mut r) = self.resampler.take() {
            self.out.clear();
            r.finish(&mut self.out);
            (self.sink)(&self.out);
        }
    }
}

fn with_symphonia(path: &Path, sink: &mut dyn FnMut(&[Frame]) -> bool) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Can't open the file: {e}"))?;
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let unsupported = |_| "This isn't an audio format Eternal Voice can read.".to_string();
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
        .map_err(unsupported)?;
    let track = format.default_track(TrackType::Audio).ok_or("The file has no sound in it.")?;
    let id = track.id;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("The file has no sound in it.")?;
    if params.codec == CODEC_ID_OPUS && params.channels.as_ref().is_none_or(|c| c.count() <= 2) {
        // Encoders put a little run-up in front, which isn't part of the sound.
        let header = params.extra_data.as_deref().filter(|d| d.starts_with(b"OpusHead"));
        let noted = header.and_then(|h| Some(u16::from_le_bytes([*h.get(10)?, *h.get(11)?])));
        let run_up = track.delay.or(noted.map(u32::from)).unwrap_or(0) as usize;
        return with_opus(format, id, run_up, sink);
    }
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(unsupported)?;

    let mut out = Output { rate: RATE, resampler: None, out: Vec::new(), sink };
    let (mut raw, mut frames) = (Vec::<f32>::new(), Vec::<Frame>::new());
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            // Some files end without saying so.
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        };
        if packet.track_id != id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                let channels = audio.spec().channels().count();
                let rate = audio.spec().rate();
                audio.copy_to_vec_interleaved(&mut raw);
                to_stereo(&raw, channels, &mut frames);
                if !out.push(rate, &frames) {
                    return Ok(());
                }
            }
            // One damaged packet shouldn't silence the whole file.
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    out.finish();
    Ok(())
}

fn with_opus(
    mut format: Box<dyn FormatReader + '_>,
    track: u32,
    mut skip: usize,
    sink: &mut dyn FnMut(&[Frame]) -> bool,
) -> Result<(), String> {
    let mut opus = Opus::new()?;
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != track {
            continue;
        }
        let frames = opus.decode(&packet.data);
        let skipped = skip.min(frames.len());
        skip -= skipped;
        let end = frames.len().saturating_sub(packet.trim_end.get() as usize).max(skipped);
        if !sink(&frames[skipped..end]) {
            break;
        }
    }
    Ok(())
}

/// libopus, which always produces 48 kHz stereo here, whatever was recorded.
struct Opus {
    decoder: *mut unsafe_libopus::OpusDecoder,
    out: Vec<Frame>,
}

impl Opus {
    fn new() -> Result<Self, String> {
        let mut error = 0;
        let decoder = unsafe { unsafe_libopus::opus_decoder_create(RATE as i32, 2, &mut error) };
        if decoder.is_null() {
            return Err("Can't start the Opus decoder.".into());
        }
        // 120 ms is the longest packet there can be.
        Ok(Self { decoder, out: vec![[0.0; 2]; RATE as usize * 120 / 1000] })
    }

    /// Returns nothing for a damaged packet, so the rest of the file still plays.
    fn decode(&mut self, packet: &[u8]) -> &[Frame] {
        if packet.is_empty() {
            return &[];
        }
        let frames = unsafe {
            unsafe_libopus::opus_decode_float(
                self.decoder,
                packet.as_ptr(),
                packet.len() as i32,
                self.out.as_mut_ptr().cast(),
                self.out.len() as i32,
                0,
            )
        };
        &self.out[..frames.max(0) as usize]
    }
}

impl Drop for Opus {
    fn drop(&mut self) {
        unsafe { unsafe_libopus::opus_decoder_destroy(self.decoder) };
    }
}

fn to_stereo(raw: &[f32], channels: usize, out: &mut Vec<Frame>) {
    out.clear();
    match channels {
        0 => {}
        1 => out.extend(raw.iter().map(|&v| [v, v])),
        2 => out.extend(raw.chunks_exact(2).map(|f| [f[0], f[1]])),
        // Front left, front right, centre, bass, then pairs of surrounds.
        n => out.extend(raw.chunks_exact(n).map(|f| {
            let mut mix = [f[0] + f[2] * 0.7, f[1] + f[2] * 0.7];
            for (i, v) in f.iter().enumerate().skip(4) {
                mix[i % 2] += v * 0.7;
            }
            [mix[0] * 0.6, mix[1] * 0.6]
        })),
    }
}

#[cfg(target_os = "linux")]
fn with_system(path: &Path, sink: &mut dyn FnMut(&[Frame]) -> bool) -> Result<(), String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    // Saying that it's a file keeps ffmpeg from reading anything else into an odd name.
    let mut input = std::ffi::OsString::from("file:");
    input.push(path);
    let rate = RATE.to_string();
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "quiet", "-protocol_whitelist", "file", "-i"])
        .arg(input)
        .args(["-vn", "-ac", "2", "-ar", &rate, "-f", "f32le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut out = std::io::BufReader::with_capacity(1 << 16, ffmpeg.stdout.take().ok_or("no output")?);
    let (mut bytes, mut frames) = (vec![0u8; 1 << 16], Vec::<Frame>::new());
    let mut enough = false;
    while !enough {
        let mut chunk = out.by_ref().take(bytes.len() as u64);
        let mut count = 0;
        while let Ok(n @ 1..) = chunk.read(&mut bytes[count..]) {
            count += n;
        }
        if count == 0 {
            break;
        }
        let (numbers, _) = bytes[..count].as_chunks::<4>();
        frames.clear();
        frames.extend(numbers.as_chunks::<2>().0.iter().map(|f| f.map(f32::from_le_bytes)));
        enough = !sink(&frames);
    }
    if enough {
        let _ = ffmpeg.kill();
    }
    let end = ffmpeg.wait().map_err(|e| e.to_string())?;
    if enough || end.success() { Ok(()) } else { Err("ffmpeg can't read it either".into()) }
}

#[cfg(windows)]
fn with_system(path: &Path, sink: &mut dyn FnMut(&[Frame]) -> bool) -> windows::core::Result<()> {
    use windows::Win32::Media::MediaFoundation::*;
    use windows::core::HSTRING;
    super::devices::init_com();
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None)?;
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let want = MFCreateMediaType()?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        want.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        want.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        reader.SetCurrentMediaType(stream, None, &want)?;
        loop {
            let (mut flags, mut sample) = (0u32, None);
            reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&mut data, None, Some(&mut len))?;
                let frames = std::slice::from_raw_parts(data as *const Frame, len as usize / 8);
                let more = sink(frames);
                buffer.Unlock()?;
                if !more {
                    return Ok(());
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// Decodes every file in `ETERNAL_VOICE_FORMATS` and saves the result next to it, to compare elsewhere.
    #[test]
    #[ignore = "needs a folder of sound files"]
    fn dumps_a_folder() {
        let folder = std::env::var("ETERNAL_VOICE_FORMATS").expect("set ETERNAL_VOICE_FORMATS");
        for file in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()) {
            if file.extension().is_some_and(|e| e == "raw") {
                continue;
            }
            let mut bytes = Vec::new();
            let result = super::decode(&file, |frames| {
                bytes.extend(frames.iter().flatten().flat_map(|v| v.to_le_bytes()));
                true
            });
            println!("{:?}: {result:?}", file.file_name().unwrap());
            std::fs::write(file.with_extension(format!("{}.raw", file.extension().unwrap().display())), bytes).unwrap();
        }
    }
}
