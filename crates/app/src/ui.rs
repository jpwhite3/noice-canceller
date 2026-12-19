//! Compact `egui` popover control panel UI for NoiceCanceller.

use audio_engine::params::{DenoiseMode, HumFrequency, MeterSnapshot, SharedMeters};
use egui::{Color32, CornerRadius, Rect, RichText, Sense, Stroke, Vec2};

use crate::controller::{AppController, AppStatus};

/// Default popover window width in logical points.
pub const WINDOW_WIDTH: f32 = 340.0;

/// Default popover window height in logical points.
pub const WINDOW_HEIGHT: f32 = 412.0;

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

const COLOR_GREEN: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
const COLOR_AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
const COLOR_RED: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);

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

/// Renders the NoiceCanceller popover control panel against `controller`.
///
/// Returns `true` if the user clicked the Quit button in the footer.
pub fn render_popover(ui: &mut egui::Ui, controller: &mut AppController) -> bool {
    let status = controller.status();
    let params = controller.current_params();
    let meters = controller.meters();
    let mut quit_clicked = false;

    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

            render_top_bar(ui, controller, &status, params.bypass);
            ui.separator();

            render_status_banners(ui, controller, &status);

            render_device_selectors(ui, controller, &status);
            render_meters(ui, meters);
            ui.separator();

            render_dsp_controls(ui, controller, &params);
            ui.separator();

            render_monitor_controls(ui, controller);
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if ui.small_button("Quit").clicked() {
                    quit_clicked = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(build_version_label()).small().weak())
                        .on_hover_text(build_version_tooltip());
                });
            });
        });

    quit_clicked
}

fn render_top_bar(
    ui: &mut egui::Ui,
    controller: &mut AppController,
    status: &AppStatus,
    bypass: bool,
) {
    let (label, color) = status_label_and_color(status);

    ui.horizontal(|ui| {
        ui.label(RichText::new("●").color(color).size(13.0));
        ui.label(RichText::new(label).strong().color(color));

        ui.add_space(6.0);
        let btn_text = if bypass { "Resume" } else { "Bypass" };
        let btn = egui::Button::new(btn_text).selected(bypass);
        if ui
            .add(btn)
            .on_hover_text(format!(
                "Toggle bypass ({})",
                crate::hotkey::BYPASS_SHORTCUT_LABEL
            ))
            .clicked()
        {
            controller.set_bypass(!bypass);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new("Profile: Auto").small().weak());
        });
    });
}

fn render_status_banners(ui: &mut egui::Ui, controller: &mut AppController, status: &AppStatus) {
    if let AppStatus::Error(msg) = status {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(msg).small().color(COLOR_RED));
        });
        ui.horizontal(|ui| {
            if ui.small_button("Retry").clicked() {
                controller.retry_session();
            }
            if ui.small_button("Refresh").clicked() {
                controller.refresh_devices();
            }
        });
    }

    if let Some(warning) = controller.model_warning() {
        ui.label(RichText::new(warning).small().color(COLOR_AMBER));
    }

    if let Some(save_err) = controller.last_save_error() {
        ui.label(
            RichText::new(format!("Profile save failed: {save_err}"))
                .small()
                .color(COLOR_AMBER),
        );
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

fn render_device_selectors(ui: &mut egui::Ui, controller: &mut AppController, status: &AppStatus) {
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

    let mut next_input: Option<InputChoice> = None;
    let mut next_output: Option<String> = None;

    egui::Grid::new("device_selectors_grid")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label("Input:");
            egui::ComboBox::from_id_salt("input_device_combo")
                .width(228.0)
                .selected_text(selected_in_label)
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
            ui.end_row();

            let selected_out_id = controller.selected_output_id().map(str::to_owned);
            let selected_out_name = selected_out_id
                .as_deref()
                .and_then(|id| outputs.iter().find(|(dev_id, _)| dev_id == id))
                .map(|(_, name)| name.as_str())
                .unwrap_or("Driver Missing");

            ui.label("Output:");
            egui::ComboBox::from_id_salt("output_device_combo")
                .width(228.0)
                .selected_text(selected_out_name)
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
            ui.end_row();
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

    if matches!(status, AppStatus::DriverMissing) {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Virtual mic driver not found. Run ./driver-macos/install.sh")
                    .small()
                    .color(COLOR_AMBER),
            );
            if ui.small_button("Refresh").clicked() {
                controller.refresh_devices();
            }
        });
    }
}

fn render_meters(ui: &mut egui::Ui, meters: MeterSnapshot) {
    let in_rms_db = SharedMeters::linear_to_db(meters.input_rms);
    let in_peak_db = SharedMeters::linear_to_db(meters.input_peak);
    let out_rms_db = SharedMeters::linear_to_db(meters.output_rms);
    let out_peak_db = SharedMeters::linear_to_db(meters.output_peak);

    egui::Grid::new("level_meters_grid")
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            ui.label("Input level:");
            draw_level_bar(ui, in_rms_db, in_peak_db);
            ui.end_row();

            ui.label("Output level:");
            draw_level_bar(ui, out_rms_db, out_peak_db);
            ui.end_row();
        });
}

fn draw_level_bar(ui: &mut egui::Ui, rms_db: f32, peak_db: f32) {
    let bar_size = Vec2::new(210.0, 11.0);
    let (rect, _resp) = ui.allocate_exact_size(bar_size, Sense::hover());
    let painter = ui.painter_at(rect);

    let radius = CornerRadius::same(3);
    painter.rect_filled(rect, radius, ui.visuals().extreme_bg_color);

    let rms_frac = meter_db_to_bar_fraction(rms_db);
    if rms_frac > 0.0 {
        let fill_color = if rms_db >= -3.0 {
            COLOR_RED
        } else if rms_db >= -12.0 {
            COLOR_AMBER
        } else {
            COLOR_GREEN
        };
        let fill_rect =
            Rect::from_min_size(rect.min, Vec2::new(rect.width() * rms_frac, rect.height()));
        painter.rect_filled(fill_rect, radius, fill_color);
    }

    let peak_frac = meter_db_to_bar_fraction(peak_db);
    if peak_frac > 0.0 {
        let peak_x = rect.left() + rect.width() * peak_frac;
        let peak_color = if peak_db >= -1.0 {
            COLOR_RED
        } else {
            Color32::from_white_alpha(200)
        };
        painter.line_segment(
            [
                egui::pos2(peak_x, rect.top() + 1.0),
                egui::pos2(peak_x, rect.bottom() - 1.0),
            ],
            Stroke::new(1.5, peak_color),
        );
    }

    painter.rect_stroke(
        rect,
        radius,
        ui.visuals().widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
}

fn render_dsp_controls(
    ui: &mut egui::Ui,
    controller: &mut AppController,
    params: &audio_engine::params::DspParams,
) {
    let mut cleanup_pct = params.cleanup_pct;
    let mut hum_cut = params.hum_cut;
    let mut hum_freq = params.hum_freq;
    let mut voice_boost_pct = params.voice_boost_pct;
    let mut mode = params.mode;
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.label("Noise Cleanup");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(format!("{cleanup_pct:.0}%")).monospace());
        });
    });
    if ui
        .add(
            egui::Slider::new(&mut cleanup_pct, 0.0..=100.0)
                .show_value(false)
                .step_by(1.0),
        )
        .changed()
    {
        changed = true;
    }

    ui.horizontal(|ui| {
        let hum_label = match hum_freq {
            HumFrequency::Hz60 => "Hum Cut (60Hz)",
            HumFrequency::Hz50 => "Hum Cut (50Hz)",
        };
        if ui.checkbox(&mut hum_cut, hum_label).changed() {
            changed = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .selectable_label(hum_freq == HumFrequency::Hz50, "50 Hz")
                .clicked()
                && hum_freq != HumFrequency::Hz50
            {
                hum_freq = HumFrequency::Hz50;
                changed = true;
            }
            if ui
                .selectable_label(hum_freq == HumFrequency::Hz60, "60 Hz")
                .clicked()
                && hum_freq != HumFrequency::Hz60
            {
                hum_freq = HumFrequency::Hz60;
                changed = true;
            }
        });
    });

    ui.horizontal(|ui| {
        ui.label("Voice Boost");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(format!("{voice_boost_pct:.0}%")).monospace());
        });
    });
    if ui
        .add(
            egui::Slider::new(&mut voice_boost_pct, 0.0..=100.0)
                .show_value(false)
                .step_by(1.0),
        )
        .changed()
    {
        changed = true;
    }

    ui.horizontal(|ui| {
        ui.label("Mode:");
        if ui
            .radio_value(&mut mode, DenoiseMode::Quality, "Quality")
            .changed()
        {
            changed = true;
        }
        if ui
            .radio_value(&mut mode, DenoiseMode::LowLatency, "Low-Latency")
            .changed()
        {
            changed = true;
        }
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

fn render_monitor_controls(ui: &mut egui::Ui, controller: &mut AppController) {
    let selected_output_id = controller.selected_output_id().map(str::to_owned);
    let monitor_candidates: Vec<(String, String, bool)> = controller
        .outputs()
        .iter()
        .filter(|d| selected_output_id.as_deref() != Some(d.id.as_str()))
        .map(|d| (d.id.clone(), d.name.clone(), d.is_default))
        .collect();

    let mut monitor_on = controller.monitor_enabled();
    let current_mon_id = controller.monitor_device_id().map(str::to_owned);

    if ui
        .checkbox(&mut monitor_on, "Monitor (headphones only)")
        .changed()
    {
        if monitor_on {
            // Reuse prior selection if still valid, otherwise prefer OS default output.
            let target = pick_default_monitor_id(current_mon_id.as_deref(), &monitor_candidates);
            let _ = controller.set_monitor(true, target);
        } else {
            // Preserve the user's playback dropdown selection when toggling OFF.
            let _ = controller.set_monitor(false, current_mon_id.clone());
        }
    }

    if controller.monitor_enabled() {
        ui.label(
            RichText::new("Use headphones to prevent speaker feedback loops.")
                .small()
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
            ui.label("Playback:");
            egui::ComboBox::from_id_salt("monitor_device_combo")
                .width(214.0)
                .selected_text(selected_mon_name)
                .show_ui(ui, |ui| {
                    if monitor_candidates.is_empty() {
                        ui.label(RichText::new("No other output devices").weak());
                    } else {
                        for (id, name, _) in &monitor_candidates {
                            let is_selected = selected_mon_id.as_deref() == Some(id.as_str());
                            if ui.selectable_label(is_selected, name).clicked() && !is_selected {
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
        ui.label(RichText::new(warning).small().color(COLOR_AMBER));
    }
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
