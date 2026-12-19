//! Desktop menu-bar application entry point for NoiceCanceller.

pub mod controller;
pub mod hotkey;
pub mod profiles;
pub mod tray;
pub mod ui;
pub mod widgets;

use std::time::Duration;

use audio_engine::branding;
use eframe::egui;

use crate::controller::AppController;
use crate::hotkey::BypassHotkey;
use crate::profiles::ProfileStore;
use crate::tray::{TrayEvent, TrayHandle};

const VISIBLE_POLL_INTERVAL: Duration = Duration::from_millis(16);
const HIDDEN_POLL_INTERVAL: Duration = Duration::from_millis(120);

struct NoiceCancellerApp {
    controller: AppController,
    ui_state: ui::StudioUiState,
    tray: Option<TrayHandle>,
    tray_init_attempted: bool,
    tray_error: Option<String>,
    bypass_hotkey: Option<BypassHotkey>,
    hotkey_init_attempted: bool,
    hotkey_error: Option<String>,
    window_visible: bool,
    quitting: bool,
}

impl NoiceCancellerApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        widgets::apply_studio_theme(&cc.egui_ctx);
        let controller = AppController::new(ProfileStore::default_path());
        Self {
            controller,
            ui_state: ui::StudioUiState::default(),
            tray: None,
            tray_init_attempted: false,
            tray_error: None,
            bypass_hotkey: None,
            hotkey_init_attempted: false,
            hotkey_error: None,
            window_visible: true,
            quitting: false,
        }
    }

    fn ensure_hotkey(&mut self) {
        if self.hotkey_init_attempted {
            return;
        }
        self.hotkey_init_attempted = true;
        match BypassHotkey::register() {
            Ok(hotkey) => self.bypass_hotkey = Some(hotkey),
            Err(err) => self.hotkey_error = Some(err),
        }
    }

    fn ensure_tray(&mut self) {
        if self.tray_init_attempted {
            return;
        }
        self.tray_init_attempted = true;
        match TrayHandle::new(self.controller.status()) {
            Ok(handle) => self.tray = Some(handle),
            Err(err) => {
                self.tray_error = Some(err);
                self.window_visible = true;
            }
        }
    }

    fn handle_tray_events(&mut self, ctx: &egui::Context) {
        let Some(tray) = self.tray.as_ref() else {
            return;
        };
        let events = tray.poll_events();
        for event in events {
            match event {
                TrayEvent::ToggleWindow => {
                    self.window_visible = !self.window_visible;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(self.window_visible));
                    if self.window_visible {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                }
                TrayEvent::ToggleBypass => {
                    let next_bypass = !self.controller.current_params().bypass;
                    self.controller.set_bypass(next_bypass);
                }
                TrayEvent::Quit => {
                    self.quitting = true;
                    self.controller.flush_save();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }
}

impl eframe::App for NoiceCancellerApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // On macOS, tray-icon and global-hotkey must initialize on the main thread after startup.
        self.ensure_tray();
        self.ensure_hotkey();

        self.controller.tick();
        self.handle_tray_events(ctx);

        if self
            .bypass_hotkey
            .as_ref()
            .is_some_and(BypassHotkey::poll_toggled)
        {
            let next_bypass = !self.controller.current_params().bypass;
            self.controller.set_bypass(next_bypass);
            self.ui_state.trigger_hotkey_pulse();
        }

        if let Some(tray) = self.tray.as_mut() {
            tray.update_status(self.controller.status());
        }

        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.quitting && self.tray.is_some() {
                self.window_visible = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                self.controller.flush_save();
            }
        }

        let interval = if self.window_visible {
            VISIBLE_POLL_INTERVAL
        } else {
            HIDDEN_POLL_INTERVAL
        };
        ctx.request_repaint_after(interval);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let panel_frame = egui::Frame::central_panel(&ui.ctx().global_style())
            .fill(widgets::CANVAS)
            .inner_margin(egui::Margin::symmetric(14, 12));

        egui::CentralPanel::default()
            .frame(panel_frame)
            .show(ui, |ui| {
                if let Some(err) = &self.tray_error {
                    ui.label(
                        egui::RichText::new(format!("Tray unavailable: {err}"))
                            .small()
                            .color(widgets::RED),
                    );
                    ui.add_space(4.0);
                }
                if let Some(err) = &self.hotkey_error {
                    ui.label(
                        egui::RichText::new(format!("Shortcut unavailable: {err}"))
                            .small()
                            .color(widgets::AMBER),
                    );
                    ui.add_space(4.0);
                }
                if ui::render_popover_with_state(ui, &mut self.controller, &mut self.ui_state) {
                    self.quitting = true;
                    self.controller.flush_save();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
    }

    fn on_exit(&mut self) {
        self.controller.flush_save();
    }
}

fn main() -> eframe::Result<()> {
    // Do not install a global `log` subscriber: `deep-filter-rt` logs internally on the audio thread.
    let viewport = egui::ViewportBuilder::default()
        .with_title(branding::APP_NAME)
        .with_app_id(branding::APP_BUNDLE_ID)
        .with_inner_size([ui::WINDOW_WIDTH, ui::WINDOW_HEIGHT])
        .with_resizable(false)
        .with_minimize_button(false)
        .with_maximize_button(false)
        .with_always_on_top()
        .with_visible(true);

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        branding::APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(NoiceCancellerApp::new(cc)))),
    )
}
