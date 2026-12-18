//! Indexed AAC/fMP4 playback using the existing Symphonia demuxer.
//! Probe incrementally, then enable cached random access without a fake length.
use super::{seek_cache::SharedInput, segment_index::Index};
use crate::queue::MediaInput;
use std::io;
use std::io::{Read, Seek};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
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
    padding: Option<veloce::transport::Padding>,
}
impl io::Read for RangeProbe {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let n = self.input.read(dst)?;
        if let Some(p) = &mut self.padding {
            p.observe(&dst[..n]);
        }
        Ok(n)
    }
}
impl io::Seek for RangeProbe {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        let at = self.input.seek(pos)?;
        if let Some(p) = &mut self.padding {
            p.seek(at);
        }
        Ok(at)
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
        decoder: Box<opus::Decoder>,
        pcm: Vec<f32>,
        skip: usize,
        gain: f32,
    },
}

enum Access {
    Sequential,
    Deferred {
        input: SharedInput,
        len: u64,
        range: (u64, u64),
    },
    Webm {
        input: SharedInput,
        len: u64,
    },
    Dash {
        input: SharedInput,
        index: Index,
        base: usize,
        seconds: f64,
    },
}

pub(super) struct IndexedAudio {
    access: Access,
    format: Box<dyn FormatReader>,
    decoder: AudioDecoder,
    track: u32,
    time_base: TimeBase,
    buffer: SampleBuffer<f32>,
    spec: SignalSpec,
    remaining: Option<u64>,
    offset: usize,
    duration: Option<Duration>,
    padding: Arc<AtomicU64>,
    failure: Option<super::PlaybackFault>,
}

impl IndexedAudio {
    pub(super) fn container(
        input: Box<dyn MediaInput>,
        len: u64,
        webm: bool,
    ) -> crate::Result<Self> {
        Self::with_index(input, len, webm, None)
    }
    pub(super) fn with_index(
        input: Box<dyn MediaInput>,
        len: u64,
        webm: bool,
        range: Option<(u64, u64)>,
    ) -> crate::Result<Self> {
        let mut shared = SharedInput::new(input);
        let mut fragmented = false;
        let access = if webm {
            Access::Webm {
                input: shared.clone(),
                len,
            }
        } else {
            // One read from the already verified prefix. Never fill the
            // buffer by fetching another block during startup.
            let mut head = vec![0; 16 * 1024];
            let n = shared.read(&mut head)?;
            fragmented = head[..n].windows(4).any(|w| w == b"mvex");
            shared.rewind()?;
            if let Some(index) = Index::parse(&head[..n], len) {
                veloce::startup::mark("sidx_ready");
                Access::Dash {
                    input: shared.clone(),
                    index,
                    base: 0,
                    seconds: 0.,
                }
            } else {
                if fragmented {
                    veloce::startup::mark("sidx_unavailable_in_prefix");
                }
                if let Some(range) = range.filter(|&(_, end)| end <= len && end > n as u64) {
                    Access::Deferred {
                        input: shared.clone(),
                        len,
                        range,
                    }
                } else {
                    Access::Sequential
                }
            }
        };
        let seekable = !fragmented && matches!(access, Access::Sequential);
        let padding = Arc::new(AtomicU64::new(0));
        let format = Self::range_format(Box::new(shared), len, webm, seekable, &padding)?;
        Self::probe(format, access, padding)
    }

    fn range_format(
        input: Box<dyn MediaInput>,
        len: u64,
        webm: bool,
        seekable: bool,
        padding: &Arc<AtomicU64>,
    ) -> crate::Result<Box<dyn FormatReader>> {
        let ready = Arc::new(AtomicBool::new(seekable));
        let reader = RangeProbe {
            input,
            len,
            ready: ready.clone(),
            padding: webm.then(|| veloce::transport::Padding::new(padding.clone())),
        };
        let format = Self::format(Box::new(reader), webm)?;
        ready.store(true, Ordering::Release);
        Ok(format)
    }

    fn format(
        reader: Box<dyn symphonia::core::io::MediaSource>,
        webm: bool,
    ) -> crate::Result<Box<dyn FormatReader>> {
        let stream = MediaSourceStream::new(reader, MediaSourceStreamOptions::default());
        let mut hint = Hint::new();
        hint.with_extension(if webm { "webm" } else { "m4a" });
        Ok(symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )?
            .format)
    }

    fn probe(
        format: Box<dyn FormatReader>,
        access: Access,
        padding: Arc<AtomicU64>,
    ) -> crate::Result<Self> {
        let track = format.default_track().ok_or("missing audio track")?;
        let id = track.id;
        let params = &track.codec_params;
        let time_base = params.time_base.ok_or("missing audio time base")?;
        let mut duration = params.n_frames.filter(|n| *n > 0).map(|n| {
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
            let decoder = opus::Decoder::new(
                48000,
                if channels == 1 {
                    opus::Channels::Mono
                } else {
                    opus::Channels::Stereo
                },
            )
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
        let mut trim = 0.;
        if let Access::Dash { index, .. } = &access {
            let seconds = index.duration();
            if seconds.is_finite() && seconds > 0. && seconds < 31_536_000. {
                duration = Some(Duration::from_secs_f64(seconds));
            }
            trim = index.trim();
        }
        let mut audio = Self {
            access,
            format,
            decoder,
            track: id,
            time_base,
            buffer: SampleBuffer::new(0, spec),
            spec,
            remaining: None,
            offset: 0,
            duration,
            padding,
            failure: None,
        };
        if !audio.packet()? {
            return Err("empty audio stream".into());
        }
        let mut discard = (trim * f64::from(audio.rate())).round() as usize;
        while discard > 0 {
            let n = discard.min(audio.samples().len() / usize::from(audio.channels()));
            audio.offset = n * usize::from(audio.channels());
            discard -= n;
            if audio.offset == audio.samples().len() && !audio.packet()? {
                return Err("edit exceeds stream".into());
            }
        }
        audio.limit_edit(0.);
        Ok(audio)
    }
    fn limit_edit(&mut self, position: f64) {
        if let Access::Dash { index, .. } = &self.access {
            self.remaining = index.presentation().map(|end| {
                ((end - position).max(0.) * f64::from(self.rate())).round() as u64
                    * u64::from(self.channels())
            });
        }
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
                    let code = self.padding.load(Ordering::Acquire);
                    let tail = if code >> 24 == packet.ts()
                        && (code >> 16) & 255 == u64::from(self.track)
                    {
                        (code & 65535) as usize
                    } else {
                        packet.trim_end() as usize
                    };
                    if tail > frames {
                        return Err("invalid Opus end padding".into());
                    }
                    if tail > 0 {
                        veloce::startup::measure("opus_end_padding", tail as u64);
                    }
                    pcm.truncate((frames - tail) * channels);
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

    pub(super) fn prediction(&self, ms: u64) -> Option<u64> {
        match &self.access {
            Access::Dash { index, .. } => Some(index.offset(index.anchor(ms.saturating_sub(25)))),
            _ => None,
        }
    }

    pub(super) fn new_fragment(&self, ms: u64) -> Option<(u64, u64)> {
        if let Access::Dash { index, base, .. } = &self.access {
            let anchor = index.anchor(ms.saturating_sub(self.preroll()));
            return (anchor != *base).then(|| (index.offset(anchor), index.seek_span(anchor, ms)));
        }
        None
    }

    fn prepare_seek(&mut self, ms: u64) -> crate::Result<f64> {
        match &mut self.access {
            Access::Sequential => Ok(0.),
            Access::Deferred { input, len, range } => {
                let pos = input.stream_position()?;
                if range.1 > 256 * 1024 {
                    return Err("index range exceeds budget".into());
                }
                let mut buf = vec![0; range.1 as usize];
                input.rewind()?;
                let result = input.read_exact(&mut buf);
                input.seek(io::SeekFrom::Start(pos))?;
                result?;
                let start = range.0 as usize;
                if buf.get(start + 4..start + 8) != Some(b"sidx") {
                    return Err("invalid index range".into());
                }
                let index = Index::parse(&buf, *len).ok_or("invalid segment index")?;
                self.access = Access::Dash {
                    input: input.clone(),
                    index,
                    base: 0,
                    seconds: 0.,
                };
                self.prepare_seek(ms)
            }
            Access::Webm { input, len } => {
                // SeekHead may point to Cues at EOF. Follow it only on the
                // first actual seek, then keep the indexed reader.
                input.rewind()?;
                let format =
                    Self::range_format(Box::new(input.clone()), *len, true, true, &self.padding)
                        .inspect_err(|_| veloce::startup::mark("webm_cues_probe_failed"))?;
                self.format = format;
                self.access = Access::Sequential;
                veloce::startup::mark("webm_index");
                Ok(0.)
            }
            Access::Dash {
                input,
                index,
                base,
                seconds,
            } => {
                let anchor = index.anchor(ms);
                if anchor != *base {
                    let old = input.stream_position()?;
                    let result = index.window(input.clone(), anchor).inspect_err(|e| {
                        if e.kind() != io::ErrorKind::Unsupported {
                            veloce::startup::mark("sidx_metadata_io")
                        }
                    });
                    let (window, at) = match result {
                        Ok(part) => part,
                        Err(error) => {
                            input.seek(io::SeekFrom::Start(old))?;
                            return Err(error.into());
                        }
                    };
                    let format = Self::range_format(
                        Box::new(window),
                        index.length,
                        false,
                        false,
                        &self.padding,
                    )
                    .inspect_err(|_| veloce::startup::mark("sidx_probe_failed"))?;
                    self.format = format;
                    *seconds = at;
                    *base = anchor;
                    veloce::startup::measure("sidx_jump", index.offset(anchor));
                }
                Ok(*seconds - index.trim())
            }
        }
    }

    fn preroll(&self) -> u64 {
        if matches!(self.decoder, AudioDecoder::Opus { .. }) {
            80
        } else {
            25
        }
    }

    pub(super) fn seek(&mut self, ms: u64) -> crate::Result<u64> {
        let target = ms.saturating_sub(self.preroll());
        veloce::startup::measure("preroll_ms", ms - target);
        let base = self.prepare_seek(target)?;
        let relative = (target as f64 / 1000.0 - base).max(0.);
        let time = Time::new(relative as u64, relative.fract());
        veloce::startup::mark("decoder_seek");
        let found = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track),
                },
            )
            .inspect_err(|_| {
                veloce::startup::mark(if matches!(self.decoder, AudioDecoder::Opus { .. }) {
                    "webm_seek_failed"
                } else {
                    "mp4_seek_failed"
                })
            })?;
        veloce::startup::mark("seek_bytes_available");
        veloce::startup::mark("decoder_reset");
        match &mut self.decoder {
            AudioDecoder::Native(decoder) => decoder.reset(),
            AudioDecoder::Opus { decoder, skip, .. } => {
                decoder.reset_state()?;
                *skip = 0;
            }
        }
        self.offset = self.samples().len();
        self.failure = None;
        if !self.packet()? {
            return Err("seek target contains no audio".into());
        }
        let actual = self.time_base.calc_time(found.actual_ts);
        let actual_secs = base + actual.seconds as f64 + actual.frac;
        let requested_secs = ms as f64 / 1000.0;
        if actual_secs > requested_secs + 0.030 || requested_secs - actual_secs > 1.0 {
            return Err("unbounded or inaccurate seek".into());
        }
        let skip =
            ((requested_secs - actual_secs).max(0.0) * f64::from(self.rate())).round() as usize;
        let channels = usize::from(self.channels());
        let mut frames = 0;
        while frames < skip {
            let consumed = (skip - frames).min(self.samples().len() / channels);
            self.offset = consumed * channels;
            frames += consumed;
            if (frames < skip || self.offset == self.samples().len()) && !self.packet()? {
                return Err("seek past end of media".into());
            }
        }
        self.limit_edit(actual_secs + frames as f64 / f64::from(self.rate()));
        Ok(((actual_secs + frames as f64 / f64::from(self.rate())) * 1000.0).round() as u64)
    }
}

impl Iterator for IndexedAudio {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if let Some(n) = &mut self.remaining {
            *n = n.checked_sub(1)?;
        }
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
