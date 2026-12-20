//! Zoomify for Horizon 26.4: press or hold `C` (configurable in Controls) to zoom in,
//! scroll the mouse wheel to adjust magnification, with Hold/Toggle mode, smooth transitions,
//! and relative sensitivity in Options -> Mods -> Zoomify -> Config.

use std::sync::Mutex;

use mod_api::{
    ClientHost, ClientTickPostEvent, Flow, Hooks, KeyConflictContext, KeyRegistration,
    MouseScrollingEvent, Registrar, RegistrationContext, SettingSpec, ZoomEvent,
};

pub const ID: &str = "zoomify";
pub const KEY: &str = "zoom";
pub const DEFAULT_KEY: &str = "key.keyboard.c";

pub const LEVEL_MIN: f64 = 2.0;
pub const LEVEL_MAX: f64 = 10.0;
pub const LEVEL_DEFAULT: f64 = 3.0;

const MIN_ZOOM: f32 = 1.25;
const MAX_ZOOM: f32 = 15.0;
const SCROLL_STEP: f32 = 1.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behavior {
    Hold,
    Toggle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub behavior: Behavior,
    pub level: f32,
    pub scroll: bool,
    pub smooth: bool,
    pub sensitivity: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            behavior: Behavior::Hold,
            level: LEVEL_DEFAULT as f32,
            scroll: true,
            smooth: true,
            sensitivity: true,
        }
    }
}

#[derive(Debug, Default)]
struct State {
    active: Option<(f32, Settings)>,
    was_down: bool,
}

impl State {
    fn update(&mut self, down: bool, can_zoom: bool, settings: Settings) {
        if !can_zoom {
            self.active = None;
            self.was_down = down;
            return;
        }

        match settings.behavior {
            Behavior::Hold => {
                if !down {
                    self.active = None;
                } else if self.active.is_none() {
                    self.active = Some((settings.level.clamp(MIN_ZOOM, MAX_ZOOM), settings));
                } else if let Some((_, s)) = &mut self.active {
                    *s = settings;
                }
            }
            Behavior::Toggle => {
                let just_pressed = down && !self.was_down;
                if just_pressed {
                    if self.active.is_some() {
                        self.active = None;
                    } else {
                        self.active = Some((settings.level.clamp(MIN_ZOOM, MAX_ZOOM), settings));
                    }
                } else if let Some((_, s)) = &mut self.active {
                    *s = settings;
                }
            }
        }
        self.was_down = down;
    }

    fn wheel(&mut self, steps: f32) -> bool {
        let Some((factor, settings)) = &mut self.active else {
            return false;
        };
        if !settings.scroll {
            return false;
        }
        *factor = (*factor * SCROLL_STEP.powf(steps)).clamp(MIN_ZOOM, MAX_ZOOM);
        true
    }

    fn view(&self) -> Option<mod_api::Zoom> {
        let (factor, settings) = self.active?;
        Some(mod_api::Zoom {
            factor,
            smooth: settings.smooth,
            turn: if settings.sensitivity {
                1.0 / factor
            } else {
                1.0
            },
        })
    }
}

#[derive(Default)]
struct Zoomify {
    state: Mutex<State>,
}

impl Zoomify {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read_settings(host: &dyn ClientHost) -> Settings {
        let behavior = match host.setting(ID, "behavior").as_deref() {
            Some("toggle") | Some("1") => Behavior::Toggle,
            _ => Behavior::Hold,
        };
        Settings {
            behavior,
            level: host.setting_f64("level").unwrap_or(LEVEL_DEFAULT) as f32,
            scroll: host.setting_bool("scroll").unwrap_or(true),
            smooth: host.setting_bool("smooth").unwrap_or(true),
            sensitivity: host.setting_bool("sensitivity").unwrap_or(true),
        }
    }

    fn follow_key(&self, host: &dyn ClientHost) {
        let down = host.is_down(ID, KEY);
        let can_zoom = host.playing() && host.on(ID);
        let settings = Self::read_settings(host);
        self.state().update(down, can_zoom, settings);
    }
}

#[mod_api::horizon_mod]
impl Hooks for Zoomify {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        r.register_key_mapping(
            KeyRegistration::new(KEY, DEFAULT_KEY)
                .label("key.zoomify.zoom")
                .context(KeyConflictContext::InGame),
        );

        let _ = r.register_setting(
            SettingSpec::choice(
                "behavior",
                "zoomify.setting.behavior",
                vec!["hold".to_string(), "toggle".to_string()],
                0,
            )
            .tooltip("zoomify.setting.behavior.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::range(
                "level",
                "zoomify.setting.level",
                LEVEL_MIN,
                LEVEL_MAX,
                0.5,
                LEVEL_DEFAULT,
            )
            .tooltip("zoomify.setting.level.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::toggle("scroll", "zoomify.setting.scroll", true)
                .tooltip("zoomify.setting.scroll.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::toggle("smooth", "zoomify.setting.smooth", true)
                .tooltip("zoomify.setting.smooth.tooltip"),
        );
        let _ = r.register_setting(
            SettingSpec::toggle("sensitivity", "zoomify.setting.sensitivity", true)
                .tooltip("zoomify.setting.sensitivity.tooltip"),
        );
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        self.follow_key(host);
    }

    fn zoom(&self, host: &dyn ClientHost, _: &mut ZoomEvent) -> Option<mod_api::Zoom> {
        self.follow_key(host);
        self.state().view()
    }

    fn mouse_scrolling(&self, host: &mut dyn ClientHost, event: &mut MouseScrollingEvent) -> Flow {
        self.follow_key(host);
        if self.state().wheel(event.scroll[1] as f32) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
}
