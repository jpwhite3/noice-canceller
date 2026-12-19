//! Studio Control Center popover UI for NoiceCanceller.

use std::time::Instant;

use audio_engine::branding;
use audio_engine::params::{DenoiseMode, HumFrequency, MeterSnapshot, SharedMeters};
use egui::{Color32, RichText, Ui, Vec2};

use crate::controller::{AppController, AppStatus};
use crate::hotkey::BYPASS_SHORTCUT_LABEL;
use crate::widgets::{
    self, card, card_divider, AMBER, AMBER_BORDER, BLUE, CARD_BORDER, EMERALD, EMERALD_BRIGHT, RED,
    RED_BORDER, SLATE_INPUT, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

/// Default popover window width in logical points.
pub const WINDOW_WIDTH: f32 = 360.0;

/// Default popover window height in logical points.
pub const WINDOW_HEIGHT: f32 = 516.0;

/// Formatted version/build string shown in the popover footer.
pub fn build_version_label() -> String {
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

const COLOR_GREEN: Color32 = EMERALD_BRIGHT;
const COLOR_BLUE: Color32 = BLUE;
const COLOR_AMBER: Color32 = AMBER;
const COLOR_RED: Color32 = RED;

/// Ephemeral UI animation state (meter ballistics and hotkey pulse).
pub struct StudioUiState {
    in_meter: widgets::MeterBallistics,
    out_meter: widgets::MeterBallistics,
    hotkey_pulse: f32,
    last_frame: Instant,
}

impl Default for StudioUiState {
    fn default() -> Self {
        Self {
            in_meter: widgets::MeterBallistics::default(),
            out_meter: widgets::MeterBallistics::default(),
            hotkey_pulse: 0.0,
            last_frame: Instant::now(),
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
///
/// Non-finite inputs return `0.0`.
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
        (AppStatus::Active, true) => ("Active · Low Power (RNNoise)", COLOR_BLUE),
        (AppStatus::Active, false) => ("Active · Cleaning audio", COLOR_GREEN),
        (AppStatus::Bypassed, _) => ("Bypassed · Raw mic audio", COLOR_AMBER),
        (AppStatus::DriverMissing, _) => ("Virtual mic driver not installed", COLOR_AMBER),
        (AppStatus::Error(_), _) => ("Audio device error", COLOR_RED),
    }
}

/// Renders the popover with default ephemeral UI state.
pub fn render_popover(ui: &mut Ui, controller: &mut AppController) -> bool {
    let mut state = StudioUiState::default();
    render_popover_with_state(ui, controller, &mut state)
}

/// Renders the Studio Control Center popover with smooth animated meters and keycap feedback.
///
/// Returns `true` if the user clicked the Quit action in the footer.
pub fn render_popover_with_state(
    ui: &mut Ui,
    controller: &mut AppController,
    ui_state: &mut StudioUiState,
) -> bool {
    let status = controller.status();
    let params = controller.current_params();
    let meters = controller.meters();
    let low_power = controller.low_power_active();
    ui_state.advance(meters);

    let mut quit_clicked = false;

    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 10.0);

            render_hero_header(
                ui,
                controller,
                &status,
                params.bypass,
                low_power,
                ui_state.hotkey_pulse,
            );

            render_status_banners(ui, controller, &status);

            render_io_card(ui, controller, &status, low_power, ui_state);

            render_processing_card(ui, controller, &params, low_power);

            render_monitor_card(ui, controller);

            quit_clicked = render_footer(ui, controller);
        });

    quit_clicked
}

fn render_hero_header(
    ui: &mut Ui,
    controller: &mut AppController,
    status: &AppStatus,
    bypass: bool,
    low_power: bool,
    hotkey_pulse: f32,
) {
    let (subtitle, color) = status_subtitle(status, low_power);
    let active_toggle_color = if low_power { BLUE } else { EMERALD };

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
            ui.label(
                RichText::new(branding::APP_NAME)
                    .size(16.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                ui.label(RichText::new("●").size(9.0).color(color));
                ui.label(RichText::new(subtitle).size(11.5).color(color));
            });
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            let mut active = !bypass;
            let toggle = widgets::pill_toggle(
                ui,
                &mut active,
                active_toggle_color,
                AMBER.gamma_multiply(0.55),
                Vec2::new(42.0, 24.0),
            )
            .on_hover_text(if bypass {
                "Resume noise cleanup"
            } else {
                "Bypass noise cleanup"
            });
            if toggle.changed() {
                controller.set_bypass(!active);
            }

            widgets::keycap(ui, BYPASS_SHORTCUT_LABEL, hotkey_pulse);
        });
    });
}

fn render_status_banners(ui: &mut Ui, controller: &mut AppController, status: &AppStatus) {
    if let AppStatus::Error(msg) = status {
        card(ui, RED_BORDER, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            ui.label(RichText::new(msg).size(11.5).color(COLOR_RED));
            ui.horizontal(|ui| {
                if widgets::soft_button(ui, "Retry", COLOR_RED).clicked() {
                    controller.retry_session();
                }
                if widgets::soft_button(ui, "Refresh", TEXT_SECONDARY).clicked() {
                    controller.refresh_devices();
                }
            });
        });
    }

    if let Some(warning) = controller.model_warning().map(str::to_owned) {
        card(ui, AMBER_BORDER, |ui| {
            ui.label(RichText::new(warning).size(11.0).color(COLOR_AMBER));
        });
    }

    if let Some(save_err) = controller.last_save_error().map(str::to_owned) {
        card(ui, AMBER_BORDER, |ui| {
            ui.label(
                RichText::new(format!("Profile save failed: {save_err}"))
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
    ui_state: &StudioUiState,
) {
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
    let default_option_label = inputs
        .iter()
        .find(|(_, _, is_default)| *is_default)
        .or_else(|| inputs.first())
        .map(|(_, name, _)| format!("System Default ({name})"))
        .unwrap_or_else(|| "System Default".to_owned());

    let selected_out_id = controller.selected_output_id().map(str::to_owned);
    let selected_out_name = selected_out_id
        .as_deref()
        .and_then(|id| outputs.iter().find(|(dev_id, _)| dev_id == id))
        .map(|(_, name)| name.as_str())
        .unwrap_or("Driver Missing");

    let driver_missing = matches!(status, AppStatus::DriverMissing);
    let out_accent = match (status, low_power) {
        (AppStatus::Active, true) => BLUE,
        (AppStatus::Active, false) => EMERALD_BRIGHT,
        (AppStatus::Bypassed, _) => AMBER,
        (AppStatus::DriverMissing | AppStatus::Error(_), _) => SLATE_INPUT,
    };

    let mut next_input: Option<InputChoice> = None;
    let mut next_output: Option<String> = None;
    let mut refresh_clicked = false;

    let border = if driver_missing {
        AMBER_BORDER
    } else {
        CARD_BORDER
    };

    card(ui, border, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

        // Input row + live meter
        ui.horizontal(|ui| {
            ui.add_sized(
                [30.0, 18.0],
                egui::Label::new(
                    RichText::new("IN")
                        .monospace()
                        .size(10.5)
                        .strong()
                        .color(TEXT_MUTED),
                ),
            );
            let combo_w = (ui.available_width()).max(120.0);
            egui::ComboBox::from_id_salt("input_device_combo")
                .width(combo_w)
                .selected_text(RichText::new(selected_in_label).size(12.0))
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

        ui.horizontal(|ui| {
            ui.add_space(36.0);
            widgets::draw_studio_meter(
                ui,
                ui_state.in_meter.rms_db,
                ui_state.in_meter.peak_hold_db,
                SLATE_INPUT,
                meter_db_to_bar_fraction,
            );
        });

        ui.add_space(1.0);
        card_divider(ui);
        ui.add_space(1.0);

        // Output row + live meter
        ui.horizontal(|ui| {
            ui.add_sized(
                [30.0, 18.0],
                egui::Label::new(
                    RichText::new("OUT")
                        .monospace()
                        .size(10.5)
                        .strong()
                        .color(if driver_missing { AMBER } else { TEXT_MUTED }),
                ),
            );
            let combo_w = (ui.available_width()).max(120.0);
            egui::ComboBox::from_id_salt("output_device_combo")
                .width(combo_w)
                .selected_text(
                    RichText::new(selected_out_name)
                        .size(12.0)
                        .color(if driver_missing { AMBER } else { TEXT_PRIMARY }),
                )
                .show_ui(ui, |ui| {
                    if outputs.is_empty() {
                        ui.label(RichText::new("No output devices").weak());
                    } else {
                        for (id, name) in &outputs {
                            let is_selected = selected_out_id.as_deref() == Some(id.as_str());
                            if ui.selectable_label(is_selected, name).clicked() && !is_selected {
                                next_output = Some(id.clone());
                            }
                        }
                    }
                });
        });

        ui.horizontal(|ui| {
            ui.add_space(36.0);
            widgets::draw_studio_meter(
                ui,
                ui_state.out_meter.rms_db,
                ui_state.out_meter.peak_hold_db,
                out_accent,
                meter_db_to_bar_fraction,
            );
        });

        if driver_missing {
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Run ./driver-macos/install.sh to install virtual mic")
                        .size(10.5)
                        .color(AMBER),
                );
                if widgets::soft_button(ui, "Refresh", AMBER).clicked() {
                    refresh_clicked = true;
                }
            });
        }
    });

    if let Some(choice) = next_input {
        match choice {
            InputChoice::Default => controller.select_default_input(),
            InputChoice::Specific(id) => controller.select_input(id),
        }
    }
    if let Some(id) = next_output {
        controller.select_output(id);
    }
    if refresh_clicked {
        controller.refresh_devices();
    }
}

fn render_processing_card(
    ui: &mut Ui,
    controller: &mut AppController,
    params: &audio_engine::params::DspParams,
    low_power: bool,
) {
    let mut cleanup_pct = params.cleanup_pct;
    let mut hum_cut = params.hum_cut;
    let mut hum_freq = params.hum_freq;
    let mut voice_boost_pct = params.voice_boost_pct;
    let mut mode = params.mode;
    let mut changed = false;

    let accent = if params.bypass {
        SLATE_INPUT
    } else if low_power {
        BLUE
    } else {
        EMERALD
    };

    card(ui, CARD_BORDER, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);

        // Noise Cleanup slider
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Noise Cleanup")
                    .size(12.5)
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{cleanup_pct:.0}%"))
                        .monospace()
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                );
            });
        });
        if widgets::capsule_slider(ui, "cleanup_slider", &mut cleanup_pct, 0.0, 100.0, accent)
            .changed()
        {
            changed = true;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Subtle").size(10.0).color(TEXT_MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("Strong").size(10.0).color(TEXT_MUTED));
            });
        });

        ui.add_space(4.0);

        // Voice Boost slider
        ui.horizontal(|ui| {
            ui.label(RichText::new("Voice Boost").size(12.5).color(TEXT_PRIMARY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{voice_boost_pct:.0}%"))
                        .monospace()
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                );
            });
        });
        if widgets::capsule_slider(
            ui,
            "voice_boost_slider",
            &mut voice_boost_pct,
            0.0,
            100.0,
            accent,
        )
        .changed()
        {
            changed = true;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Natural").size(10.0).color(TEXT_MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("Closer").size(10.0).color(TEXT_MUTED));
            });
        });

        ui.add_space(3.0);
        card_divider(ui);
        ui.add_space(3.0);

        // Hum Cut row (segmented 60/50 Hz + pill toggle)
        ui.horizontal(|ui| {
            ui.label(RichText::new("Hum Cut").size(12.5).color(TEXT_PRIMARY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                if widgets::pill_toggle(
                    ui,
                    &mut hum_cut,
                    accent,
                    Color32::from_rgb(0x28, 0x33, 0x45),
                    Vec2::new(36.0, 20.0),
                )
                .changed()
                {
                    changed = true;
                }
                if widgets::segmented_control(
                    ui,
                    "hum_freq_seg",
                    &mut hum_freq,
                    &[
                        (HumFrequency::Hz60, "60 Hz", "North America mains hum notch"),
                        (HumFrequency::Hz50, "50 Hz", "Europe/Asia mains hum notch"),
                    ],
                    24.0,
                    114.0,
                ) {
                    changed = true;
                }
            });
        });

        ui.add_space(3.0);

        // Mode row (macOS segmented control with real benchmark tooltips)
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mode").size(12.5).color(TEXT_PRIMARY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::segmented_control(
                    ui,
                    "denoise_mode_seg",
                    &mut mode,
                    &[
                        (
                            DenoiseMode::LowLatency,
                            "Low-Lat",
                            "~10 ms · ~206 MB RAM · Lowest latency (default)",
                        ),
                        (
                            DenoiseMode::Quality,
                            "Quality",
                            "~30 ms · ~58 MB RAM · Higher cleanup quality",
                        ),
                    ],
                    24.0,
                    158.0,
                ) {
                    changed = true;
                }
            });
        });

        ui.add_space(3.0);
        card_divider(ui);
        ui.add_space(3.0);

        // Low Power Mode toggle (always accessible on demand; auto-enables on battery).
        let mut lp_enabled = low_power;
        let on_battery = controller.on_battery();
        let is_auto = controller.low_power_is_auto();
        let lp_subtitle = match (lp_enabled, on_battery, is_auto) {
            (true, true, true) => "RNNoise · Auto (on battery)",
            (true, _, false) => "RNNoise · Manual",
            (false, false, true) => "Auto on battery · RNNoise",
            _ => "DeepFilterNet3 · Manual",
        };
        let lp_tooltip = "Switches to lightweight RNNoise (~0.6% CPU, ~0.3 MB RAM, 10 ms latency). Automatically turns ON when running on battery.";

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                ui.label(RichText::new("Low Power").size(12.5).color(TEXT_PRIMARY));
                ui.label(RichText::new(lp_subtitle).size(10.0).color(if lp_enabled {
                    BLUE
                } else {
                    TEXT_MUTED
                }));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let toggle = widgets::pill_toggle(
                    ui,
                    &mut lp_enabled,
                    BLUE,
                    Color32::from_rgb(0x28, 0x33, 0x45),
                    Vec2::new(36.0, 20.0),
                )
                .on_hover_text(lp_tooltip);
                if toggle.changed() {
                    controller.toggle_low_power();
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

    let border = if monitor_on || has_warning {
        AMBER_BORDER
    } else {
        CARD_BORDER
    };

    card(ui, border, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                ui.label(RichText::new("Monitor").size(12.5).color(TEXT_PRIMARY));
                ui.label(
                    RichText::new("Headphones only · live A/B")
                        .size(10.0)
                        .color(TEXT_MUTED),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::pill_toggle(
                    ui,
                    &mut monitor_on,
                    AMBER,
                    Color32::from_rgb(0x28, 0x33, 0x45),
                    Vec2::new(36.0, 20.0),
                )
                .changed()
                {
                    if monitor_on {
                        // Reuse prior selection if still valid, otherwise prefer OS default output.
                        let target =
                            pick_default_monitor_id(current_mon_id.as_deref(), &monitor_candidates);
                        let _ = controller.set_monitor(true, target);
                    } else {
                        // Preserve the user's playback dropdown selection when toggling OFF.
                        let _ = controller.set_monitor(false, current_mon_id.clone());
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
                ui.label(RichText::new("Playback").size(11.5).color(TEXT_SECONDARY));
                let combo_w = (ui.available_width()).max(120.0);
                egui::ComboBox::from_id_salt("monitor_device_combo")
                    .width(combo_w)
                    .selected_text(RichText::new(selected_mon_name).size(11.5))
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

fn active_profile_footer_label(controller: &AppController) -> String {
    let profile_name = controller
        .selected_input_id()
        .and_then(|id| controller.inputs().iter().find(|d| d.id == id))
        .map(|d| d.name.as_str())
        .unwrap_or("None");
    let prefix = if controller.follow_default_input() {
        "Auto"
    } else {
        "Pinned"
    };
    format!("{prefix} · {profile_name}")
}

fn render_footer(ui: &mut Ui, controller: &AppController) -> bool {
    let mut quit_clicked = false;
    ui.add_space(1.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(active_profile_footer_label(controller))
                .size(10.0)
                .color(TEXT_MUTED),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            ui.label(
                RichText::new(build_version_label())
                    .size(10.0)
                    .color(TEXT_MUTED),
            )
            .on_hover_text(build_version_tooltip());
            ui.label(RichText::new("·").size(10.0).color(TEXT_MUTED));
            let quit = ui.add(
                egui::Label::new(RichText::new("Quit").size(10.0).color(TEXT_SECONDARY))
                    .sense(egui::Sense::click()),
            );
            if quit.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if quit.clicked() {
                quit_clicked = true;
            }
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

        // All four status labels must be distinct.
        let labels = [active_lbl, bypass_lbl, missing_lbl, err_lbl];
        for i in 0..labels.len() {
            for j in (i + 1)..labels.len() {
                assert_ne!(labels[i], labels[j]);
            }
        }

        // Active (green), Bypassed (amber), and Error/DriverMissing (red).
        assert_eq!(active_col, COLOR_GREEN);
        assert_eq!(bypass_col, COLOR_AMBER);
        assert_eq!(missing_col, COLOR_RED);
        assert_eq!(err_col, COLOR_RED);
    }

    #[test]
    fn status_subtitle_uses_blue_for_low_power_and_amber_for_bypassed() {
        let (full_lbl, full_col) = status_subtitle(&AppStatus::Active, false);
        let (lp_lbl, lp_col) = status_subtitle(&AppStatus::Active, true);
        let (byp_lbl, byp_col) = status_subtitle(&AppStatus::Bypassed, true);

        assert_eq!(full_col, COLOR_GREEN);
        assert_eq!(lp_col, COLOR_BLUE);
        assert_eq!(byp_col, COLOR_AMBER);
        assert_ne!(full_col, lp_col);
        assert_ne!(lp_col, byp_col);
        assert!(full_lbl.contains("Active"));
        assert!(lp_lbl.contains("Low Power"));
        assert!(byp_lbl.contains("Bypassed"));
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
    fn build_version_label_includes_version_number_and_sha() {
        let label = build_version_label();
        assert!(label.contains(env!("CARGO_PKG_VERSION")));
        assert!(label.contains(&format!("+{}", env!("BUILD_NUMBER"))));
        assert!(label.contains(env!("BUILD_GIT_SHA")));
    }
}
