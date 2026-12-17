//! Indexed AAC/fMP4 playback using the existing Symphonia demuxer.
//! Probe incrementally, then enable cached random access without a fake length.
use super::seek_cache::DiskReplay;
use crate::queue::MediaInput;
use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use symphonia::core::{
    audio::{SampleBuffer, SignalSpec},
    codecs::{Decoder, DecoderOptions},
    errors::Error,
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
    io::{MediaSourceStream, MediaSourceStreamOptions},
    meta::MetadataOptions,
    probe::Hint,
    units::{Time, TimeBase},
};

// The transport already supports exact seeks and owns the verified block.
struct RangeProbe {
    input: Box<dyn MediaInput>,
    len: u64,
    ready: Arc<AtomicBool>,
}
impl io::Read for RangeProbe {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        self.input.read(dst)
    }
}
impl io::Seek for RangeProbe {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.input.seek(pos)
    }
}
impl symphonia::core::io::MediaSource for RangeProbe {
    fn is_seekable(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

enum AudioDecoder {
    Native(Box<dyn Decoder>),
    Opus {
        decoder: Box<opus_decoder::OpusDecoder>,
        pcm: Vec<f32>,
        skip: usize,
        gain: f32,
    },
}

pub(super) struct IndexedAudio {
    format: Box<dyn FormatReader>,
    decoder: AudioDecoder,
    track: u32,
    time_base: TimeBase,
    buffer: SampleBuffer<f32>,
    spec: SignalSpec,
    offset: usize,
    duration: Option<Duration>,
    failure: Option<super::PlaybackFault>,
}

impl IndexedAudio {
    pub(super) fn ranged(input: Box<dyn MediaInput>, len: u64) -> crate::Result<Self> {
        Self::container(input, len, false)
    }
    pub(super) fn container(
        input: Box<dyn MediaInput>,
        len: u64,
        webm: bool,
    ) -> crate::Result<Self> {
        let ready = Arc::new(AtomicBool::new(webm));
        let reader = RangeProbe {
            input,
            len,
            ready: ready.clone(),
        };
        Self::probe(Box::new(reader), ready)
    }

    pub(super) fn new(input: Box<dyn MediaInput>) -> crate::Result<Self> {
        let replay = DiskReplay::new(input)?;
        let ready = replay.index_switch();
        Self::probe(Box::new(replay), ready)
    }

    fn probe(
        reader: Box<dyn symphonia::core::io::MediaSource>,
        ready: Arc<AtomicBool>,
    ) -> crate::Result<Self> {
        let stream = MediaSourceStream::new(reader, MediaSourceStreamOptions::default());
        let mut hint = Hint::new();
        hint.with_extension(if ready.load(Ordering::Acquire) {
            "webm"
        } else {
            "m4a"
        });
        let format = symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )?
            .format;
        let track = format.default_track().ok_or("missing audio track")?;
        let id = track.id;
        let params = &track.codec_params;
        let time_base = params.time_base.ok_or("missing audio time base")?;
        let duration = params.n_frames.filter(|n| *n > 0).map(|n| {
            let t = time_base.calc_time(n);
            Duration::from_secs_f64(t.seconds as f64 + t.frac)
        });
        use symphonia::core::audio::Channels;
        let mut spec = SignalSpec::new(44100, Channels::FRONT_LEFT);
        let decoder = if params.codec == symphonia::core::codecs::CODEC_TYPE_OPUS {
            let head = params
                .extra_data
                .as_deref()
                .filter(|h| h.len() >= 19 && h.starts_with(b"OpusHead") && h[8] == 1 && h[18] == 0)
                .ok_or("unsupported Opus mapping")?;
            let channels = usize::from(head[9]);
            spec = SignalSpec::new(
                48000,
                match channels {
                    1 => Channels::FRONT_LEFT,
                    2 => Channels::FRONT_LEFT | Channels::FRONT_RIGHT,
                    _ => return Err("unsupported Opus layout".into()),
                },
            );
            let skip = usize::from(u16::from_le_bytes([head[10], head[11]])) * channels;
            let gain = 10f32.powf(f32::from(i16::from_le_bytes([head[16], head[17]])) / 5120.);
            let decoder = opus_decoder::OpusDecoder::new(48000, channels)
                .map_err(|_| "invalid Opus configuration")?;
            AudioDecoder::Opus {
                decoder: Box::new(decoder),
                pcm: Vec::with_capacity(5760 * channels),
                skip,
                gain,
            }
        } else {
            AudioDecoder::Native(
                symphonia::default::get_codecs().make(params, &DecoderOptions::default())?,
            )
        };
        // Symphonia 0.5.5 probes non-seekable MP4 progressively. Its packet
        // reader subsequently consults MediaSource::is_seekable on each seek.
        ready.store(true, Ordering::Release);
        let mut audio = Self {
            format,
            decoder,
            track: id,
            time_base,
            buffer: SampleBuffer::new(0, spec),
            spec,
            offset: 0,
            duration,
            failure: None,
        };
        if !audio.packet()? {
            return Err("empty audio stream".into());
        }
        Ok(audio)
    }

    fn samples(&self) -> &[f32] {
        match &self.decoder {
            AudioDecoder::Native(_) => self.buffer.samples(),
            AudioDecoder::Opus { pcm, .. } => pcm,
        }
    }

    fn packet(&mut self) -> crate::Result<bool> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {
                    return Ok(false);
                }
                Err(error) => return Err(error.into()),
            };
            if packet.track_id() != self.track {
                continue;
            }
            match &mut self.decoder {
                AudioDecoder::Native(decoder) => {
                    let decoded = decoder.decode(&packet)?;
                    let spec = *decoded.spec();
                    if self.buffer.capacity() < decoded.capacity() * spec.channels.count()
                        || spec != self.spec
                    {
                        self.buffer = SampleBuffer::new(decoded.capacity() as u64, spec);
                        self.spec = spec;
                    }
                    self.buffer.copy_interleaved_ref(decoded);
                }
                AudioDecoder::Opus {
                    decoder,
                    pcm,
                    skip,
                    gain,
                } => {
                    let channels = self.spec.channels.count();
                    if packet.buf().is_empty() {
                        return Err("empty Opus packet".into());
                    }
                    pcm.resize(5760 * channels, 0.);
                    let frames = decoder
                        .decode_float(packet.buf(), pcm, false)
                        .map_err(|_| "invalid Opus packet")?;
                    pcm.truncate(frames * channels);
                    let discard = (*skip).min(pcm.len());
                    *skip -= discard;
                    pcm.drain(..discard);
                    if *gain != 1. {
                        for x in pcm.iter_mut() {
                            *x *= *gain;
                        }
                    }
                }
            }
            self.offset = 0;
            if !self.samples().is_empty() {
                return Ok(true);
            }
        }
    }

    pub(super) fn rate(&self) -> u32 {
        self.spec.rate
    }

    pub(super) fn channels(&self) -> u16 {
        self.spec.channels.count() as u16
    }

    pub(super) fn duration(&self) -> Option<Duration> {
        self.duration
    }

    // Check every audio packet in a staged download with the playback decoder.
    // Keep only its reusable PCM block and yield to cancellation each packet.
    #[cfg(studio_frontend)]
    pub(super) fn scan_duration(&mut self, cancel: &super::Cancel) -> crate::Result<f64> {
        let mut seconds = 0.0;
        loop {
            cancel.check()?;
            seconds +=
                self.samples().len() as f64 / (f64::from(self.channels()) * f64::from(self.rate()));
            if !self.packet()? {
                return Ok(seconds);
            }
        }
    }

    pub(super) fn take_failure(&mut self) -> Option<super::PlaybackFault> {
        self.failure.take()
    }

    pub(super) fn seek(&mut self, ms: u64) -> crate::Result<u64> {
        let time = Time::new(ms / 1000, (ms % 1000) as f64 / 1000.0);
        let found = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time,
                track_id: Some(self.track),
            },
        )?;
        match &mut self.decoder {
            AudioDecoder::Native(decoder) => decoder.reset(),
            AudioDecoder::Opus { decoder, skip, .. } => {
                decoder.reset();
                *skip = 0;
            }
        }
        self.offset = self.samples().len();
        self.failure = None;
        if !self.packet()? {
            return Err("seek target contains no audio".into());
        }
        let actual = self.time_base.calc_time(found.actual_ts);
        let actual_secs = actual.seconds as f64 + actual.frac;
        let requested_secs = ms as f64 / 1000.0;
        let skip = ((requested_secs - actual_secs).max(0.0) * f64::from(self.rate())) as usize;
        let channels = usize::from(self.channels());
        let mut frames = 0;
        while frames < skip {
            let consumed = (skip - frames).min(self.samples().len() / channels);
            self.offset = consumed * channels;
            frames += consumed;
            if frames < skip && !self.packet()? {
                return Err("seek past end of media".into());
            }
        }
        Ok(((actual_secs + frames as f64 / f64::from(self.rate())) * 1000.0).round() as u64)
    }
}

impl Iterator for IndexedAudio {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.offset >= self.samples().len() {
            match self.packet() {
                Ok(true) => {}
                Ok(false) => return None,
                Err(error) => {
                    self.failure = Some(super::PlaybackFault::Decode(error));
                    return None;
                }
            }
        }
        let sample = self.samples()[self.offset];
        self.offset += 1;
        Some(sample)
    }
}
