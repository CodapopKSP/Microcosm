//! The player's settings that last between sessions (the master volume and the size of the UI), kept in
//! `settings.toml` in the data folder (see `paths.rs`).

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::EguiContexts;

pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Settings::load())
            .add_systems(Update, scale_ui);
    }
}

/// Everything plays this much louder than its own level: +4 dB.
pub const BOOST: f32 = 1.585;

/// The smallest and largest the UI can be made, and the steps between.
pub const MIN_SCALE: f32 = 0.5;
pub const MAX_SCALE: f32 = 2.0;
pub const SCALE_STEP: f32 = 0.05;
/// The least room, in the UI's own units, that every menu still fits in.
const LEAST_ROOM: Vec2 = Vec2::new(1040.0, 620.0);

/// The largest UI scale that fits a window this big (in a small window, at least full size).
pub fn largest_scale(window: Vec2) -> f32 {
    let fits = (window / LEAST_ROOM).min_element().clamp(1.0, MAX_SCALE);
    // (A whole number of steps.)
    (fits / SCALE_STEP + 1e-3).floor() * SCALE_STEP
}

/// Keep the UI at the size set. Ctrl with +, − or 0 changes it from anywhere.
fn scale_ui(
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut settings: ResMut<Settings>,
    mut contexts: EguiContexts,
) {
    let (Ok(window), Ok(ctx)) = (windows.single(), contexts.ctx_mut()) else {
        return;
    };
    let most = largest_scale(Vec2::new(window.width(), window.height()));
    if keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) {
        let now = settings.ui_scale.min(most);
        let to = if keys.any_just_pressed([KeyCode::Equal, KeyCode::NumpadAdd]) {
            Some(now + 2.0 * SCALE_STEP)
        } else if keys.any_just_pressed([KeyCode::Minus, KeyCode::NumpadSubtract]) {
            Some(now - 2.0 * SCALE_STEP)
        } else if keys.any_just_pressed([KeyCode::Digit0, KeyCode::Numpad0]) {
            Some(1.0)
        } else {
            None
        };
        if let Some(to) = to {
            settings.ui_scale = to.clamp(MIN_SCALE, most);
            settings.save();
        }
    }
    // (egui has keys of its own for this, which wouldn't be saved.)
    if ctx.options(|o| o.zoom_with_keyboard) {
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
    }
    ctx.set_zoom_factor(settings.ui_scale.min(most));
}

#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Settings {
    /// Master volume, 0..1: every sound in the game is scaled by it (see [`Settings::level`]).
    pub volume: f32,
    /// Muted: silent, keeping the volume to come back to.
    pub muted: bool,
    /// How big the UI is (1 = its normal size). A window too small for it gets a smaller one.
    pub ui_scale: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 1.0,
            muted: false,
            ui_scale: 1.0,
        }
    }
}

impl Settings {
    /// What to scale every sound by: the volume (with the overall boost), or nothing while
    /// muted.
    pub fn level(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume * BOOST }
    }

    /// The saved settings, or the defaults (anything missing or unreadable keeps its default).
    pub fn load() -> Settings {
        std::fs::read_to_string(crate::paths::settings_path())
            .ok()
            .and_then(|text| Settings::from_toml(&text))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = crate::paths::settings_path();
        let result = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|_| std::fs::write(&path, self.to_toml()));
        if let Err(e) = result {
            warn!("couldn't save the settings to {}: {e}", path.display());
        }
    }

    fn to_toml(&self) -> String {
        format!(
            "volume = {}\nmuted = {}\nui_scale = {}\n",
            self.volume, self.muted, self.ui_scale
        )
    }

    fn from_toml(text: &str) -> Option<Settings> {
        let table: toml::Table = text.parse().ok()?;
        let mut settings = Settings::default();
        let number = |key: &str| {
            let v = table.get(key)?;
            v.as_float().or(v.as_integer().map(|i| i as f64)).filter(|v| v.is_finite())
        };
        if let Some(v) = number("volume") {
            settings.volume = (v as f32).clamp(0.0, 1.0);
        }
        if let Some(v) = number("ui_scale") {
            settings.ui_scale = (v as f32).clamp(MIN_SCALE, MAX_SCALE);
        }
        if let Some(m) = table.get("muted").and_then(|v| v.as_bool()) {
            settings.muted = m;
        }
        Some(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_read_back() {
        let s = Settings {
            volume: 0.35,
            muted: true,
            ui_scale: 1.25,
        };
        assert_eq!(Settings::from_toml(&s.to_toml()), Some(s.clone()));
        assert_eq!(s.level(), 0.0, "muted is silent");
        assert_eq!(Settings { muted: false, ..s }.level(), 0.35 * BOOST);
        assert!((20.0 * BOOST.log10() - 4.0).abs() < 0.01, "+4 dB");
        assert_eq!(
            Settings::from_toml("volume = 3").map(|s| s.volume),
            Some(1.0),
            "clamped"
        );
        assert_eq!(
            Settings::from_toml("").map(|s| s.volume),
            Some(1.0),
            "default"
        );
        let scale = |text| Settings::from_toml(text).unwrap().ui_scale;
        assert_eq!(scale("volume = 1.0"), 1.0, "from before there was one");
        assert_eq!(scale("ui_scale = 9"), MAX_SCALE);
    }

    #[test]
    fn the_ui_only_grows_as_far_as_the_window_has_room() {
        assert_eq!(largest_scale(Vec2::new(800.0, 500.0)), 1.0);
        assert!((largest_scale(Vec2::new(1600.0, 900.0)) - 1.45).abs() < 1e-3);
        assert_eq!(largest_scale(Vec2::new(3840.0, 2160.0)), MAX_SCALE);
    }
}
