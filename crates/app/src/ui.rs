//! Studio Control Center popover UI for NoiceCanceller.

use std::time::Instant;

use audio_engine::branding;
use audio_engine::params::{DenoiseMode, DspParams, HumFrequency, MeterSnapshot, SharedMeters};
use egui::{Color32, RichText, Ui, Vec2};

use crate::controller::{AppController, AppStatus, LowPowerSetting};
use crate::hotkey::BYPASS_SHORTCUT_LABEL;
use crate::platform;
use crate::widgets::{
    self, card, card_divider, AMBER, BLUE, EMERALD, EMERALD_BRIGHT, RED, SLATE_INPUT,
};

/// Default popover window width in logical points.
pub const WINDOW_WIDTH: f32 = 364.0;

/// Initial popover window height before first layout measurement.
pub const WINDOW_HEIGHT: f32 = 468.0;

/// Formatted compact version label shown in the popover footer (keeps build number visible).
pub fn build_version_label() -> String {
    format!("v{} ({})", env!("CARGO_PKG_VERSION"), env!("BUILD_NUMBER"))
}

/// Full version/build metadata shown in the Settings About card and footer tooltip.
pub fn build_version_full() -> String {
    format!(
        "v{}+{} ({})",
        env!("CARGO_PKG_VERSION"),
        env!("BUILD_NUMBER"),
        env!("BUILD_GIT_SHA")
    )
}

fn build_version_tooltip() -> String {
    format!(
        "Build {} · {} · {}",
        env!("BUILD_NUMBER"),
        env!("BUILD_GIT_SHA"),
        env!("BUILD_TIME")
    )
}

const METER_MIN_DB: f32 = -60.0;
const METER_MAX_DB: f32 = 0.0;

const DEFAULT_CLEANUP_PCT: f32 = 65.0;
const DEFAULT_VOICE_BOOST_PCT: f32 = 20.0;

const COLOR_GREEN: Color32 = EMERALD_BRIGHT;
const COLOR_BLUE: Color32 = BLUE;
const COLOR_AMBER: Color32 = AMBER;
const COLOR_RED: Color32 = RED;

/// Active view inside the popover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PopoverView {
    #[default]
    Main,
    Settings,
}

/// One-click tuning presets for everyday confidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuningPreset {
    Natural,
    Balanced,
    Studio,
}

impl TuningPreset {
    pub fn values(self) -> (f32, f32) {
        match self {
            TuningPreset::Natural => (35.0, 10.0),
            TuningPreset::Balanced => (65.0, 20.0),
            TuningPreset::Studio => (85.0, 40.0),
        }
    }

    pub fn from_params(cleanup_pct: f32, voice_boost_pct: f32) -> Option<Self> {
        for preset in [Self::Natural, Self::Balanced, Self::Studio] {
            let (c, v) = preset.values();
            if (cleanup_pct - c).abs() < 0.5 && (voice_boost_pct - v).abs() < 0.5 {
                return Some(preset);
            }
        }
        None
    }
}

/// Result returned from each popover render pass.
#[derive(Clone, Copy, Debug)]
pub struct PopoverOutcome {
    pub quit: bool,
    pub desired_height: f32,
}

/// Ephemeral UI state (meter ballistics, hotkey pulse, active view, onboarding tip).
pub struct StudioUiState {
    in_meter: widgets::MeterBallistics,
    out_meter: widgets::MeterBallistics,
    hotkey_pulse: f32,
    last_frame: Instant,
    pub view: PopoverView,
    pub show_routing_tip: bool,
    pub launch_at_login: bool,
    pub launch_login_error: Option<String>,
    pub arrow_x: f32,
    pub max_height: f32,
    pub vibrant: bool,
}

impl Default for StudioUiState {
    fn default() -> Self {
        Self {
            in_meter: widgets::MeterBallistics::default(),
            out_meter: widgets::MeterBallistics::default(),
            hotkey_pulse: 0.0,
            last_frame: Instant::now(),
            view: PopoverView::Main,
            show_routing_tip: true,
            launch_at_login: platform::launch_at_login_enabled(),
            launch_login_error: None,
            arrow_x: WINDOW_WIDTH * 0.5,
            max_height: 700.0,
            vibrant: false,
        }
    }
}

impl StudioUiState {
    /// Briefly pulses the `⌃⌥B` keycap badge when the global shortcut fires.
    pub fn trigger_hotkey_pulse(&mut self) {
        self.hotkey_pulse = 1.0;
    }

    fn advance(&mut self, meters: MeterSnapshot) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(0.001, 0.25);
        self.last_frame = now;

        self.in_meter.update(
            SharedMeters::linear_to_db(meters.input_rms),
            SharedMeters::linear_to_db(meters.input_peak),
            dt,
        );
        self.out_meter.update(
            SharedMeters::linear_to_db(meters.output_rms),
            SharedMeters::linear_to_db(meters.output_peak),
            dt,
        );
        self.hotkey_pulse = (self.hotkey_pulse - dt * 2.8).max(0.0);
    }
}

/// Maps a dBFS level in `[-60.0, 0.0]` to a normalized `[0.0, 1.0]` bar fraction.
pub fn meter_db_to_bar_fraction(db: f32) -> f32 {
    if !db.is_finite() {
        return 0.0;
    }
    ((db - METER_MIN_DB) / (METER_MAX_DB - METER_MIN_DB)).clamp(0.0, 1.0)
}

/// Maps an [`AppStatus`] to its concise display label and indicator color.
pub fn status_label_and_color(status: &AppStatus) -> (&'static str, Color32) {
    match status {
        AppStatus::Active => ("Active", COLOR_GREEN),
        AppStatus::Bypassed => ("Bypassed", COLOR_AMBER),
        AppStatus::DriverMissing => ("Driver Missing", COLOR_RED),
        AppStatus::Error(_) => ("Error", COLOR_RED),
    }
}

fn status_subtitle(status: &AppStatus, low_power: bool) -> (&'static str, Color32) {
    match (status, low_power) {
        (AppStatus::Active, true) => ("Active · Low Power", COLOR_BLUE),
        (AppStatus::Active, false) => ("Active · Cleaning audio", COLOR_GREEN),
        (AppStatus::Bypassed, _) => ("Bypassed · Raw mic audio", COLOR_AMBER),
        (AppStatus::DriverMissing, _) => ("Virtual mic driver missing", COLOR_AMBER),
        (AppStatus::Error(_), _) => ("Audio device error", COLOR_RED),
    }
}

/// Renders the popover with default ephemeral UI state.
pub fn render_popover(ui: &mut Ui, controller: &mut AppController) -> bool {
    let mut state = StudioUiState::default();
    render_popover_with_state(ui, controller, &mut state).quit
}

/// Renders the Studio Control Center popover and reports desired auto-sized height.
pub fn render_popover_with_state(
    ui: &mut Ui,
    controller: &mut AppController,
    ui_state: &mut StudioUiState,
) -> PopoverOutcome {
    let status = controller.status();
    let params = controller.current_params();
    let meters = controller.meters();
    let low_power = controller.low_power_active();
    ui_state.advance(meters);

    let mut quit_clicked = false;
    let content = egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .max_height((ui_state.max_height - 28.0).max(240.0))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 9.0);

            render_hero_header(ui, controller, &status, params.bypass, low_power, ui_state);

            match ui_state.view {
                PopoverView::Main => {
                    render_status_banners(ui, controller, &status);
                    render_io_card(ui, controller, &status, low_power, ui_state);
                    render_tuning_card(ui, controller, &status, &params, low_power);
                    render_monitor_card(ui, controller);
                }
                PopoverView::Settings => {
                    render_settings_view(ui, controller, &params, low_power, ui_state);
                }
            }

            quit_clicked = render_footer(ui, controller);
        });

    let desired_height = (content.content_size.y + 30.0).clamp(260.0, ui_state.max_height);
    PopoverOutcome {
        quit: quit_clicked,
        desired_height,
    }
}

fn render_hero_header(
    ui: &mut Ui,
    controller: &mut AppController,
    status: &AppStatus,
    bypass: bool,
    low_power: bool,
    ui_state: &mut StudioUiState,
) {
    let p = widgets::palette(ui.ctx());
    let (subtitle, color) = status_subtitle(status, low_power);
    let can_toggle = matches!(status, AppStatus::Active | AppStatus::Bypassed);
    let active_toggle_color = if low_power { BLUE } else { EMERALD };

    ui.horizontal(|ui| {
        if ui_state.view == PopoverView::Settings {
            if widgets::back_button(ui, "Back to controls").clicked() {
                ui_state.view = PopoverView::Main;
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                ui.label(
                    RichText::new("Settings")
                        .size(15.5)
                        .strong()
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new(branding::APP_NAME)
                        .size(11.0)
                        .color(p.text_secondary),
                );
            });
            return;
        }

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 1.0);
            ui.label(
                RichText::new(branding::APP_NAME)
                    .size(15.5)
                    .strong()
                    .color(p.text_primary),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                ui.label(RichText::new("●").size(8.5).color(color));
                ui.label(RichText::new(subtitle).size(11.5).color(color));
            });
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            if widgets::gear_button(ui, "Settings", false).clicked() {
                ui_state.launch_at_login = platform::launch_at_login_enabled();
                ui_state.view = PopoverView::Settings;
            }

            let mut active = can_toggle && !bypass;
            let toggle = widgets::pill_toggle_a11y(
                ui,
                &mut active,
                active_toggle_color,
                if can_toggle {
                    AMBER.gamma_multiply(0.55)
                } else {
                    p.toggle_off
                },
                Vec2::new(40.0, 23.0),
                can_toggle,
                "Noise Cleanup Power",
            )
            .on_hover_text(if !can_toggle {
                "Connect a microphone and virtual mic driver to enable"
            } else if bypass {
                "Resume noise cleanup"
            } else {
                "Bypass noise cleanup"
            });
            if toggle.changed() && can_toggle {
                controller.set_bypass(!active);
            }

            if can_toggle
                && widgets::keycap(ui, BYPASS_SHORTCUT_LABEL, ui_state.hotkey_pulse).clicked()
            {
                controller.set_bypass(!bypass);
                ui_state.trigger_hotkey_pulse();
            }
        });
    });
}

fn render_status_banners(ui: &mut Ui, controller: &mut AppController, status: &AppStatus) {
    let p = widgets::palette(ui.ctx());
    if let AppStatus::Error(msg) = status {
        card(ui, p.red_border, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            ui.label(RichText::new(msg).size(11.5).color(COLOR_RED));
            ui.horizontal(|ui| {
                if widgets::soft_button(ui, "Retry", COLOR_RED).clicked() {
                    controller.retry_session();
                }
                if widgets::soft_button(ui, "Refresh", p.text_secondary).clicked() {
                    controller.refresh_devices();
                }
            });
        });
    }

    if let Some(warning) = controller.model_warning().map(str::to_owned) {
        card(ui, p.amber_border, |ui| {
            ui.label(RichText::new(warning).size(11.0).color(COLOR_AMBER));
        });
    }

    if let Some(save_err) = controller.last_save_error().map(str::to_owned) {
        card(ui, p.amber_border, |ui| {
            ui.label(
                RichText::new(format!("Couldn't save profile: {save_err}"))
                    .size(11.0)
                    .color(COLOR_AMBER),
            );
        });
    }
}

enum InputChoice {
    Default,
    Specific(String),
}

fn input_combo_label(
    follow_default: bool,
    selected_in_id: Option<&str>,
    inputs: &[(String, String, bool)],
) -> String {
    let selected_name = selected_in_id
        .and_then(|id| inputs.iter().find(|(dev_id, _, _)| dev_id == id))
        .map(|(_, name, _)| name.as_str());
    if follow_default {
        match selected_name {
            Some(name) => format!("Default ({name})"),
            None => "Default (No microphone)".to_owned(),
        }
    } else {
        selected_name.unwrap_or("No microphone").to_owned()
    }
}

fn render_io_card(
    ui: &mut Ui,
    controller: &mut AppController,
    status: &AppStatus,
    low_power: bool,
    ui_state: &mut StudioUiState,
) {
    let p = widgets::palette(ui.ctx());
    let inputs: Vec<(String, String, bool)> = controller
        .inputs()
        .iter()
        .map(|d| (d.id.clone(), d.name.clone(), d.is_default))
        .collect();
    let outputs: Vec<(String, String)> = controller
        .outputs()
        .iter()
        .map(|d| (d.id.clone(), d.name.clone()))
        .collect();

    let follow_default = controller.follow_default_input();
    let selected_in_id = controller.selected_input_id().map(str::to_owned);
    let selected_in_label = input_combo_label(follow_default, selected_in_id.as_deref(), &inputs);
    let display_in_label = widgets::truncate_end(&selected_in_label, 38);
    let default_option_label = inputs
        .iter()
        .find(|(_, _, is_default)| *is_default)
        .or_else(|| inputs.first())
        .map(|(_, name, _)| format!("System Default ({name})"))
        .unwrap_or_else(|| "System Default".to_owned());

    let selected_out_name = controller
        .selected_output_id()
        .and_then(|id| outputs.iter().find(|(dev_id, _)| dev_id == id))
        .map(|(_, name)| name.as_str())
        .unwrap_or("Not installed");

    let driver_missing = matches!(status, AppStatus::DriverMissing);
    let is_active = matches!(status, AppStatus::Active);
    let out_accent = match (status, low_power) {
        (AppStatus::Active, true) => BLUE,
        (AppStatus::Active, false) => EMERALD_BRIGHT,
        (AppStatus::Bypassed, _) => AMBER,
        (AppStatus::DriverMissing | AppStatus::Error(_), _) => SLATE_INPUT,
    };

    let mut next_input: Option<InputChoice> = None;
    let mut refresh_clicked = false;

    let border = if driver_missing {
        p.amber_border
    } else {
        p.card_border
    };

    card(ui, border, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

        ui.horizontal(|ui| {
            ui.add_sized(
                [26.0, 18.0],
                egui::Label::new(
                    RichText::new("IN")
                        .monospace()
                        .size(10.5)
                        .strong()
                        .color(p.text_muted),
                ),
            );
            let combo_w = ui.available_width().max(120.0);
            egui::ComboBox::from_id_salt("input_device_combo")
                .width(combo_w)
                .selected_text(RichText::new(display_in_label).size(12.0))
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(follow_default, &default_option_label)
                        .clicked()
                        && !follow_default
                    {
                        next_input = Some(InputChoice::Default);
                    }
                    if inputs.is_empty() {
                        ui.label(RichText::new("No input devices").weak());
                    } else {
                        ui.separator();
                        for (id, name, _) in &inputs {
                            let is_selected =
                                !follow_default && selected_in_id.as_deref() == Some(id.as_str());
                            if ui.selectable_label(is_selected, name).clicked() && !is_selected {
                                next_input = Some(InputChoice::Specific(id.clone()));
                            }
                        }
                    }
                });
        });

        // Dual overlaid meter: translucent raw input behind cleaned output + live dB cut.
        widgets::draw_dual_suppression_meter(
            ui,
            ui_state.in_meter.rms_db,
            ui_state.out_meter.rms_db,
            ui_state.out_meter.peak_hold_db,
            out_accent,
            is_active,
            meter_db_to_bar_fraction,
        );

        card_divider(ui);

        if driver_missing {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(
                        "Virtual microphone isn't installed yet. Run the NoiceCanceller installer package to add it.",
                    )
                    .size(11.0)
                    .color(AMBER),
                );
                if widgets::soft_button(ui, "Refresh", AMBER).clicked() {
                    refresh_clicked = true;
                }
            });
        } else {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "→ {}",
                        widgets::truncate_end(selected_out_name, 28)
                    ))
                    .size(11.0)
                    .color(p.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui_state.show_routing_tip {
                        let dismiss = ui.add(
                            egui::Label::new(RichText::new("×").size(12.0).color(p.text_muted))
                                .sense(egui::Sense::click()),
                        );
                        if dismiss.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if dismiss.on_hover_text("Dismiss tip").clicked() {
                            ui_state.show_routing_tip = false;
                        }
                        ui.label(
                            RichText::new("Use in Zoom / Meet")
                                .size(10.5)
                                .color(p.text_muted),
                        );
                    }
                });
            });
        }
    });

    if let Some(choice) = next_input {
        match choice {
            InputChoice::Default => controller.select_default_input(),
            InputChoice::Specific(id) => controller.select_input(id),
        }
    }
    if refresh_clicked {
        controller.refresh_devices();
    }
}

fn render_tuning_card(
    ui: &mut Ui,
    controller: &mut AppController,
    status: &AppStatus,
    params: &DspParams,
    low_power: bool,
) {
    let p = widgets::palette(ui.ctx());
    let mut cleanup_pct = params.cleanup_pct;
    let mut hum_cut = params.hum_cut;
    let mut hum_freq = params.hum_freq;
    let mut voice_boost_pct = params.voice_boost_pct;
    let mode = params.mode;
    let mut changed = false;

    let enabled = matches!(status, AppStatus::Active);
    let accent = if !enabled {
        SLATE_INPUT
    } else if low_power {
        BLUE
    } else {
        EMERALD
    };
    let label_col = if enabled {
        p.text_primary
    } else {
        p.text_muted
    };
    let value_col = if enabled {
        p.text_secondary
    } else {
        p.text_muted.gamma_multiply(0.7)
    };

    card(ui, p.card_border, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);

        // Quick 1-click tuning presets — never falsely highlight Balanced when sliders are Custom.
        let mut active_preset = TuningPreset::from_params(cleanup_pct, voice_boost_pct);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Preset").size(12.0).color(label_col));
            if active_preset.is_none() {
                ui.label(RichText::new("Custom").size(10.5).color(p.text_muted));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::segmented_control_optional(
                    ui,
                    "tuning_preset_seg",
                    &mut active_preset,
                    &[
                        (
                            TuningPreset::Natural,
                            "Natural",
                            "Light cleanup (35% / 10%)",
                        ),
                        (
                            TuningPreset::Balanced,
                            "Balanced",
                            "Everyday calls (65% / 20%)",
                        ),
                        (
                            TuningPreset::Studio,
                            "Studio",
                            "Strong isolation (85% / 40%)",
                        ),
                    ],
                    24.0,
                    206.0,
                    enabled,
                ) {
                    if let Some(selected) = active_preset {
                        let (c, v) = selected.values();
                        cleanup_pct = c;
                        voice_boost_pct = v;
                        changed = true;
                    }
                }
            });
        });

        ui.add_space(2.0);

        // Noise Cleanup slider
        ui.horizontal(|ui| {
            ui.label(RichText::new("Noise Cleanup").size(12.0).color(label_col));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{cleanup_pct:.0}%"))
                        .monospace()
                        .size(11.5)
                        .color(value_col),
                );
            });
        });
        if widgets::capsule_slider_a11y(
            ui,
            "cleanup_slider",
            &mut cleanup_pct,
            0.0,
            100.0,
            Some(DEFAULT_CLEANUP_PCT),
            accent,
            enabled,
            "Noise Cleanup",
        )
        .changed()
        {
            changed = true;
        }

        ui.add_space(2.0);

        // Voice Boost slider
        ui.horizontal(|ui| {
            ui.label(RichText::new("Voice Boost").size(12.0).color(label_col))
                .on_hover_text(
                    "Noise-floor-guarded compression with a -1 dBFS limiter for consistent call volume.",
                );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{voice_boost_pct:.0}%"))
                        .monospace()
                        .size(11.5)
                        .color(value_col),
                );
            });
        });
        if widgets::capsule_slider_a11y(
            ui,
            "voice_boost_slider",
            &mut voice_boost_pct,
            0.0,
            100.0,
            Some(DEFAULT_VOICE_BOOST_PCT),
            accent,
            enabled,
            "Voice Boost",
        )
        .changed()
        {
            changed = true;
        }

        ui.add_space(2.0);
        card_divider(ui);
        ui.add_space(2.0);

        // Hum Cut row (clean clickable `60 Hz ›` link — no instructional meta-copy).
        let freq_chip = match hum_freq {
            HumFrequency::Hz60 => "60 Hz ›",
            HumFrequency::Hz50 => "50 Hz ›",
        };
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                ui.label(RichText::new("Hum Cut").size(12.0).color(label_col));
                let chip = ui.add(
                    egui::Label::new(RichText::new(freq_chip).size(10.5).color(
                        if enabled && hum_cut {
                            p.text_secondary
                        } else {
                            p.text_muted
                        },
                    ))
                    .sense(egui::Sense::click()),
                );
                if chip.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if chip
                    .on_hover_text("Click to switch between 60 Hz and 50 Hz notch")
                    .clicked()
                {
                    hum_freq = match hum_freq {
                        HumFrequency::Hz60 => HumFrequency::Hz50,
                        HumFrequency::Hz50 => HumFrequency::Hz60,
                    };
                    changed = true;
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::pill_toggle_a11y(
                    ui,
                    &mut hum_cut,
                    accent,
                    p.toggle_off,
                    Vec2::new(36.0, 20.0),
                    enabled,
                    "Hum Cut",
                )
                .changed()
                {
                    changed = true;
                }
            });
        });

        ui.add_space(2.0);
        card_divider(ui);
        ui.add_space(2.0);

        // Explicit 3-way Low Power Mode control (Auto | On | Off) — zero hidden mechanics.
        let mut lp_setting = controller.low_power_setting();
        let on_battery = controller.on_battery();
        let lp_subtitle = match (lp_setting, on_battery) {
            (LowPowerSetting::Auto, true) => "Auto · On battery",
            (LowPowerSetting::Auto, false) => "Auto when unplugged",
            (LowPowerSetting::On, _) => "Manual · Battery Saver",
            (LowPowerSetting::Off, _) => "Manual · Full Quality",
        };
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                ui.label(RichText::new("Low Power").size(12.0).color(p.text_primary));
                ui.label(RichText::new(lp_subtitle).size(10.5).color(if low_power {
                    BLUE
                } else {
                    p.text_muted
                }));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::segmented_control_a11y(
                    ui,
                    "low_power_mode_seg",
                    &mut lp_setting,
                    &[
                        (
                            LowPowerSetting::Auto,
                            "Auto",
                            "Automatically switches to Low Power when on battery",
                        ),
                        (
                            LowPowerSetting::On,
                            "On",
                            "Force lightweight Battery Saver engine (~0.6% CPU, 10 ms)",
                        ),
                        (
                            LowPowerSetting::Off,
                            "Off",
                            "Force Full Quality noise cancellation even on battery",
                        ),
                    ],
                    24.0,
                    142.0,
                    true,
                ) {
                    controller.set_low_power_mode(lp_setting);
                }
            });
        });
    });

    if changed {
        controller.update_profile_params(cleanup_pct, hum_cut, hum_freq, voice_boost_pct, mode);
    }
}

fn pick_default_monitor_id(
    current_mon_id: Option<&str>,
    candidates: &[(String, String, bool)],
) -> Option<String> {
    current_mon_id
        .filter(|id| candidates.iter().any(|(cand_id, _, _)| cand_id == id))
        .map(str::to_owned)
        .or_else(|| {
            candidates
                .iter()
                .find(|(_, _, is_default)| *is_default)
                .or_else(|| candidates.first())
                .map(|(id, _, _)| id.clone())
        })
}

fn render_monitor_card(ui: &mut Ui, controller: &mut AppController) {
    let p = widgets::palette(ui.ctx());
    let selected_output_id = controller.selected_output_id().map(str::to_owned);
    let monitor_candidates: Vec<(String, String, bool)> = controller
        .outputs()
        .iter()
        .filter(|d| selected_output_id.as_deref() != Some(d.id.as_str()))
        .map(|d| (d.id.clone(), d.name.clone(), d.is_default))
        .collect();

    let mut monitor_on = controller.monitor_enabled();
    let current_mon_id = controller.monitor_device_id().map(str::to_owned);
    let has_warning = controller.monitor_warning().is_some();
    let test_remaining = controller.mic_test_remaining();

    let border = if monitor_on || has_warning {
        p.amber_border
    } else {
        p.card_border
    };

    card(ui, border, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                ui.label(RichText::new("Monitor").size(12.0).color(p.text_primary));
                ui.label(
                    RichText::new("Headphones only · live A/B")
                        .size(10.5)
                        .color(p.text_muted),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                if widgets::pill_toggle_a11y(
                    ui,
                    &mut monitor_on,
                    AMBER,
                    p.toggle_off,
                    Vec2::new(36.0, 20.0),
                    true,
                    "Headphone Monitor",
                )
                .changed()
                {
                    if monitor_on {
                        let target =
                            pick_default_monitor_id(current_mon_id.as_deref(), &monitor_candidates);
                        let _ = controller.set_monitor(true, target);
                    } else {
                        let _ = controller.set_monitor(false, current_mon_id.clone());
                    }
                }

                let (test_label, test_accent) = match test_remaining {
                    Some(rem) => (format!("Stop · {:.1}s", rem.as_secs_f32()), AMBER),
                    None => ("Test 3s".to_owned(), p.text_secondary),
                };
                if widgets::soft_button(ui, &test_label, test_accent)
                    .on_hover_text("Play 3 seconds of cleaned audio to your headphones")
                    .clicked()
                {
                    if test_remaining.is_some() {
                        controller.stop_mic_test();
                    } else {
                        let target =
                            pick_default_monitor_id(current_mon_id.as_deref(), &monitor_candidates);
                        let _ = controller.start_mic_test(target);
                    }
                }
            });
        });

        if controller.monitor_enabled() {
            ui.label(
                RichText::new("Use headphones to prevent speaker feedback loops.")
                    .size(10.5)
                    .color(COLOR_AMBER),
            );

            let selected_mon_id = controller.monitor_device_id().map(str::to_owned);
            let selected_mon_name = selected_mon_id
                .as_deref()
                .and_then(|id| {
                    monitor_candidates
                        .iter()
                        .find(|(cand_id, _, _)| cand_id == id)
                })
                .map(|(_, name, _)| name.as_str())
                .unwrap_or("Select playback device");

            let mut next_mon: Option<String> = None;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Playback").size(11.5).color(p.text_secondary));
                let combo_w = ui.available_width().max(120.0);
                egui::ComboBox::from_id_salt("monitor_device_combo")
                    .width(combo_w)
                    .selected_text(
                        RichText::new(widgets::truncate_end(selected_mon_name, 28)).size(11.5),
                    )
                    .show_ui(ui, |ui| {
                        if monitor_candidates.is_empty() {
                            ui.label(RichText::new("No other output devices").weak());
                        } else {
                            for (id, name, _) in &monitor_candidates {
                                let is_selected = selected_mon_id.as_deref() == Some(id.as_str());
                                if ui.selectable_label(is_selected, name).clicked() && !is_selected
                                {
                                    next_mon = Some(id.clone());
                                }
                            }
                        }
                    });
            });

            if let Some(id) = next_mon {
                let _ = controller.set_monitor(true, Some(id));
            }
        }

        if let Some(warning) = controller.monitor_warning() {
            ui.label(RichText::new(warning).size(10.5).color(COLOR_AMBER));
        }
    });
}

fn render_settings_view(
    ui: &mut Ui,
    controller: &mut AppController,
    params: &DspParams,
    low_power: bool,
    ui_state: &mut StudioUiState,
) {
    let p = widgets::palette(ui.ctx());
    let mut mode = params.mode;
    let mut hum_freq = params.hum_freq;
    let mut changed = false;

    // Audio Engine Card
    card(ui, p.card_border, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        ui.label(
            RichText::new("AUDIO ENGINE")
                .size(10.5)
                .strong()
                .color(p.text_muted),
        );

        let engine_enabled = !low_power;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                ui.label(
                    RichText::new("Full Quality Mode")
                        .size(12.0)
                        .color(if engine_enabled {
                            p.text_primary
                        } else {
                            p.text_muted
                        }),
                );
                let note = if low_power {
                    "Overridden while Low Power is active"
                } else {
                    "Used when Low Power is off"
                };
                ui.label(RichText::new(note).size(10.5).color(p.text_muted));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::segmented_control_a11y(
                    ui,
                    "denoise_mode_seg",
                    &mut mode,
                    &[
                        (
                            DenoiseMode::LowLatency,
                            "Low-Lat",
                            "~10 ms latency · ~206 MB RAM (default)",
                        ),
                        (
                            DenoiseMode::Quality,
                            "Quality",
                            "~30 ms latency · ~58 MB RAM · Higher isolation",
                        ),
                    ],
                    24.0,
                    142.0,
                    engine_enabled,
                ) {
                    changed = true;
                }
            });
        });

        card_divider(ui);

        let hum_enabled = params.hum_cut;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                ui.label(
                    RichText::new("Hum Filter")
                        .size(12.0)
                        .color(if hum_enabled {
                            p.text_primary
                        } else {
                            p.text_muted
                        }),
                );
                ui.label(
                    RichText::new(if hum_enabled {
                        "Mains frequency notch"
                    } else {
                        "Enable Hum Cut to activate"
                    })
                    .size(10.5)
                    .color(p.text_muted),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::segmented_control_a11y(
                    ui,
                    "hum_freq_seg",
                    &mut hum_freq,
                    &[
                        (HumFrequency::Hz60, "60 Hz", "North America mains hum notch"),
                        (HumFrequency::Hz50, "50 Hz", "Europe / Asia mains hum notch"),
                    ],
                    24.0,
                    124.0,
                    hum_enabled,
                ) {
                    changed = true;
                }
            });
        });
    });

    if changed {
        controller.update_profile_params(
            params.cleanup_pct,
            params.hum_cut,
            hum_freq,
            params.voice_boost_pct,
            mode,
        );
    }

    // Advanced Output Routing Card
    let outputs: Vec<(String, String)> = controller
        .outputs()
        .iter()
        .map(|d| (d.id.clone(), d.name.clone()))
        .collect();
    let selected_out_id = controller.selected_output_id().map(str::to_owned);
    let selected_out_name = selected_out_id
        .as_deref()
        .and_then(|id| outputs.iter().find(|(dev_id, _)| dev_id == id))
        .map(|(_, name)| name.as_str())
        .unwrap_or("Not installed");

    let mut next_output: Option<String> = None;
    let mut refresh = false;
    card(ui, p.card_border, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        ui.label(
            RichText::new("ROUTING")
                .size(10.5)
                .strong()
                .color(p.text_muted),
        );
        ui.label(
            RichText::new(
                "Keep set to NoiceCanceller Mic unless routing to another virtual device.",
            )
            .size(10.5)
            .color(p.text_secondary),
        );
        ui.horizontal(|ui| {
            let combo_w = (ui.available_width() - 74.0).max(120.0);
            egui::ComboBox::from_id_salt("output_device_combo")
                .width(combo_w)
                .selected_text(
                    RichText::new(widgets::truncate_end(selected_out_name, 26)).size(11.5),
                )
                .show_ui(ui, |ui| {
                    for (id, name) in &outputs {
                        let is_selected = selected_out_id.as_deref() == Some(id.as_str());
                        if ui.selectable_label(is_selected, name).clicked() && !is_selected {
                            next_output = Some(id.clone());
                        }
                    }
                });
            if widgets::soft_button(ui, "Refresh", p.text_secondary).clicked() {
                refresh = true;
            }
        });
    });

    if let Some(id) = next_output {
        controller.select_output(id);
    }
    if refresh {
        controller.refresh_devices();
    }

    // System Card
    card(ui, p.card_border, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        ui.label(
            RichText::new("SYSTEM")
                .size(10.5)
                .strong()
                .color(p.text_muted),
        );
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Launch at Login")
                    .size(12.0)
                    .color(p.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut login = ui_state.launch_at_login;
                if widgets::pill_toggle_a11y(
                    ui,
                    &mut login,
                    EMERALD,
                    p.toggle_off,
                    Vec2::new(36.0, 20.0),
                    true,
                    "Launch at Login",
                )
                .changed()
                {
                    match platform::set_launch_at_login(login) {
                        Ok(()) => {
                            ui_state.launch_at_login = login;
                            ui_state.launch_login_error = None;
                        }
                        Err(err) => {
                            ui_state.launch_login_error = Some(err);
                        }
                    }
                }
            });
        });
        if let Some(err) = &ui_state.launch_login_error {
            ui.label(RichText::new(err).size(10.5).color(COLOR_AMBER));
        }

        card_divider(ui);

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Global Bypass Shortcut")
                    .size(12.0)
                    .color(p.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(BYPASS_SHORTCUT_LABEL)
                        .monospace()
                        .size(11.5)
                        .color(p.text_secondary),
                );
            });
        });

        card_divider(ui);

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(build_version_full())
                    .size(10.5)
                    .color(p.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("GPLv3").size(10.5).color(p.text_muted));
            });
        });
    });
}

fn engine_telemetry_footer_label(controller: &AppController) -> String {
    let latency_ms = if controller.low_power_active() {
        10
    } else {
        match controller.current_params().mode {
            DenoiseMode::LowLatency => 10,
            DenoiseMode::Quality => 30,
        }
    };
    format!(
        "{} kHz · ~{latency_ms} ms",
        audio_engine::INTERNAL_SAMPLE_RATE / 1000
    )
}

fn render_footer(ui: &mut Ui, controller: &AppController) -> bool {
    let p = widgets::palette(ui.ctx());
    let mut quit_clicked = false;
    ui.add_space(1.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(engine_telemetry_footer_label(controller))
                .monospace()
                .size(10.5)
                .color(p.text_muted),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let quit = ui.add(
                egui::Label::new(RichText::new("Quit ⌘Q").size(10.5).color(p.text_secondary))
                    .sense(egui::Sense::click()),
            );
            if quit.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if quit.clicked() {
                quit_clicked = true;
            }
            ui.label(RichText::new("·").size(10.5).color(p.text_muted));
            ui.label(
                RichText::new(build_version_label())
                    .size(10.5)
                    .color(p.text_muted),
            )
            .on_hover_text(build_version_tooltip());
        });
    });
    quit_clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_db_to_bar_fraction_clamps_range() {
        assert_eq!(meter_db_to_bar_fraction(-60.0), 0.0);
        assert_eq!(meter_db_to_bar_fraction(-96.0), 0.0);
        assert_eq!(meter_db_to_bar_fraction(0.0), 1.0);
        assert_eq!(meter_db_to_bar_fraction(6.0), 1.0);
        assert!((meter_db_to_bar_fraction(-30.0) - 0.5).abs() < 1e-6);
        assert_eq!(meter_db_to_bar_fraction(f32::NAN), 0.0);
        assert_eq!(meter_db_to_bar_fraction(f32::NEG_INFINITY), 0.0);
        assert_eq!(meter_db_to_bar_fraction(f32::INFINITY), 0.0);
    }

    #[test]
    fn status_label_and_color_mapping() {
        let (active_lbl, active_col) = status_label_and_color(&AppStatus::Active);
        let (bypass_lbl, bypass_col) = status_label_and_color(&AppStatus::Bypassed);
        let (missing_lbl, missing_col) = status_label_and_color(&AppStatus::DriverMissing);
        let (err_lbl, err_col) = status_label_and_color(&AppStatus::Error("disconnected".into()));

        assert_eq!(active_lbl, "Active");
        assert_eq!(bypass_lbl, "Bypassed");
        assert_eq!(missing_lbl, "Driver Missing");
        assert_eq!(err_lbl, "Error");

        let labels = [active_lbl, bypass_lbl, missing_lbl, err_lbl];
        for i in 0..labels.len() {
            for j in (i + 1)..labels.len() {
                assert_ne!(labels[i], labels[j]);
            }
        }

        assert_eq!(active_col, COLOR_GREEN);
        assert_eq!(bypass_col, COLOR_AMBER);
        assert_eq!(missing_col, COLOR_RED);
        assert_eq!(err_col, COLOR_RED);
    }

    #[test]
    fn status_subtitle_uses_plain_language_and_blue_for_low_power() {
        let (full_lbl, full_col) = status_subtitle(&AppStatus::Active, false);
        let (lp_lbl, lp_col) = status_subtitle(&AppStatus::Active, true);
        let (byp_lbl, byp_col) = status_subtitle(&AppStatus::Bypassed, true);

        assert_eq!(full_col, COLOR_GREEN);
        assert_eq!(lp_col, COLOR_BLUE);
        assert_eq!(byp_col, COLOR_AMBER);
        assert_eq!(lp_lbl, "Active · Low Power");
        assert!(!lp_lbl.contains("RNNoise"));
        assert!(full_lbl.contains("Active"));
        assert!(byp_lbl.contains("Bypassed"));
    }

    #[test]
    fn tuning_preset_matches_expected_slider_values() {
        assert_eq!(
            TuningPreset::from_params(35.0, 10.0),
            Some(TuningPreset::Natural)
        );
        assert_eq!(
            TuningPreset::from_params(65.0, 20.0),
            Some(TuningPreset::Balanced)
        );
        assert_eq!(
            TuningPreset::from_params(85.0, 40.0),
            Some(TuningPreset::Studio)
        );
        assert_eq!(TuningPreset::from_params(50.0, 25.0), None);
    }

    #[test]
    fn pick_default_monitor_id_prefers_prior_then_os_default_then_first() {
        let candidates = vec![
            ("out-a".to_owned(), "Speaker A".to_owned(), false),
            ("out-b".to_owned(), "Headphones".to_owned(), true),
            ("out-c".to_owned(), "Display".to_owned(), false),
        ];

        assert_eq!(
            pick_default_monitor_id(Some("out-c"), &candidates).as_deref(),
            Some("out-c")
        );
        assert_eq!(
            pick_default_monitor_id(Some("gone"), &candidates).as_deref(),
            Some("out-b")
        );
        assert_eq!(
            pick_default_monitor_id(None, &candidates).as_deref(),
            Some("out-b")
        );

        let no_default = vec![
            ("out-x".to_owned(), "Speaker X".to_owned(), false),
            ("out-y".to_owned(), "Speaker Y".to_owned(), false),
        ];
        assert_eq!(
            pick_default_monitor_id(None, &no_default).as_deref(),
            Some("out-x")
        );
        assert_eq!(pick_default_monitor_id(None, &[]), None);
    }

    #[test]
    fn input_combo_label_reflects_default_follow_mode() {
        let inputs = vec![
            ("in-1".to_owned(), "MacBook Mic".to_owned(), true),
            ("in-2".to_owned(), "Studio Mic".to_owned(), false),
        ];

        assert_eq!(
            input_combo_label(true, Some("in-1"), &inputs),
            "Default (MacBook Mic)"
        );
        assert_eq!(
            input_combo_label(true, None, &[]),
            "Default (No microphone)"
        );
        assert_eq!(
            input_combo_label(false, Some("in-2"), &inputs),
            "Studio Mic"
        );
        assert_eq!(input_combo_label(false, None, &inputs), "No microphone");
    }

    #[test]
    fn build_version_label_includes_version_and_build_number() {
        let label = build_version_label();
        assert!(label.contains(env!("CARGO_PKG_VERSION")));
        assert!(label.contains(env!("BUILD_NUMBER")));
        assert!(build_version_full().contains(env!("BUILD_GIT_SHA")));
    }
}
