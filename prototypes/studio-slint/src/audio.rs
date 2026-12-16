use super::{
    Duration, Instant, ModelRc, PlaybackCommand, PlaybackPhase, State, Studio, VecModel, mpsc,
};
use crate::session::dsp::{PRESETS, Profile};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const SLEEP: [u64; 6] = [0, 15, 30, 45, 60, 90];

#[derive(Default)]
pub(super) struct Audio {
    pub profile: Profile,
    pub output: String,
    saved: [Option<Profile>; 3],
    devices: BTreeMap<String, Profile>,
    outputs: Vec<String>,
    scan: Option<mpsc::Receiver<Vec<String>>>,
    save_due: Option<Instant>,
    sleep_due: Option<Instant>,
    last_loss: Option<Instant>,
}
impl Audio {
    pub(super) fn load(&mut self, v: &Value) {
        if let Some(name) = v["output"].as_str() {
            self.output = name.chars().take(256).collect();
        }
        if let Some(map) = v["devices"].as_object() {
            self.devices = map
                .iter()
                .take(16)
                .filter_map(|(name, p)| {
                    Some((
                        name.chars().take(256).collect(),
                        serde_json::from_value::<Profile>(p.clone()).ok()?.bounded(),
                    ))
                })
                .collect();
        }
        if let Ok(profile) = serde_json::from_value::<Profile>(v["profile"].clone()) {
            self.profile = profile.bounded();
        }
        if let Ok(saved) = serde_json::from_value::<[Option<Profile>; 3]>(v["saved"].clone()) {
            self.saved = saved.map(|s| s.map(Profile::bounded));
        }
    }
    pub(super) fn document(&self) -> Value {
        json!({"profile":self.profile,"saved":self.saved,"output":self.output,"devices":self.devices})
    }
    fn scan(&mut self) {
        if self.scan.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.scan = Some(rx);
        std::thread::spawn(move || {
            use cpal::traits::{DeviceTrait, HostTrait};
            let mut outputs = vec![String::new()];
            if let Ok(devices) = cpal::default_host().output_devices() {
                for device in devices.take(15) {
                    if let Ok(name) = device.name()
                        && name.len() <= 256
                        && !outputs.contains(&name)
                    {
                        outputs.push(name);
                    }
                }
            }
            let _ = tx.send(outputs);
        });
    }
    fn choose(&mut self, output: String) {
        if output == self.output {
            return;
        }
        if self.devices.len() >= 16 && !self.devices.contains_key(&self.output) {
            self.devices.pop_first();
        }
        self.devices.insert(self.output.clone(), self.profile);
        self.profile = self.devices.get(&output).copied().unwrap_or_default();
        self.output = output;
    }
}
impl State {
    pub(super) fn refresh_audio(&self, ui: &Studio) {
        let a = &self.audio;
        let p = a.profile;
        let mut values = p.bands.map(i32::from).to_vec();
        values.extend([
            i32::from(p.preamp),
            i32::from(p.balance),
            i32::from(p.speed),
        ]);
        ui.set_audio_values(ModelRc::new(VecModel::from(values)));
        ui.set_audio_preset(
            PRESETS
                .iter()
                .position(|bands| *bands == p.bands)
                .map_or(7, |i| i as i32),
        );
        ui.set_audio_mono(p.mono);
        ui.set_audio_limiter(p.limiter);
        ui.set_audio_normalize(p.normalize);
        ui.set_audio_buffer(i32::from(p.buffer));
        ui.set_audio_slots(ModelRc::new(VecModel::from(
            a.saved.map(|v| v.is_some()).to_vec(),
        )));
        ui.set_audio_device(if a.output.is_empty() {
            "System default".into()
        } else {
            a.output.as_str().into()
        });
        ui.set_audio_timer(a.sleep_due.map_or(0, |due| {
            due.saturating_duration_since(Instant::now())
                .as_secs()
                .div_ceil(60) as i32
        }));
        if let Some(playback) = &self.playback {
            playback.set_audio(p);
        }
    }
    fn switch_output(&mut self) {
        let Some(playback) = self.playback.take() else {
            return;
        };
        let phase = playback.snapshot().phase;
        let resume = matches!(
            phase,
            PlaybackPhase::Playing
                | PlaybackPhase::Opening
                | PlaybackPhase::Seeking
                | PlaybackPhase::Recovering
        );
        self.resume_ms = self.position_ms();
        playback.command(PlaybackCommand::Stop);
        drop(playback);
        self.snapshot = None;
        self.seek_pending = None;
        if resume {
            self.start();
        }
    }
    pub(super) fn audio_action(&mut self, w: &Studio, action: i32, value: i32) {
        let a = &mut self.audio;
        let p = &mut a.profile;
        match action {
            0..=9 => p.bands[action as usize] = value.clamp(-12, 12) as i8,
            10 => p.preamp = value.clamp(-18, 6) as i8,
            11 => p.balance = value.clamp(-100, 100) as i8,
            12 => p.speed = value.clamp(50, 200) as u8,
            13 => p.mono = !p.mono,
            14 => p.limiter = !p.limiter,
            15 => p.normalize = !p.normalize,
            16 => p.buffer = (p.buffer + 1) % 3,
            17 if (0..7).contains(&value) => {
                p.bands = PRESETS[value as usize];
                p.preamp = -p.bands.iter().copied().max().unwrap_or(0).max(0);
            }
            18 if (0..3).contains(&value) => a.saved[value as usize] = Some(*p),
            19 if (0..3).contains(&value) => {
                if let Some(saved) = a.saved[value as usize] {
                    *p = saved
                }
            }
            20 => *p = Profile::default(),
            21 if (0..SLEEP.len() as i32).contains(&value) => {
                a.sleep_due = (value > 0)
                    .then(|| Instant::now() + Duration::from_secs(SLEEP[value as usize] * 60));
                self.refresh_audio(w);
                return;
            }
            30 => {
                if !self.fixture {
                    a.scan();
                }
                self.refresh_audio(w);
                return;
            }
            31 if !a.outputs.is_empty() => {
                let index = a
                    .outputs
                    .iter()
                    .position(|v| *v == a.output)
                    .map_or(0, |i| (i + 1) % a.outputs.len());
                let next = a.outputs[index].clone();
                if a.output != next {
                    a.choose(next);
                    self.switch_output();
                }
            }
            _ => return,
        }
        self.audio.save_due = Some(Instant::now() + Duration::from_millis(650));
        self.refresh_audio(w);
    }
    pub(super) fn poll_audio(&mut self, ui: &Studio) {
        let now = Instant::now();
        if let Some(rx) = &self.audio.scan {
            match rx.try_recv() {
                Ok(names) => {
                    self.audio.outputs = names;
                    self.audio.scan = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.audio.scan = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(due) = self.audio.sleep_due {
            if due <= now {
                self.audio.sleep_due = None;
                self.command(PlaybackCommand::Pause);
                ui.set_audio_timer(0);
                self.notice(ui, "Sleep timer · playback paused");
            } else if ui.get_audio_open() {
                let left = due.saturating_duration_since(now).as_secs().div_ceil(60) as i32;
                if ui.get_audio_timer() != left {
                    ui.set_audio_timer(left);
                }
            }
        }
        if self.audio.save_due.is_some_and(|due| due <= now) {
            self.audio.save_due = None;
            self.save(ui);
        }
        if self.playback.as_ref().is_some_and(|p| p.lost_device()) {
            if self
                .audio
                .last_loss
                .is_some_and(|t| t.elapsed() < Duration::from_secs(8))
            {
                self.command(PlaybackCommand::Stop);
                self.notice(ui, "Check your audio device, then resume playback.");
                return;
            }
            self.audio.last_loss = Some(now);
            self.audio.choose(String::new());
            self.switch_output();
            self.refresh_audio(ui);
            self.notice(ui, "Output interrupted · switched to system default");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_roundtrip_and_device_isolation() {
        let mut a = Audio::default();
        a.profile.mono = true;
        a.choose("Headphones".into());
        assert!(!a.profile.mono);
        a.profile.speed = 125;
        a.saved[0] = Some(a.profile);
        let mut restored = Audio::default();
        restored.load(&a.document());
        assert_eq!(restored.saved[0], Some(a.profile));
        restored.choose(String::new());
        assert!(restored.profile.mono);
        assert_eq!(restored.profile.speed, 100);
    }
}
