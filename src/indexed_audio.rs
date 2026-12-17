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

pub(super) struct IndexedAudio {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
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
        let ready = Arc::new(AtomicBool::new(false));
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
        hint.with_extension("m4a");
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
        let decoder = symphonia::default::get_codecs().make(params, &DecoderOptions::default())?;
        // Symphonia 0.5.5 probes non-seekable MP4 progressively. Its packet
        // reader subsequently consults MediaSource::is_seekable on each seek.
        ready.store(true, Ordering::Release);
        let mut audio = Self {
            format,
            decoder,
            track: id,
            time_base,
            buffer: SampleBuffer::new(
                0,
                SignalSpec::new(44100, symphonia::core::audio::Channels::FRONT_LEFT),
            ),
            spec: SignalSpec::new(44100, symphonia::core::audio::Channels::FRONT_LEFT),
            offset: 0,
            duration,
            failure: None,
        };
        if !audio.packet()? {
            return Err("empty audio stream".into());
        }
        Ok(audio)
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
            let decoded = self.decoder.decode(&packet)?;
            let spec = *decoded.spec();
            if self.buffer.capacity() < decoded.capacity() * spec.channels.count()
                || spec != self.spec
            {
                self.buffer = SampleBuffer::new(decoded.capacity() as u64, spec);
                self.spec = spec;
            }
            self.buffer.copy_interleaved_ref(decoded);
            self.offset = 0;
            if !self.buffer.samples().is_empty() {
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

    // Check every AAC packet in a staged download with the playback decoder.
    // Keep only its reusable PCM block and yield to cancellation each packet.
    #[cfg(studio_frontend)]
    pub(super) fn scan_duration(&mut self, cancel: &super::Cancel) -> crate::Result<f64> {
        let mut seconds = 0.0;
        loop {
            cancel.check()?;
            seconds += self.buffer.samples().len() as f64
                / (f64::from(self.channels()) * f64::from(self.rate()));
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
        self.decoder.reset();
        self.offset = self.buffer.samples().len();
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
            let consumed = (skip - frames).min(self.buffer.samples().len() / channels);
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
        if self.offset >= self.buffer.samples().len() {
            match self.packet() {
                Ok(true) => {}
                Ok(false) => return None,
                Err(error) => {
                    self.failure = Some(super::PlaybackFault::Decode(error));
                    return None;
                }
            }
        }
        let sample = self.buffer.samples()[self.offset];
        self.offset += 1;
        Some(sample)
    }
}
