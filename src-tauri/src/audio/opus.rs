//! opus decoding
//!
//! symphonia has no built-in opus decoder
//! but the "ogg"/"mkv" container features are enough to demux opus packets out of .opus/.ogg files and Opus-in-WebM/Matroska
//! this module reuses symphonia as a packet-level demuxer and routes the raw Opus packet payloads to
//! opus_rs::OpusDecoder instead of symphonia::core::codecs::audio::AudioDecoder
//!
use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use std::num::NonZero;

use crossbeam::channel::{Receiver, Sender};
use rodio::Source;

use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{TimeBase, Timestamp};

use opus_rs::multistream::{ChannelMappingTable, MultistreamDecoder};
use opus_rs::OpusDecoder;

use super::mod_types::AudioEvent;
use super::symphonia::{resolve_replay_gain, tell_failure};

// opus always decodes internally at (up to) 48 khz regardless of the original encode rate (RFC 6716 2)
// we always request the max here and let the resampler match the device output rate
const OPUS_DECODE_RATE: u32 = 48_000;

// the longest packet there is, 120 ms, in frames
const LONGEST_PACKET: i64 = OPUS_DECODE_RATE as i64 * 12 / 100;

// how long before the place of a jump to begin decoding, in frames:
// the 80 ms a decoder needs to settle (RFC 7845 4.6) and the longest packet
const SEEK_ROOM: i64 = OPUS_DECODE_RATE as i64 / 5;

// symphonia's WebM reader may count a cluster it sought from zero and not from the cluster's own time,
// so a packet it finds is only sure to be where it says when that is later than any cluster is long (an i16 of ticks)
const SURE_TICKS: i64 = 33_000;

// RFC 7845 5.1 => the ogg-opus identification header "OpusHead"
// symphonia's Ogg demuxer surfaces this as the track's codec extra_data
// (the raw first packet of the logical stream)
struct OpusHead {
    channels: u8,
    pre_skip: u16,
    // output_gain is a Q7.8 fixed-point dB value
    // stored as-is and applied as a linear multiplier at decode time
    output_gain_db: f32,
    // Some(table) for mapping_family != 0 (multistream/surround) tracks,
    // parsed straight out of the bytes that follow the fixed 19-byte prefix
    // None means single-stream mono/stereo
    channel_mapping: Option<ChannelMappingTable>,
}

impl OpusHead {
    /// parses RFC 7845 5.1's fixed 19-byte header prefix, plus (when present)
    /// the 5.1.1 channel mapping table that follows it for multistream/surround tracks
    /// returns a fallback (stereo, no pre-skip/gain, no mapping table) if the bytes are
    /// missing or too short to be a real OpusHead, so a malformed/absent header fails gracefully
    fn parse(extra_data: &[u8], fallback_channels: u8) -> Self {
        // layout: "OpusHead"(8) | version(1) | channels(1) | pre_skip(2 LE)
        //       | input_sample_rate(4 LE) | output_gain(2 LE, Q7.8) | mapping_family(1)
        //       | [stream_count(1) | coupled_count(1) | channel_mapping[channels] ] (mapping_family != 0 only)
        if extra_data.len() < 19 || &extra_data[0..8] != b"OpusHead" {
            tracing::warn!(
                "[AUDIO] OpusHead missing/malformed (got {} bytes) — using defaults",
                extra_data.len()
            );
            return Self {
                channels: fallback_channels,
                pre_skip: 0,
                output_gain_db: 0.0,
                channel_mapping: None,
            };
        }

        let channels = extra_data[9];
        let pre_skip = u16::from_le_bytes([extra_data[10], extra_data[11]]);
        let output_gain_raw = i16::from_le_bytes([extra_data[16], extra_data[17]]);
        let output_gain_db = output_gain_raw as f32 / 256.0;

        // ChannelMappingTable::parse returns None both for mapping_family == 0 and
        // for a table that's present-but-truncated, 
        // so a malformed extension also falls back gracefully
        let mapping_family = extra_data[18];
        let channel_mapping = ChannelMappingTable::parse(mapping_family, channels, &extra_data[19..]);
        if mapping_family != 0 && channel_mapping.is_none() {
            tracing::warn!(
                "[AUDIO] OpusHead declares mapping_family {} but channel mapping table is truncated — \
                 falling back to single-stream decode",
                mapping_family
            );
        }

        Self {
            channels,
            pre_skip,
            output_gain_db,
            channel_mapping,
        }
    }

    #[inline]
    fn output_gain_linear(&self) -> f32 {
        10.0f32.powf(self.output_gain_db / 20.0)
    }
}

/// either a plain single-stream decoder (mono/stereo)
/// or a multistream decoder (channel mapping family 1 surround, e.g. 5.1/7.1)
/// CELT/SILK never see more than 2 channels either way
/// the multistream branch just fans a packet out to several single-stream decoders and reassembles the result
enum AnyOpusDecoder {
    Single(OpusDecoder),
    Multi(MultistreamDecoder),
}

impl AnyOpusDecoder {
    fn new(
        rate: i32,
        channels: u8,
        mapping: Option<&ChannelMappingTable>,
    ) -> Result<Self, String> {
        match mapping {
            Some(table) => MultistreamDecoder::new(rate, table.clone())
                .map(AnyOpusDecoder::Multi)
                .map_err(|e| format!("Failed to create multistream Opus decoder: {}", e)),
            None => OpusDecoder::new(rate, channels as usize)
                .map(AnyOpusDecoder::Single)
                .map_err(|e| format!("Failed to create Opus decoder: {:?}", e)),
        }
    }

    #[inline]
    fn decode(
        &mut self,
        packet: &[u8],
        frame_size: usize,
        out: &mut [f32],
    ) -> Result<usize, String> {
        match self {
            AnyOpusDecoder::Single(d) => {
                d.decode(packet, frame_size, out).map_err(|e| format!("{:?}", e))
            }
            AnyOpusDecoder::Multi(d) => {
                d.decode(packet, frame_size, out).map_err(|e| format!("{:?}", e))
            }
        }
    }
}

fn probe_opus(
    path: &str,
    mss: MediaSourceStream<'static>,
    hint: &Hint,
) -> symphonia::core::errors::Result<Box<dyn FormatReader>> {
    symphonia::default::get_probe()
        .probe(hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| {
            tracing::warn!("[AUDIO] Opus probe failed for '{}': {}", path, e);
            e
        })
}

pub struct OpusSource {
    /// none once it could not be opened anew
    pub format: Option<Box<dyn FormatReader>>,
    pub decoder: AnyOpusDecoder,
    /// retained so seek() and the ResetRequired path in refill() can rebuild the decoder with identical parameters
    channel_mapping: Option<ChannelMappingTable>,
    pub track_id: u32,
    time_base: TimeBase,
    /// the timestamp of the song's first packet, once it was read
    first_ts: Option<i64>,
    /// the frame the next packet begins at, counted from the first packet
    at: i64,
    pub pre_skip: u16,
    /// the frame to play from, counted likewise: what comes before it is dropped
    /// pre_skip at the start, which mirrors what libopus/opusdec do, since the pre-skip samples are encoder priming, not real audio
    play_from: i64,
    pub output_gain: f32,
    pub sample_buf: Vec<f32>,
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
    pub seek_flushed: bool,
    /// What broke the stream off, which is no end of the song.
    broken_off: Option<String>,
}

impl OpusSource {
    pub fn open(
        path: &str,
        replay_gain_db: Option<f32>,
        seek_rx: Receiver<Duration>,
        repeat_one_rx: Receiver<bool>,
        event_tx: Sender<AudioEvent>,
        generation: u64,
        volume: Arc<AtomicU32>,
        replay_gain_enabled: Arc<AtomicBool>,
        device_channels: NonZero<u16>,
    ) -> Result<Self, String> {
        let media_src = super::stream_source::open_media_source_with_progress(
            path,
            Some(event_tx.clone()),
        )?;
        let mss = MediaSourceStream::new(media_src, Default::default());

        let mut hint = Hint::new();
        if let Some(ext) = super::stream_source::infer_url_extension(path) {
            hint.with_extension(&ext);
        }

        let mut format =
            probe_opus(path, mss, &hint).map_err(|e| format!("Failed to probe {}: {}", path, e))?;

        let track = format
            .default_track(symphonia::core::formats::TrackType::Audio)
            .ok_or_else(|| format!("No audio track found in {}", path))?;

        let audio_params = match &track.codec_params {
            Some(symphonia::core::codecs::CodecParameters::Audio(p)) => p,
            _ => return Err(format!("No audio codec params in {}", path)),
        };

        let track_id = track.id;
        let time_base = track.time_base.ok_or_else(|| format!("No time base in {}", path))?;

        let extra_data: &[u8] = audio_params
            .extra_data
            .as_deref()
            .unwrap_or(&[]);

        let fallback_channels = audio_params
            .channels
            .as_ref()
            .map(|c| c.count() as u8)
            .unwrap_or(2);

        let head = OpusHead::parse(extra_data, fallback_channels);

        // plain mono/stereo (mapping_family == 0,
        // or a truncated mapping table that OpusHead::parse already fell back from)
        // goes through the single-stream OpusDecoder
        // mapping_family 1 (5.1/7.1-style surround) routes through MultistreamDecoder instead
        // see opus_rs::multistream
        // either way CELT/SILK itself only ever decodes 1 or 2 channels per elementary stream
        let decoder = AnyOpusDecoder::new(
            OPUS_DECODE_RATE as i32,
            head.channels,
            head.channel_mapping.as_ref(),
        )
        .map_err(|e| format!("{} for {}", e, path))?;

        let duration = track.time_base.and_then(|tb| {
            track.duration.and_then(|d| {
                let time = tb.calc_time(symphonia::core::units::Timestamp::from(d.get() as i64))?;
                Some(std::time::Duration::from_secs_f64(time.as_secs_f64()))
            })
        });

        // opus files carry ReplayGain similar to other Ogg-tagged format
        // (vorbis comments, plus R128_TRACK_GAIN which Opus conventionally uses)
        // reuse symphonia.rs's tag-scan fallback so a track without a pre-resolved replay_gain_db still gets scanned
        let replay_gain = resolve_replay_gain(replay_gain_db, &mut format);

        match &head.channel_mapping {
            Some(table) => tracing::info!(
                "[AUDIO] Opus track: {}Hz decode, {}ch multistream (family 1, {} streams, {} coupled, \
                 pre_skip={}, device {}ch) — {}",
                OPUS_DECODE_RATE,
                head.channels,
                table.stream_count,
                table.coupled_count,
                head.pre_skip,
                device_channels,
                path
            ),
            None => tracing::info!(
                "[AUDIO] Opus track: {}Hz decode, {}ch (pre_skip={}, device {}ch) — {}",
                OPUS_DECODE_RATE,
                head.channels,
                head.pre_skip,
                device_channels,
                path
            ),
        }

        let output_gain = head.output_gain_linear();

        Ok(Self {
            format: Some(format),
            decoder,
            channel_mapping: head.channel_mapping,
            track_id,
            time_base,
            first_ts: None,
            at: 0,
            pre_skip: head.pre_skip,
            play_from: head.pre_skip as i64,
            output_gain,
            sample_buf: Vec::new(),
            sample_pos: 0,
            channels: NonZero::new(head.channels as u16).unwrap_or(device_channels),
            sample_rate: NonZero::new(OPUS_DECODE_RATE).expect("48000 is nonzero"),
            duration,
            replay_gain,
            replay_gain_enabled,
            done: false,
            seek_rx,
            volume,
            frame_count: 0,
            repeat_one_rx,
            repeat_one: false,
            event_tx,
            generation,
            seek_flushed: false,
            broken_off: None,
        })
    }

    pub fn seek(&mut self, pos: Duration) {
        self.jump(pos);
    }

    /// jumps to `pos` and says where that is: there, or at the song's end
    fn jump(&mut self, pos: Duration) -> Duration {
        self.seek_flushed = true;
        self.sample_buf.clear();
        self.sample_pos = 0;
        self.done = false;
        match AnyOpusDecoder::new(
            OPUS_DECODE_RATE as i32,
            self.channels.get() as u8,
            self.channel_mapping.as_ref(),
        ) {
            Ok(d) => self.decoder = d,
            Err(e) => {
                tracing::error!("[AUDIO] opus decoder rebuild after seek failed: {}", e);
                self.done = true;
                return pos;
            }
        }
        let rate = OPUS_DECODE_RATE as f64;
        self.play_from = (pos.as_secs_f64() * rate).round() as i64 + self.pre_skip as i64;
        let land_by = (self.play_from - SEEK_ROOM).max(0);
        if !self.land(land_by) && self.at > land_by {
            self.read_anew();
        }
        if self.refill() {
            return pos;
        }
        pos.min(Duration::from_secs_f64((self.at - self.pre_skip as i64).max(0) as f64 / rate))
    }

    /// has the reader go on from a packet at or before `land_by`
    /// it may land a cluster too late, and then is asked for an earlier place
    /// false when that place is too near the start to be sure of, or not found: reading on from the start finds it
    fn land(&mut self, land_by: i64) -> bool {
        let ticks = |frames: i64| {
            (frames as i128 * self.time_base.denom.get() as i128
                / (OPUS_DECODE_RATE as i128 * self.time_base.numer.get() as i128)) as i64
        };
        let (land_by, step) = (ticks(land_by), ticks(5 * OPUS_DECODE_RATE as i64));
        // the reader gives the first packet that begins at or after the place asked for, as WebM says no lengths
        let mut back = ticks(LONGEST_PACKET) + 1;
        if land_by <= SURE_TICKS {
            return false;
        }
        if self.first_ts.is_none() && self.next_packet().is_none() {
            return false;
        }
        let (Some(first_ts), Some(format)) = (self.first_ts, self.format.as_mut()) else { return false };
        while land_by - back > SURE_TICKS {
            let to = SeekTo::Timestamp {
                ts: Timestamp::new(first_ts + land_by - back),
                track_id: self.track_id,
            };
            match format.seek(SeekMode::Accurate, to) {
                Ok(landed) if (SURE_TICKS..=land_by).contains(&(landed.actual_ts.get() - first_ts)) => return true,
                // it keeps what it found, and would find that again wherever it goes next
                Ok(_) => drop(format.next_packet()),
                Err(e) => tracing::debug!("[AUDIO] opus seek: {}", e),
            }
            // wherever that left the reader, it is not where `at` says
            self.at = i64::MAX;
            back = (back * 2).max(step);
        }
        false
    }

    /// opens the container again
    /// symphonia's WebM reader finds nothing anymore, its start included, once it has come to its end
    fn read_anew(&mut self) {
        let Some(format) = self.format.take() else { return };
        let mut mss = format.into_inner();
        match mss.seek(SeekFrom::Start(0)) {
            Ok(_) => self.format = probe_opus("a jump", mss, &Hint::new()).ok(),
            Err(e) => tracing::warn!("[AUDIO] opus reopen error: {}", e),
        }
        self.at = 0;
    }

    /// the song's next packet, with `at` set to where it begins
    fn next_packet(&mut self) -> Option<Packet> {
        loop {
            let format = self.format.as_mut()?;
            let packet = match format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return None,
                Err(SymphoniaError::IoError(e)) => {
                    if e.kind() != std::io::ErrorKind::UnexpectedEof {
                        self.broken_off = Some(format!("Stream I/O error: {e}"));
                    }
                    return None;
                }
                Err(SymphoniaError::ResetRequired) => {
                    // mirrors symphonia.rs's refill():
                    // a new internal decoder state (e.g. a chained Ogg stream) 
                    // doesn't end the track, it just means the next packet needs a fresh decoder
                    // rebuild with the same params and keep pulling packets instead of surfacing this as track-end
                    match AnyOpusDecoder::new(
                        OPUS_DECODE_RATE as i32,
                        self.channels.get() as u8,
                        self.channel_mapping.as_ref(),
                    ) {
                        Ok(d) => {
                            self.decoder = d;
                            continue;
                        }
                        Err(e) => {
                            tracing::error!("[AUDIO] opus decoder rebuild after ResetRequired failed: {}", e);
                            return None;
                        }
                    }
                }
                Err(_) => return None,
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let ts = packet.pts.get();
            let ticks = ts - *self.first_ts.get_or_insert(ts);
            self.at = (ticks as i128 * OPUS_DECODE_RATE as i128 * self.time_base.numer.get() as i128
                / self.time_base.denom.get() as i128) as i64;
            return Some(packet);
        }
    }

    fn refill(&mut self) -> bool {
        loop {
            let Some(packet) = self.next_packet() else { return false };
            if self.at + SEEK_ROOM < self.play_from {
                continue;
            }

            let packet_data: &[u8] = packet.data.as_ref();

            // frame-size upper bound per RFC 6716: at 48khz a single opus frame is at most 120ms => 5760 samples/channel
            // packets can carry up to 3 frames (VBR code 3),
            // so size generously and let opus-rs report the real per-channel decoded length
            //
            // frame_size here is the capacity in samples per channel
            // opus-rs's decode() will decode into 'output, not a total sample count 
            // 'output' itself must be sized frame_size * channels since it's interleaved
            let ch = self.channels.get() as usize;
            let frame_size = 5760 * 3;
            self.sample_buf.resize(frame_size * ch, 0.0);

            match self.decoder.decode(packet_data, frame_size, &mut self.sample_buf) {
                Ok(frames_decoded) => {
                    self.sample_buf.truncate(frames_decoded * ch);

                    let skip_frames = (self.play_from - self.at).clamp(0, frames_decoded as i64) as usize;
                    self.sample_buf.drain(0..skip_frames * ch);
                    self.at += frames_decoded as i64;

                    self.sample_pos = 0;
                    if self.sample_buf.is_empty() {
                        // entire packet was pre-skip => keep pulling packets
                        continue;
                    }
                    // from here on all is played, as timestamps rounded to a millisecond could drop a little more
                    self.play_from = 0;
                    self.broken_off = None;
                    return true;
                }
                Err(e) => {
                    tracing::debug!("[AUDIO] opus decode error, skipping packet: {}", e);
                    continue;
                }
            }
        }
    }
}

impl Iterator for OpusSource {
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
                let secs = self.jump(pos).as_secs_f64();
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
            if self.sample_pos < self.sample_buf.len() {
                let s = self.sample_buf[self.sample_pos];
                self.sample_pos += 1;
                let s = s * self.output_gain;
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
            if !self.refill() {
                if let Some(message) = self.broken_off.take() {
                    self.done = true;
                    // one broken off in a jump goes on from where the jump was going
                    let at = if self.play_from > 0 { self.play_from } else { self.at };
                    let place = (at - self.pre_skip as i64) as f64 / OPUS_DECODE_RATE as f64;
                    tell_failure(&self.event_tx, &self.seek_rx, self.generation, (place > 0.0).then_some(place), message);
                    return None;
                }
                if self.repeat_one && self.format.is_some() {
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

impl Source for OpusSource {
    fn current_span_len(&self) -> Option<usize> {
        Some(self.sample_buf.len().saturating_sub(self.sample_pos).max(1))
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
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::OnceLock;

    use opus_rs::{Application, OpusEncoder};

    const SECONDS: usize = 60;
    const PRE_SKIP: usize = 312;
    const CHUNK: usize = 960; // 20 ms

    fn tone(second: usize) -> f32 {
        300.0 + 100.0 * second as f32
    }

    /// a minute of Opus whose tone goes up each second, so that it tells its own time
    fn packets() -> &'static [Vec<u8>] {
        static PACKETS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
        PACKETS.get_or_init(|| {
            let mut encoder = OpusEncoder::new(48_000, 1, Application::Audio).unwrap();
            encoder.bitrate_bps = 128_000;
            let mut phase = 0.0f32;
            let mut out = vec![0u8; 4000];
            (0..SECONDS * 50)
                .map(|packet| {
                    let samples: Vec<f32> = (0..CHUNK)
                        .map(|i| {
                            let at = (packet * CHUNK + i).saturating_sub(PRE_SKIP);
                            phase = (phase + tone(at / 48_000) / 48_000.0).fract();
                            0.5 * (phase * std::f32::consts::TAU).sin()
                        })
                        .collect();
                    let n = encoder.encode(&samples, CHUNK, &mut out).unwrap();
                    out[..n].to_vec()
                })
                .collect()
        })
    }

    fn element(id: u32, data: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = id.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
        out.extend((1u64 << 56 | data.len() as u64).to_be_bytes());
        out.extend(data);
        out
    }

    fn number(id: u32, value: u64) -> Vec<u8> {
        element(id, &value.to_be_bytes())
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Index {
        /// at the end and down to the block, as ffmpeg writes it
        Blocks,
        /// at the front and only to the cluster, as YouTube's files have it
        Clusters,
        None,
    }

    /// `starts` are the seconds at which a cluster begins
    fn webm(starts: &[usize], index: Index) -> Vec<u8> {
        let mut head = b"OpusHead\x01\x01".to_vec();
        head.extend((PRE_SKIP as u16).to_le_bytes());
        head.extend(48_000u32.to_le_bytes());
        head.extend([0, 0, 0]);
        let info = element(
            0x1549A966,
            &[
                number(0x2AD7B1, 1_000_000),
                element(0x4D80, b"test"),
                element(0x5741, b"test"),
                element(0x4489, &(SECONDS as f64 * 1000.0).to_be_bytes()),
            ]
            .concat(),
        );
        let track = [
            number(0xD7, 1),
            number(0x73C5, 1),
            number(0x83, 2),
            element(0x86, b"A_OPUS"),
            number(0x56AA, 6_500_000),
            element(0xE1, &[element(0xB5, &48_000f64.to_be_bytes()), number(0x9F, 1)].concat()),
            element(0x63A2, &head),
        ];
        let front = [info, element(0x1654AE6B, &element(0xAE, &track.concat()))].concat();
        let clusters: Vec<Vec<u8>> = starts
            .iter()
            .enumerate()
            .map(|(i, start)| {
                let end = starts.get(i + 1).copied().unwrap_or(SECONDS);
                let mut data = number(0xE7, *start as u64 * 1000);
                for (n, packet) in packets()[start * 50..end * 50].iter().enumerate() {
                    let mut block = vec![0x81];
                    block.extend((n as i16 * 20).to_be_bytes());
                    block.push(0x80);
                    block.extend(packet);
                    data.extend(element(0xA3, &block));
                }
                element(0x1F43B675, &data)
            })
            .collect();
        let cues = |mut at: usize| {
            let mut points = Vec::new();
            for (start, cluster) in starts.iter().zip(&clusters) {
                let mut place = [number(0xF7, 1), number(0xF1, at as u64)].concat();
                if index == Index::Blocks {
                    place.extend(number(0xF0, 17)); // past the cluster's own time
                }
                points.extend(element(
                    0xBB,
                    &[number(0xB3, *start as u64 * 1000), element(0xB7, &place)].concat(),
                ));
                at += cluster.len();
            }
            element(0x1C53BB6B, &points)
        };
        let seek_head = |at: usize| {
            element(
                0x114D9B74,
                &element(0x4DBB, &[element(0x53AB, &0x1C53BB6Bu32.to_be_bytes()), number(0x53AC, at as u64)].concat()),
            )
        };
        let body = clusters.concat();
        let segment = match index {
            Index::Blocks => {
                let begin = seek_head(0).len() + front.len();
                [seek_head(begin + body.len()), front, body, cues(begin)].concat()
            }
            Index::Clusters => {
                let begin = front.len() + cues(0).len();
                [front, cues(begin), body].concat()
            }
            Index::None => [front, body].concat(),
        };
        let ebml = [number(0x4286, 1), number(0x42F7, 1), number(0x42F2, 4), number(0x42F3, 8), element(0x4282, b"webm"), number(0x4287, 4), number(0x4285, 2)];
        [element(0x1A45DFA3, &ebml.concat()), element(0x18538067, &segment)].concat()
    }

    /// the same packets in Ogg, a page to each second
    fn ogg() -> Vec<u8> {
        fn page(out: &mut Vec<u8>, number: u32, granule: u64, packets: &[Vec<u8>], last: bool) {
            let mut page = b"OggS\0".to_vec();
            page.push(if number == 0 { 2 } else if last { 4 } else { 0 });
            page.extend(granule.to_le_bytes());
            page.extend(7u32.to_le_bytes());
            page.extend(number.to_le_bytes());
            page.extend(0u32.to_le_bytes());
            let lacing: Vec<u8> = packets
                .iter()
                .flat_map(|p| std::iter::repeat_n(255, p.len() / 255).chain([(p.len() % 255) as u8]))
                .collect();
            page.push(lacing.len() as u8);
            page.extend(lacing);
            page.extend(packets.concat());
            let crc = page.iter().fold(0u32, |crc, byte| {
                (0..8).fold(crc ^ (*byte as u32) << 24, |c, _| c << 1 ^ if c >> 31 == 1 { 0x04C1_1DB7 } else { 0 })
            });
            page[22..26].copy_from_slice(&crc.to_le_bytes());
            out.extend(page);
        }
        let mut head = b"OpusHead\x01\x01".to_vec();
        head.extend((PRE_SKIP as u16).to_le_bytes());
        head.extend(48_000u32.to_le_bytes());
        head.extend([0, 0, 0]);
        let mut out = Vec::new();
        page(&mut out, 0, 0, &[head], false);
        page(&mut out, 1, 0, &[b"OpusTags\0\0\0\0\0\0\0\0".to_vec()], false);
        for (second, packets) in packets().chunks(50).enumerate() {
            let granule = (second as u64 + 1) * 48_000;
            page(&mut out, second as u32 + 2, granule, packets, second + 1 == SECONDS);
        }
        out
    }

    struct Playing {
        source: OpusSource,
        seek: Sender<Duration>,
        events: Receiver<AudioEvent>,
    }

    fn open(path: &str) -> Playing {
        let (seek, seek_rx) = crossbeam::channel::unbounded();
        let (_, repeat_one_rx) = crossbeam::channel::unbounded();
        let (event_tx, events) = crossbeam::channel::unbounded();
        let source = OpusSource::open(
            path,
            None,
            seek_rx,
            repeat_one_rx,
            event_tx,
            1,
            Arc::new(AtomicU32::new(1.0f32.to_bits())),
            Arc::new(AtomicBool::new(false)),
            NonZero::new(2).unwrap(),
        )
        .unwrap();
        Playing { source, seek, events }
    }

    impl Playing {
        /// jumps as the engine does: the place told, and a tenth of a second of what is heard there
        fn jump(&mut self, to: f64) -> (f64, Vec<f32>) {
            while self.events.try_recv().is_ok() {}
            // a song that came to its end listens again
            self.source.done = false;
            self.source.frame_count = 0;
            self.seek.send(Duration::from_secs_f64(to)).unwrap();
            loop {
                let first = self.source.next();
                let told = self.events.try_iter().find_map(|event| match event {
                    AudioEvent::StateChanged { position, .. } => Some(position),
                    _ => None,
                });
                if let Some(told) = told {
                    return (told, first.into_iter().chain(self.source.by_ref().take(4799)).collect());
                }
                assert!(first.is_some(), "the song ended before the jump to {to}");
            }
        }

        fn lands(&mut self, to: f64) {
            let (told, heard) = self.jump(to);
            assert!((told - to).abs() < 0.001, "asked for {to}, told {told}");
            let at = (to * 48_000.0).round() as usize;
            let there = &played_through()[at..(at + 4800).min(played_through().len())];
            assert_eq!(heard.len(), there.len(), "how much is heard at {to}");
            let off = heard.iter().zip(there).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(off < 0.02, "asked for {to}, heard second {} ({off} off)", second_of(&heard));
        }
    }

    /// which second the tone belongs to
    fn second_of(samples: &[f32]) -> f32 {
        let rising: Vec<usize> = (1..samples.len()).filter(|i| samples[i - 1] < 0.0 && samples[*i] >= 0.0).collect();
        let (Some(first), Some(last)) = (rising.first(), rising.last()) else { return -1.0 };
        ((rising.len() - 1) as f32 * 48_000.0 / (last - first).max(1) as f32 - 300.0) / 100.0
    }

    fn saved(name: &str, data: Vec<u8>) -> String {
        let path = std::env::temp_dir().join(format!("airwyrm-opus-{}-{name}", std::process::id()));
        std::fs::write(&path, data).unwrap();
        path.to_string_lossy().into_owned()
    }

    /// the whole song from its start, without a jump
    fn played_through() -> &'static [f32] {
        static WHOLE: OnceLock<Vec<f32>> = OnceLock::new();
        WHOLE.get_or_init(|| {
            let path = saved("whole.webm", webm(&[0, 5, 35], Index::Blocks));
            let whole = open(&path).source.collect();
            let _ = std::fs::remove_file(path);
            whole
        })
    }

    const FIVES: [usize; 12] = [0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55];
    const LONG: [usize; 3] = [0, 5, 35];
    const PLACES: [f64; 13] = [12.0, 12.0, 0.0, 0.05, 4.99, 5.0, 17.3, 34.2, 33.01, 47.7, 55.1, 59.5, 3.0];

    #[test]
    fn a_song_played_through_tells_its_seconds() {
        assert_eq!(played_through().len(), SECONDS * 48_000 - PRE_SKIP);
        for second in 0..SECONDS {
            let heard = second_of(&played_through()[second * 48_000 + 24_000..][..9600]);
            assert!((heard - second as f32).abs() < 0.2, "second {second} sounds like {heard}");
        }
    }

    #[test]
    fn a_jump_lands_on_the_very_place() {
        let files = [
            ("fives.webm", webm(&FIVES, Index::Blocks)),
            ("long.webm", webm(&LONG, Index::Blocks)),
            ("fives-clusters.webm", webm(&FIVES, Index::Clusters)),
            ("long-clusters.webm", webm(&LONG, Index::Clusters)),
            ("none.webm", webm(&FIVES, Index::None)),
            ("song.opus", ogg()),
        ];
        for (name, data) in files {
            let path = saved(name, data);
            for place in PLACES {
                open(&path).lands(place);
            }
            let mut song = open(&path);
            for place in PLACES {
                song.lands(place);
            }
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn a_jump_past_the_end_ends_the_song_and_one_back_plays_again() {
        for (name, data) in [("end.webm", webm(&FIVES, Index::Blocks)), ("end.opus", ogg())] {
            let path = saved(name, data);
            let mut song = open(&path);
            let (told, heard) = song.jump(75.0);
            assert!(heard.is_empty());
            assert!((told - 60.0).abs() < 0.03, "told {told}");
            song.lands(12.0);
            song.lands(58.0);
            assert!(song.source.by_ref().count() > 0);
            song.lands(57.0);
            let _ = std::fs::remove_file(path);
        }
    }

    /// serves `data` in ranges; what lies from `stop` on never comes
    fn serve(data: Vec<u8>, stop: usize) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/song", listener.local_addr().unwrap());
        let data = Arc::new(data);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, data) = (stream.unwrap(), Arc::clone(&data));
                std::thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut byte = [0];
                    while !request.ends_with(b"\r\n\r\n") {
                        if stream.read(&mut byte).unwrap_or(0) == 0 {
                            return;
                        }
                        request.push(byte[0]);
                    }
                    let request = String::from_utf8_lossy(&request).to_lowercase();
                    let range = request.split("bytes=").nth(1).and_then(|r| r.lines().next()).unwrap_or("0-");
                    let (from, to) = range.split_once('-').unwrap();
                    let from: usize = from.parse().unwrap();
                    let to = to.parse().map_or(data.len(), |to: usize| to + 1);
                    let status = if request.contains("bytes=") { "206 Partial Content" } else { "200 OK" };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\n\
                         Accept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        to - from,
                        to - 1,
                        data.len()
                    );
                    let _ = stream.write_all(&data[from..to.min(stop).max(from)]);
                    if stop < to {
                        std::thread::sleep(Duration::from_secs(60));
                    }
                });
            }
        });
        url
    }

    #[test]
    fn a_jump_in_a_stream_lands_on_the_very_place() {
        for (starts, index) in [(&FIVES[..], Index::Blocks), (&LONG[..], Index::Blocks), (&FIVES[..], Index::Clusters)] {
            let url = serve(webm(starts, index), usize::MAX);
            for place in [12.0, 47.7, 59.5] {
                open(&url).lands(place);
            }
            let mut song = open(&url);
            for place in PLACES {
                song.lands(place);
            }
        }
    }

    #[test]
    fn a_jump_near_the_start_of_a_stream_does_not_wait_for_the_rest() {
        let data = webm(&FIVES, Index::Clusters);
        let half = data.len() / 2;
        let url = serve(data, half);
        played_through();
        let (done, landed) = crossbeam::channel::bounded(1);
        std::thread::spawn(move || {
            let mut song = open(&url);
            song.lands(12.0);
            song.lands(3.0);
            let _ = done.send(());
        });
        landed.recv_timeout(Duration::from_secs(20)).expect("it waited, or landed elsewhere");
    }
}
