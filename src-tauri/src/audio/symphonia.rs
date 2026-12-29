use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use std::num::NonZero;
use crossbeam::channel::{Receiver, Sender};
use rodio::Source;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::{Error as SymphoniaError, SeekErrorKind};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, RawValue, StandardTag};
use symphonia::core::formats::probe::Hint;

use super::mod_types::AudioEvent;

// =============================================================================
// REPLAY GAIN
// =============================================================================

pub(super) fn resolve_replay_gain(
    pre_scanned_db: Option<f32>,
    format: &mut Box<dyn FormatReader>,
) -> Option<f32> {
    if let Some(db) = pre_scanned_db {
        return Some(db_to_linear(db));
    }

    let metadata = format.metadata();
    let tags_iter = metadata.current()
        .map(|m| m.media.tags.as_slice())
        .unwrap_or_default()
        .iter();

    let mut track_gain_db: Option<f32> = None;
    let mut album_gain_db: Option<f32> = None;
    let mut r128_gain: Option<f32> = None;

    for tag in tags_iter {
        if let Some(ref std_tag) = tag.std {
            match std_tag {
                StandardTag::ReplayGainTrackGain(s) => {
                    track_gain_db = parse_gain_str(s);
                }
                StandardTag::ReplayGainAlbumGain(s) => {
                    album_gain_db = parse_gain_str(s);
                }
                _ => {}
            }
        } else if tag.raw.key.eq_ignore_ascii_case("R128_TRACK_GAIN") {
            if let RawValue::String(ref s) = tag.raw.value {
                if let Ok(raw) = s.trim().parse::<i32>() {
                    r128_gain = Some((raw as f32 / 256.0) + 5.0);
                }
            }
        }
    }

    let db = track_gain_db.or(album_gain_db).or(r128_gain)?;
    Some(db_to_linear(db))
}

fn parse_gain_str(s: &str) -> Option<f32> {
    let cleaned = s
        .trim()
        .trim_end_matches(['B', 'b'])
        .trim_end_matches(['d', 'D'])
        .trim();
    cleaned.parse::<f32>().ok()
}

#[inline]
fn db_to_linear(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

// =============================================================================
// channel_map => ITU-R BS.775 / SMPTE channel matrix for all src/dst pairs
// =============================================================================

fn channel_map(buf: &mut Vec<f32>, src_ch: u16, dst_ch: u16) {
    if src_ch == dst_ch { return; }

    const C3:  f32 = std::f32::consts::FRAC_1_SQRT_2; // −3 dB
    const C10: f32 = 0.3162; // −10 dB

    let src    = src_ch as usize;
    let dst    = dst_ch as usize;
    let frames = buf.len() / src;

    if src == 1 {
        buf.resize(frames * dst, 0.0);
        for i in (0..frames).rev() {
            let m = buf[i];
            for c in 0..dst { buf[i * dst + c] = m; }
        }
        return;
    }

    let old = std::mem::take(buf);
    buf.reserve(frames * dst);

    #[inline(always)]
    fn s(x: f32) -> f32 { x.clamp(-1.0, 1.0) }

    for f in old.chunks_exact(src) {
        let (fl, fr) = (f[0], f[1]);
        let c = match src { 3 | 5..=8 => f[2], _ => 0.0 };
        let lfe = match src { 6..=8 => f[3], _ => 0.0 };
        let (ls, rs) = match src {
            4        => (f[2], f[3]),
            5        => (f[3], f[4]),
            6..=8    => (f[4], f[5]),
            _        => (0.0,  0.0),
        };
        let (lrs, rrs) = match src {
            7 => (f[6], f[6]),
            8 => (f[6], f[7]),
            _ => (0.0,  0.0),
        };

        let dl = fl + c*C3 + lfe*C10 + ls*C3 + lrs*C3;
        let dr = fr + c*C3 + lfe*C10 + rs*C3 + rrs*C3;
        let pc = (fl + fr) * C3;
        let dls = fl * C3;
        let drs = fr * C3;
        let dlrs = dls * C3;
        let drrs = drs * C3;

        match (src, dst) {
            (_, 1) => {
                buf.push(s(
                    fl * C3 + fr * C3
                    + c
                    + lfe * C10
                    + (ls  + rs ) * 0.5
                    + (lrs + rrs) * 0.5
                ));
            }
            (_, 2) => {
                buf.push(s(dl));
                buf.push(s(dr));
            }
            (4, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s((ls + rs) * 0.5));
            }
            (5, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c + (ls + rs) * C3 * 0.5));
            }
            (6, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c + lfe*C10 + (ls + rs) * C3 * 0.5));
            }
            (7, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c + lfe*C10 + (ls + rs) * C3 * 0.5 + lrs*C3));
            }
            (8, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c + lfe*C10 + (ls + rs) * C3 * 0.5 + (lrs + rrs) * C3 * 0.5));
            }
            (5, 4) => {
                buf.push(s(fl + c*C3));
                buf.push(s(fr + c*C3));
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (6, 4) => {
                buf.push(s(fl + c*C3 + lfe*C10));
                buf.push(s(fr + c*C3 + lfe*C10));
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (7, 4) => {
                buf.push(s(fl + c*C3 + lfe*C10));
                buf.push(s(fr + c*C3 + lfe*C10));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (8, 4) => {
                buf.push(s(fl + c*C3 + lfe*C10));
                buf.push(s(fr + c*C3 + lfe*C10));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (6, 5) => {
                buf.push(s(fl + lfe*C10));
                buf.push(s(fr + lfe*C10));
                buf.push(s(c));
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (7, 5) => {
                buf.push(s(fl + lfe*C10));
                buf.push(s(fr + lfe*C10));
                buf.push(s(c));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (8, 5) => {
                buf.push(s(fl + lfe*C10));
                buf.push(s(fr + lfe*C10));
                buf.push(s(c));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (7, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (8, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (8, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s((lrs + rrs) * 0.5));
            }
            (2, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
            }
            (2, 4) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (2, 5) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (2, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (2, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
                buf.push(s((dls + drs) * 0.5));
            }
            (2, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
                buf.push(s(dlrs));
                buf.push(s(drrs));
            }
            (3, 4) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (3, 5) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (3, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (3, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
                buf.push(s((dls + drs) * 0.5));
            }
            (3, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
                buf.push(s(dlrs));
                buf.push(s(drrs));
            }
            (4, 5) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (4, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (4, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s((ls + rs) * 0.5 * C3));
            }
            (4, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s(ls * C3));
                buf.push(s(rs * C3));
            }
            (5, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (5, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s((ls + rs) * 0.5 * C3));
            }
            (5, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s(ls * C3));
                buf.push(s(rs * C3));
            }
            (6, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s((ls + rs) * 0.5 * C3));
            }
            (6, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s(ls * C3));
                buf.push(s(rs * C3));
            }
            (7, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s(lrs * C3));
                buf.push(s(rrs * C3));
            }
            _ => {
                tracing::debug!(
                    "[AUDIO] channel_map: unhandled {}ch→{}ch, using truncation/zero-pad",
                    src, dst
                );
                for val in f.iter().copied().chain(std::iter::repeat(0.0_f32)).take(dst) {
                    buf.push(val);
                }
            }
        }
    }
}

// =============================================================================
// SymphoniaSource
// =============================================================================

pub(crate) fn probe_with_fallback(
    path: &str,
    mss: MediaSourceStream<'static>,
    hint: &Hint,
    event_tx: Option<Sender<AudioEvent>>,
) -> symphonia::core::errors::Result<Box<dyn FormatReader>> {
    probe_with_fallback_diagnostics(path, mss, hint, event_tx, None)
}

fn probe_with_fallback_diagnostics(
    path: &str,
    mss: MediaSourceStream<'static>,
    hint: &Hint,
    event_tx: Option<Sender<AudioEvent>>,
    diagnostics_out: Option<&mut Option<super::stream_source::StreamDiagnosticsHandle>>,
) -> symphonia::core::errors::Result<Box<dyn FormatReader>> {
    use symphonia::core::errors::Error as SymphoniaError;

    let first = match symphonia::default::get_probe().probe(
        hint,
        mss,
        FormatOptions::default(),
        MetadataOptions::default(),
    ) {
        Ok(fmt) => return Ok(fmt),
        Err(e) => e,
    };
    if !is_about_the_bytes(&first) {
        return Err(first);
    }

    // Reopen eagerly: formats that need the stream length or an
    // end-of-file moov atom (non-faststart MP4) require a seekable source.
    let mut diagnostics = None;
    let mut reopen = || {
        let (media_src, retry_diag) =
            super::stream_source::open_media_source_with_diagnostics(path, event_tx.clone())
                .map_err(|e| {
                    SymphoniaError::IoError(std::io::Error::new(std::io::ErrorKind::NotFound, e))
                })?;
        if retry_diag.is_some() {
            diagnostics = retry_diag;
        }
        Ok(MediaSourceStream::new(media_src, Default::default()))
    };
    let opts = ProbeOptions {
        max_probe_depth: 16 * 1024 * 1024,
        ..Default::default()
    };

    let mut result = Err(first);
    if matches!(result, Err(SymphoniaError::Unsupported(_))) {
        tracing::warn!("[AUDIO] Probe depth exhausted for '{}', retrying with 16 MB limit", path);
        let mut probe = Probe::new_with_options(&opts);
        symphonia::default::register_enabled_formats(&mut probe);
        result = reopen().and_then(|mss| {
            probe.probe(hint, mss, FormatOptions::default(), MetadataOptions::default())
        });
    }
    // A tag the reader refuses stops the whole open, though the sound after it may be fine.
    if matches!(&result, Err(e) if is_about_the_bytes(e)) {
        tracing::warn!("[AUDIO] Probe failed for '{}', retrying without reading tags", path);
        let mut probe = Probe::new_with_options(&opts);
        register_formats_without_tags(&mut probe);
        let untagged = reopen().and_then(|mss| {
            probe.probe(hint, mss, FormatOptions::default(), MetadataOptions::default())
        });
        if untagged.is_ok() {
            result = untagged;
        }
    }
    if let (Some(slot), Some(found)) = (diagnostics_out, diagnostics) {
        *slot = Some(found);
    }
    result
}

/// Whether what was read is at fault, so that reading it another way may help. A failed connection is not.
fn is_about_the_bytes(error: &symphonia::core::errors::Error) -> bool {
    match error {
        symphonia::core::errors::Error::IoError(e) => e.kind() == std::io::ErrorKind::UnexpectedEof,
        _ => true,
    }
}

/// Every format `register_enabled_formats` knows with the features in Cargo.toml, and none of its tag readers.
fn register_formats_without_tags(probe: &mut Probe) {
    use symphonia::default::formats::*;
    probe.register_format::<AdtsReader<'_>>();
    probe.register_format::<CafReader<'_>>();
    probe.register_format::<FlacReader<'_>>();
    probe.register_format::<IsoMp4Reader<'_>>();
    probe.register_format::<MpaReader<'_>>();
    probe.register_format::<AiffReader<'_>>();
    probe.register_format::<WavReader<'_>>();
    probe.register_format::<OggReader<'_>>();
    probe.register_format::<MkvReader<'_>>();
}

use symphonia::core::formats::probe::{Probe, ProbeOptions};

pub struct SymphoniaSource {
    pub format: Box<dyn FormatReader>,
    pub decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
    pub track_id: u32,
    pub sample_buf: Option<Vec<f32>>,
    pub sample_pos: usize,
    pub channels: NonZero<u16>,
    pub sample_rate: NonZero<u32>,
    pub duration: Option<Duration>,
    pub replay_gain: Option<f32>,
    pub replay_gain_enabled: Arc<AtomicBool>,
    pub done: bool,
    pub seek_rx: Receiver<Duration>,
    pub volume: Arc<AtomicU32>,
    pub frame_count: usize,
    pub repeat_one_rx: Receiver<bool>,
    pub repeat_one: bool,
    pub event_tx: Sender<AudioEvent>,
    pub generation: u64,
    pub use_coarse_seek: bool,
    /// Progressive muxed streams start non-seekable; the first seek opts in.
    pub seek_gate: Option<super::stream_source::SeekGate>,
    pub codec_name: String,
    pub bits_per_sample: Option<u16>,
    pub skip_silence_enabled: Arc<AtomicBool>,
    pub intro_silence_trimmed: bool,
    pub seek_flushed: bool,
    pub diagnostics: Option<super::stream_source::StreamDiagnosticsHandle>,
    pub packets_decoded: u64,
    pub decoded_frames: u64,
    /// Packets the decoder refused.
    pub refused_packets: u64,
    /// Where the last jump went, and the frames decoded since: together, how far the sound has come.
    pub jumped_to: Duration,
    pub frames_since_jump: u64,
    /// Whether the last jump went past the end of the file.
    pub past_end: bool,
    /// How long a stream is in bytes. None for a file on this device, which can be read through in no time.
    stream_len: Option<u64>,
    /// Whether a second of it takes the same room everywhere, once that was looked at.
    is_even: Option<bool>,
}

impl SymphoniaSource {
    pub fn open(
        path: &str,
        replay_gain_db: Option<f32>,
        seek_rx: Receiver<Duration>,
        repeat_one_rx: Receiver<bool>,
        event_tx: Sender<AudioEvent>,
        generation: u64,
        volume: Arc<AtomicU32>,
        replay_gain_enabled: Arc<AtomicBool>,
        skip_silence_enabled: Arc<AtomicBool>,
        device_channels: NonZero<u16>,
    ) -> Result<Self, String> {
        let opened = super::stream_source::open_media_source_for_playback(
            path,
            Some(event_tx.clone()),
        )?;
        let super::stream_source::OpenedMediaSource {
            source,
            seek_gate,
            mut diagnostics,
        } = opened;

        let stream_len = source.byte_len().filter(|_| super::stream_source::is_http_url(path));
        let mss = MediaSourceStream::new(source, Default::default());

        let mut hint = Hint::new();
        if let Some(ext) = super::stream_source::infer_url_extension(path) {
            hint.with_extension(&ext);
        }

        let mut format = probe_with_fallback_diagnostics(
            path,
            mss,
            &hint,
            Some(event_tx.clone()),
            Some(&mut diagnostics),
        )
        .map_err(|e| {
            if let Some(summary) = diagnostics.as_ref().and_then(|d| d.summary()) {
                format!("Failed to probe {}: {} [stream: {}]", path, e, summary)
            } else {
                format!("Failed to probe {}: {}", path, e)
            }
        })?;
        let track = format.default_track(symphonia::core::formats::TrackType::Audio)
        .ok_or_else(|| format!("No audio track found in {}", path))?;
        let audio_params = match &track.codec_params {
            Some(symphonia::core::codecs::CodecParameters::Audio(p)) => p,
            _ => return Err(format!("No audio codec params in {}", path)),
        };
        let track_id = track.id;
        let sample_rate = NonZero::new(audio_params.sample_rate.unwrap_or(44100))
            .ok_or("Sample rate is 0")?;
        let source_channels = audio_params.channels.as_ref().map(|c| c.count() as u16).unwrap_or(2);
        let channels = device_channels;
        let duration = track.time_base.and_then(|tb| {
            track.duration.and_then(|d| {
                let time = tb.calc_time(symphonia::core::units::Timestamp::from(d.get() as i64))?;
                Some(std::time::Duration::from_secs_f64(time.as_secs_f64()))
            })
        });
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(audio_params, &AudioDecoderOptions::default())
            .map_err(|e| format!("Failed to create decoder for {}: {}", path, e))?;

        let codec_name = match audio_params.codec {
            symphonia::core::codecs::audio::well_known::CODEC_ID_ALAC => "ALAC".to_string(),
            symphonia::core::codecs::audio::well_known::CODEC_ID_FLAC => "FLAC".to_string(),
            symphonia::core::codecs::audio::well_known::CODEC_ID_AAC => "AAC".to_string(),
            symphonia::core::codecs::audio::well_known::CODEC_ID_MP3 => "MP3".to_string(),
            symphonia::core::codecs::audio::well_known::CODEC_ID_VORBIS => "Ogg Vorbis".to_string(),
            symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS => "Opus".to_string(),
            _ => std::path::Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| match s.to_ascii_lowercase().as_str() {
                    "flac" => "FLAC".to_string(),
                    "mp3" => "MP3".to_string(),
                    "alac" => "ALAC".to_string(),
                    "m4a" => "AAC / ALAC".to_string(),
                    "aac" => "AAC".to_string(),
                    "ogg" | "oga" => "Ogg Vorbis".to_string(),
                    "opus" => "Opus".to_string(),
                    "wav" => "WAV / PCM".to_string(),
                    "aif" | "aiff" => "AIFF".to_string(),
                    other => other.to_uppercase(),
                })
                .unwrap_or_else(|| "Audio".to_string()),
        };
        let bits_per_sample = audio_params.bits_per_sample.map(|b| b as u16);

        let replay_gain = resolve_replay_gain(replay_gain_db, &mut format);

        let non_audio_tracks: Vec<_> = format.tracks()
            .iter()
            .filter(|t| !matches!(t.track_type(), Some(symphonia::core::formats::TrackType::Audio)))
            .collect();
        let use_coarse_seek = !non_audio_tracks.is_empty();

        if use_coarse_seek {
            tracing::warn!(
                "[AUDIO] '{}' has {} non-audio stream(s) — using coarse seek",
                path,
                non_audio_tracks.len()
            );
        }

        tracing::info!("[AUDIO] Track: {}Hz {}ch (device {}ch) — {}", sample_rate, source_channels, channels, path);
        Ok(Self {
            format,
            decoder,
            track_id,
            sample_buf: None,
            sample_pos: 0,
            channels,
            sample_rate,
            duration,
            done: false,
            replay_gain,
            replay_gain_enabled,
            seek_rx,
            volume,
            frame_count: 0,
            repeat_one_rx,
            repeat_one: false,
            event_tx,
            generation,
            use_coarse_seek,
            seek_gate,
            codec_name,
            bits_per_sample,
            skip_silence_enabled,
            intro_silence_trimmed: false,
            seek_flushed: false,
            diagnostics,
            packets_decoded: 0,
            decoded_frames: 0,
            refused_packets: 0,
            jumped_to: Duration::ZERO,
            frames_since_jump: 0,
            past_end: false,
            stream_len,
            is_even: None,
        })
    }

    /// Whether the place of a second in this stream can be told from the length of both. An MP3 says nowhere where
    /// its seconds are, so an accurate jump reads all that comes before the place, and a stream has to load that first.
    fn can_reckon(&mut self) -> bool {
        const LOOKED_AT: usize = 8;
        let (Some(len), Some(whole), "MP3") = (self.stream_len, self.duration, self.codec_name.as_str()) else { return false };
        if let Some(is_even) = self.is_even {
            return is_even;
        }
        let rates: Vec<f64> = std::iter::from_fn(|| self.format.next_packet().ok().flatten())
            .filter(|packet| packet.dur.get() > 0)
            .take(LOOKED_AT)
            .map(|packet| packet.data.len() as f64 * self.sample_rate.get() as f64 / packet.dur.get() as f64)
            .collect();
        if rates.len() < LOOKED_AT || whole.is_zero() {
            return false;
        }
        // The file also holds its tags.
        let average = len as f64 / whole.as_secs_f64();
        let is_even = rates.iter().all(|rate| (rate / average - 1.0).abs() < 0.02);
        self.is_even = Some(is_even);
        is_even
    }

    pub fn seek(&mut self, pos: Duration) {
        self.intro_silence_trimmed = true;
        self.seek_flushed = true;
        let secs = pos.as_secs_f64();
        let Some(time) = symphonia::core::units::Time::try_from_secs_f64(secs) else {
            tracing::warn!("[AUDIO] seek: invalid position {:?}", pos);
            return;
        };
        let seek_mode = if self.use_coarse_seek {
            tracing::debug!("[AUDIO] seek: using Coarse mode (non-audio streams present)");
            SeekMode::Coarse
        } else if self.can_reckon() {
            SeekMode::Coarse
        } else {
            SeekMode::Accurate
        };
        if let Some(gate) = &self.seek_gate {
            gate.allow();
        }
        self.jumped_to = pos;
        self.frames_since_jump = 0;
        self.past_end = false;
        match self.format.seek(seek_mode, SeekTo::Time {
            time,
            track_id: Some(self.track_id),
        }) {
            Ok(_) => {}
            // the file stays where it was, or is read to its end: what it gave now would be of another place
            Err(SymphoniaError::SeekError(SeekErrorKind::OutOfRange)) => self.past_end = true,
            Err(e) => tracing::warn!("[AUDIO] seek error: {}", e),
        }
        self.decoder.reset();
        self.sample_buf = None;
        self.sample_pos = 0;
        self.done = false;
    }

    /// The next packet's sound. A file none of which could be decoded has failed, not ended: as an end, the
    /// next one would play, and the one after it.
    fn refill(&mut self) -> RefillResult {
        let result = self.next_sound();
        if result != RefillResult::Eof || self.decoded_frames > 0 || self.refused_packets == 0 {
            return result;
        }
        let message = format!(
            "Stream gave no sound: read as {}, {} packets refused",
            self.codec_name, self.refused_packets
        );
        self.fail(message)
    }

    fn fail(&self, message: String) -> RefillResult {
        let place = self.jumped_to.as_secs_f64() + self.frames_since_jump as f64 / self.sample_rate.get() as f64;
        // not one of no sound and no jump: where it is to start may still be on its way here
        tell_failure(&self.event_tx, &self.seek_rx, self.generation, (place > 0.0).then_some(place), message);
        RefillResult::Error
    }

    fn next_sound(&mut self) -> RefillResult {
        if self.past_end {
            return RefillResult::Eof;
        }
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => {
                    if let Some(ref diag) = self.diagnostics {
                        let expected_secs = self.duration.map(|d| d.as_secs_f64()).unwrap_or(0.0);
                        let decoded_secs =
                            self.decoded_frames as f64 / self.sample_rate.get() as f64;
                        if diag.has_runtime_error()
                            || (expected_secs >= 10.0
                                && decoded_secs.max(self.jumped_to.as_secs_f64()) < (expected_secs * 0.25).min(5.0))
                        {
                            let summary = diag.summary().unwrap_or_default();
                            let msg = format!(
                                "Stream ended prematurely at {:.2}s/{:.1}s ({} packets) [stream: {}]",
                                decoded_secs, expected_secs, self.packets_decoded, summary
                            );
                            return self.fail(msg);
                        }
                    }
                    return RefillResult::Eof;
                }
                Err(SymphoniaError::IoError(ref io_err)) => {
                    let is_eof = io_err.kind() == std::io::ErrorKind::UnexpectedEof;
                    if let Some(ref diag) = self.diagnostics {
                        if !is_eof || diag.has_runtime_error() {
                            let decoded_secs =
                                self.decoded_frames as f64 / self.sample_rate.get() as f64;
                            let summary = diag.summary().unwrap_or_default();
                            let msg = format!(
                                "Stream I/O error at {:.2}s ({} packets): {} [stream: {}]",
                                decoded_secs, self.packets_decoded, io_err, summary
                            );
                            return self.fail(msg);
                        }
                    }
                    return RefillResult::Eof;
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(ref err) => {
                    if let Some(ref diag) = self.diagnostics {
                        let decoded_secs =
                            self.decoded_frames as f64 / self.sample_rate.get() as f64;
                        let summary = diag.summary().unwrap_or_default();
                        let msg = format!(
                            "Stream demux error at {:.2}s ({} packets): {} [stream: {}]",
                            decoded_secs, self.packets_decoded, err, summary
                        );
                        return self.fail(msg);
                    }
                    return RefillResult::Eof;
                }
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    self.packets_decoded = self.packets_decoded.saturating_add(1);
                    let buf = self.sample_buf.get_or_insert_with(Vec::new);
                    buf.clear();
                    decoded.copy_to_vec_interleaved(buf);

                    let decoded_ch = decoded.spec().channels().count() as u16;
                    let dst_ch = self.channels.get();
                    if decoded_ch != dst_ch {
                        channel_map(buf, decoded_ch, dst_ch);
                    }
                    let frames = (buf.len() / dst_ch as usize) as u64;
                    self.decoded_frames = self.decoded_frames.saturating_add(frames);
                    self.frames_since_jump = self.frames_since_jump.saturating_add(frames);

                    if self.skip_silence_enabled.load(Ordering::Relaxed) && !self.intro_silence_trimmed {
                        const SILENCE_THRESH: f32 = 0.001; // -60 dBFS
                        let mut first_audible_idx = None;
                        let ch_usize = dst_ch as usize;

                        for (i, &s) in buf.iter().enumerate() {
                            if s.abs() >= SILENCE_THRESH {
                                first_audible_idx = Some(i - (i % ch_usize));
                                break;
                            }
                        }

                        if let Some(audible_idx) = first_audible_idx {
                            self.intro_silence_trimmed = true;
                            self.sample_pos = audible_idx;
                            return RefillResult::Filled;
                        } else {
                            // Entire buffer is silence during intro; skip to next packet
                            continue;
                        }
                    }

                    self.sample_pos = 0;
                    return RefillResult::Filled;
                }
                Err(SymphoniaError::DecodeError(_)) => {
                    self.refused_packets = self.refused_packets.saturating_add(1);
                    continue;
                }
                Err(_) => {
                    self.refused_packets = self.refused_packets.saturating_add(1);
                    return RefillResult::Eof;
                }
            }
        }
    }
}

/// Says that a track failed, after saying how far its sound came: the clock runs on while a stream hangs, so
/// only the decoder knows where to go on from. A jump asked for during the hang is where to go on instead.
pub(super) fn tell_failure(
    event_tx: &Sender<AudioEvent>,
    seek_rx: &Receiver<Duration>,
    generation: u64,
    place: Option<f64>,
    message: String,
) {
    tracing::warn!("[AUDIO] {} (gen {})", message, generation);
    let place = match seek_rx.try_iter().last() {
        // it was told to stop
        Some(Duration::MAX) => return,
        Some(jump) => Some(jump.as_secs_f64()),
        None => place,
    };
    let _ = event_tx.try_send(AudioEvent::SourceFailed { generation, place, message });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefillResult {
    Filled,
    Eof,
    Error,
}

impl Iterator for SymphoniaSource {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.done {
            return None;
        }

        if self.frame_count == 0 {
            if let Ok(pos) = self.seek_rx.try_recv() {
                if pos == Duration::MAX {
                    self.done = true;
                    return None;
                }
                self.seek(pos);
                let secs = pos.as_secs_f64();
                let _ = self
                    .event_tx
                    .try_send(AudioEvent::StateChanged { generation: self.generation, position: secs });
            }
            while let Ok(v) = self.repeat_one_rx.try_recv() {
                self.repeat_one = v;
            }
            self.frame_count = (self.sample_rate.get() as usize / 100) * self.channels.get() as usize;
        }
        self.frame_count -= 1;

        loop {
            if let Some(ref buf) = self.sample_buf {
                if self.sample_pos < buf.len() {
                    let s = buf[self.sample_pos];
                    self.sample_pos += 1;
                    let s = if self.replay_gain_enabled.load(Ordering::Relaxed) {
                        match self.replay_gain {
                            Some(gain) => s * gain,
                            None => s,
                        }
                    } else {
                        s
                    };
                    let vol = f32::from_bits(self.volume.load(Ordering::Relaxed));
                    return Some(s * vol);
                }
            }
            match self.refill() {
                RefillResult::Filled => {}
                RefillResult::Error => {
                    self.done = true;
                    return None;
                }
                RefillResult::Eof => {
                    if self.repeat_one {
                        self.seek(Duration::ZERO);
                        let _ = self
                            .event_tx
                            .try_send(AudioEvent::StateChanged { generation: self.generation, position: 0.0 });
                        continue;
                    }
                    self.done = true;
                    let _ = self.event_tx.try_send(AudioEvent::TrackFinished {
                        generation: self.generation,
                    });
                    return None;
                }
            }
        }
    }
}

impl Source for SymphoniaSource {
    fn current_span_len(&self) -> Option<usize> {
        self.sample_buf
            .as_ref()
            .map(|b| b.len().saturating_sub(self.sample_pos).max(1))
            .or(Some(441))
    }
    fn channels(&self) -> NonZero<u16> {
        self.channels
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.sample_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        self.duration
    }
}

#[cfg(test)]
mod tag_tests {
    use super::*;

    /// An ID3v2.3 text frame.
    fn text_frame(id: &[u8; 4], text: &[u8]) -> Vec<u8> {
        let mut frame = id.to_vec();
        frame.extend((text.len() as u32).to_be_bytes());
        frame.extend([0, 0]);
        frame.extend(text);
        frame
    }

    fn utf16(text: &str) -> Vec<u8> {
        let mut bytes = vec![1u8, 0xff, 0xfe];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        bytes
    }

    /// Silent 128 kbit/s MP3 frames after a tag.
    fn mp3_after(name: &str, tag: &[u8]) -> std::path::PathBuf {
        mp3_of(name, tag, 200)
    }

    fn mp3_of(name: &str, tag: &[u8], frames: usize) -> std::path::PathBuf {
        let mut bytes = tag.to_vec();
        for _ in 0..frames {
            let mut mp3 = vec![0u8; 417];
            mp3[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x44]);
            bytes.extend(mp3);
        }
        let path = std::env::temp_dir().join(format!("airwyrm-{name}-{}.mp3", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// A tag whose first FF FE reads as an MP1 frame of 108 bytes, with the next FF FE just where that frame ends:
    /// two in step are what a search for sound takes as proof.
    fn tag_like_mp1() -> Vec<u8> {
        let mut frames = text_frame(b"TYER", &utf16("2024"));
        frames.extend(text_frame(b"TENC", &[b' '; 77]));
        frames.extend(text_frame(b"TCON", &utf16("Podcast")));
        let mut tag = b"ID3\x03\0\0\0\0".to_vec();
        tag.extend([(frames.len() >> 7) as u8, (frames.len() & 0x7f) as u8]);
        tag.extend(frames);
        assert_eq!((&tag[21..23], &tag[129..131]), (&[0xff, 0xfe][..], &[0xff, 0xfe][..]));
        tag
    }

    fn open(path: &str) -> (SymphoniaSource, Receiver<AudioEvent>) {
        let (event_tx, events) = crossbeam::channel::unbounded();
        let source = SymphoniaSource::open(
            path,
            None,
            crossbeam::channel::unbounded().1,
            crossbeam::channel::unbounded().1,
            event_tx,
            1,
            Arc::new(AtomicU32::new(1f32.to_bits())),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            NonZero::new(2).unwrap(),
        )
        .unwrap();
        (source, events)
    }

    #[test]
    fn a_tag_in_utf16_is_not_taken_for_sound() {
        let path = mp3_after("tag", &tag_like_mp1());
        let (mut source, _events) = open(path.to_str().unwrap());
        assert_eq!(source.codec_name, "MP3");
        assert!(source.by_ref().take(44_100).count() == 44_100);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_tag_that_cannot_be_read_does_not_keep_the_sound_from_playing() {
        let tags: [(&str, &[u8]); 4] = [
            ("version", b"ID3\x05\0\0\0\0\0\x0a\0\0\0\0\0\0\0\0\0\0"),
            ("compressed", b"ID3\x02\0\x40\0\0\0\x0a\0\0\0\0\0\0\0\0\0\0"),
            ("extended", b"ID3\x03\0\x40\0\0\0\x0a\0\0\0\x01\0\0\0\0\0\0"),
            ("too-long", b"ID3\x03\0\0\x01\0\0\0"),
        ];
        for (name, tag) in tags {
            let path = mp3_after(name, tag);
            let (source, _events) = open(path.to_str().unwrap());
            assert_eq!(source.take(44_100).count(), 44_100, "{name}");
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn a_failure_says_how_far_the_sound_came() {
        let path = mp3_after("place", &[]);
        let (mut source, events) = open(path.to_str().unwrap());
        assert_eq!(source.by_ref().take(88_200).count(), 88_200);
        source.seek(Duration::from_secs(2));
        assert_eq!(source.by_ref().take(44_100).count(), 44_100);
        source.fail("Stream I/O error".into());
        let told: Vec<_> = events.try_iter().collect();
        let [.., AudioEvent::SourceFailed { generation: 1, place: Some(place), .. }] = told[..] else { panic!("{told:?}") };
        assert!((place - 2.5).abs() < 0.05, "{place}");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_failure_before_the_first_sound_says_where_it_was_to_start() {
        let path = mp3_after("start", &[]);
        let (mut source, events) = open(path.to_str().unwrap());
        source.fail("Stream I/O error".into());
        source.seek(Duration::from_secs(3));
        source.fail("Stream I/O error".into());
        let places: Vec<_> = events.try_iter().filter_map(|e| match e {
            AudioEvent::SourceFailed { place, .. } => Some(place),
            _ => None,
        }).collect();
        assert_eq!(places, [None, Some(3.0)]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_failure_goes_on_from_a_jump_made_meanwhile_and_is_not_told_of_a_track_that_was_left() {
        let (event_tx, events) = crossbeam::channel::unbounded();
        let (seek_tx, seek_rx) = crossbeam::channel::unbounded();
        let places = |events: &Receiver<AudioEvent>| -> Vec<Option<f64>> {
            events.try_iter().map(|e| match e {
                AudioEvent::SourceFailed { place, .. } => place,
                other => panic!("{other:?}"),
            }).collect()
        };
        for jump in [40, 90] {
            seek_tx.send(Duration::from_secs(jump)).unwrap();
        }
        tell_failure(&event_tx, &seek_rx, 1, Some(12.0), "Stream I/O error".into());
        assert_eq!(places(&events), [Some(90.0)]);
        seek_tx.send(Duration::MAX).unwrap();
        tell_failure(&event_tx, &seek_rx, 1, Some(12.0), "Stream I/O error".into());
        assert!(places(&events).is_empty());
    }

    #[test]
    fn a_file_that_gives_no_sound_fails_and_does_not_end() {
        let path = mp3_after("mute", &[]);
        let (mut source, events) = open(path.to_str().unwrap());
        // An MP1 decoder refuses every packet of an MP3.
        let mut params = symphonia::core::codecs::audio::AudioCodecParameters::new();
        params.for_codec(symphonia::core::codecs::audio::well_known::CODEC_ID_MP1).with_sample_rate(44_100);
        source.decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .unwrap();
        assert_eq!(source.next(), None);
        let told: Vec<_> = events.try_iter().collect();
        assert!(told.iter().any(|e| matches!(e, AudioEvent::SourceFailed { .. })), "{told:?}");
        assert!(!told.iter().any(|e| matches!(e, AudioEvent::TrackFinished { .. })), "{told:?}");
        let _ = std::fs::remove_file(path);
    }

    /// Serves `path` until the test is over, whole each time it is asked for.
    fn served(path: &std::path::Path) -> String {
        use std::io::{Read, Write};
        let file = std::fs::read(path).unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/a.mp3", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut asked in server.incoming().flatten() {
                let _ = asked.read(&mut [0; 4096]);
                let head = "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nConnection: close";
                let _ = write!(asked, "{head}\r\nContent-Length: {}\r\n\r\n", file.len());
                let _ = asked.write_all(&file);
            }
        });
        address
    }

    #[test]
    fn a_jump_to_the_end_of_a_file_ends_it() {
        // Twenty-six seconds.
        let path = mp3_of("end", &[], 1000);
        for from in [path.to_str().unwrap().to_string(), served(&path)] {
            for (at, left) in [(25.5, 0.0..1.0), (26.2, 0.0..0.1), (40.0, 0.0..0.1)] {
                let (mut source, events) = open(&from);
                assert_eq!(source.by_ref().take(44_100).count(), 44_100);
                source.seek(Duration::from_secs_f64(at));
                let heard = source.by_ref().count() as f64 / 88_200.0;
                assert!(left.contains(&heard), "{from}: {heard} s from {at}");
                let told: Vec<_> = events.try_iter().filter(|e| !matches!(e, AudioEvent::BufferProgress { .. })).collect();
                assert!(matches!(told[..], [AudioEvent::TrackFinished { .. }]), "{from}: {told:?} from {at}");
            }
        }
        let _ = std::fs::remove_file(path);
    }
}
