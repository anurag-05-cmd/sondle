use super::Studio;
use slint::ComponentHandle;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Appearance {
    theme_mode: i32,
    preset: i32,
    accent_id: i32,
    gradient: i32,
    typeface: i32,
    density: i32,
    lyric_size: i32,
    gradients: bool,
    dynamic_art: bool,
    motion: bool,
    collapsed: bool,
    list_view: bool,
    deck_width: i32,
    deck_pinned: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme_mode: 0,
            preset: 0,
            accent_id: 0,
            gradient: 0,
            typeface: 0,
            density: 1,
            lyric_size: 1,
            gradients: true,
            dynamic_art: true,
            motion: true,
            collapsed: false,
            list_view: false,
            deck_width: 390,
            deck_pinned: true,
        }
    }
}

impl Appearance {
    pub(super) fn read(ui: &Studio) -> Self {
        Self {
            theme_mode: ui.get_theme_mode(),
            preset: ui.get_preset(),
            accent_id: ui.get_accent_id(),
            gradient: ui.get_gradient(),
            typeface: ui.get_typeface(),
            density: ui.get_density(),
            lyric_size: ui.get_lyric_size(),
            gradients: ui.get_gradients(),
            dynamic_art: ui.get_dynamic_art(),
            motion: ui.get_motion(),
            collapsed: ui.get_collapsed(),
            list_view: ui.get_list_view(),
            deck_width: ui.get_deck_width(),
            deck_pinned: ui.get_deck_pinned(),
        }
    }
    pub(super) fn apply(&self, ui: &Studio) {
        ui.set_theme_mode(self.theme_mode.clamp(0, 2));
        ui.set_preset(self.preset.clamp(0, 7));
        ui.set_accent_id(self.accent_id.clamp(0, 7));
        ui.set_gradient(self.gradient.clamp(0, 5));
        ui.set_typeface(self.typeface.clamp(0, 5));
        ui.set_density(self.density.clamp(0, 2));
        ui.set_lyric_size(self.lyric_size.clamp(0, 2));
        ui.set_gradients(self.gradients);
        ui.set_dynamic_art(self.dynamic_art);
        ui.set_motion(self.motion);
        ui.set_collapsed(self.collapsed);
        ui.set_list_view(self.list_view);
        ui.set_deck_width(self.deck_width.clamp(320, 480));
        ui.set_deck_pinned(self.deck_pinned);
    }
}

// The image is already decoded into a shared RGBA thumbnail by live_art.
// Stride over at most 256 samples. Never keep a second copy of the cover.
pub(super) fn tone(image: &slint::Image) -> slint::Color {
    let Some(buf) = image.to_rgba8() else {
        return slint::Color::default();
    };
    let pixels = buf.as_slice();
    let mut sum = [0_u32; 3];
    let mut total = 0;
    for px in pixels.iter().step_by(pixels.len().div_ceil(256).max(1)) {
        if px.a < 128 {
            continue;
        }
        let weight = 1 + u32::from(px.r.max(px.g).max(px.b) - px.r.min(px.g).min(px.b));
        for (part, value) in sum.iter_mut().zip([px.r, px.g, px.b]) {
            *part += u32::from(value) * weight;
        }
        total += weight;
    }
    if total == 0 {
        return slint::Color::default();
    }
    let [r, g, b] = sum.map(|v| (v / total) as u8);
    slint::Color::from_rgb_u8(r, g, b)
}

pub(super) fn bind_window(ui: &Studio) {
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    ui.on_setting_matches(|query, labels| {
        query
            .split_whitespace()
            .all(|term| labels.contains(&term.to_lowercase()))
    });
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
        };
        let mut enabled = 1_i32;
        // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to this live, aligned slot.
        if unsafe {
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0)
        } != 0
        {
            ui.set_system_motion(enabled != 0);
        }
    }
    let weak = ui.as_weak();
    let normal = std::cell::Cell::new(None);
    ui.on_resize_player(move |mini| {
        let Some(w) = weak.upgrade() else { return };
        if mini == w.get_mini() {
            return;
        }
        let window = w.window();
        if mini {
            normal.set(Some((window.size(), window.is_maximized())));
            window.set_maximized(false);
            w.set_mini(true);
            window.set_size(slint::LogicalSize::new(432., 130.));
        } else if let Some((size, maximized)) = normal.take() {
            w.set_mini(false);
            window.set_size(size);
            window.set_maximized(maximized);
        }
        w.invoke_focus_player();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn older_profiles_keep_defaults_and_new_preferences_round_trip() {
        let mut prefs: Appearance = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs, Appearance::default());
        prefs.preset = 3;
        prefs.collapsed = true;
        prefs.motion = false;
        let saved = serde_json::to_vec(&prefs).unwrap();
        assert_eq!(serde_json::from_slice::<Appearance>(&saved).unwrap(), prefs);
    }
    #[test]
    fn tint_ignores_transparent_padding() {
        let pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            &[255_u8, 0, 0, 0, 20, 130, 210, 255],
            2,
            1,
        );
        assert_eq!(
            tone(&slint::Image::from_rgba8(pixels)),
            slint::Color::from_rgb_u8(20, 130, 210)
        );
    }
}
