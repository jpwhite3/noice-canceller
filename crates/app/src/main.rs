//! Desktop menu-bar application entry point for NoiceCanceller.

pub mod controller;
pub mod hotkey;
pub mod hud;
pub mod power;
pub mod profiles;
pub mod tray;
pub mod ui;
pub mod widgets;

use std::time::{Duration, Instant};

use audio_engine::branding;
use eframe::egui;

use crate::controller::AppController;
use crate::hotkey::BypassHotkey;
use crate::hud::BypassHud;
use crate::profiles::ProfileStore;
use crate::tray::{popover_origin_at_cursor, TrayEvent, TrayHandle};

const HUD_ANIM_INTERVAL: Duration = Duration::from_millis(16);
const VISIBLE_POLL_INTERVAL_AC: Duration = Duration::from_millis(25);
const VISIBLE_POLL_INTERVAL_LOW_POWER: Duration = Duration::from_millis(33);
const HIDDEN_POLL_INTERVAL_AC: Duration = Duration::from_millis(250);
const HIDDEN_POLL_INTERVAL_LOW_POWER: Duration = Duration::from_millis(500);
const AUTO_HIDE_GRACE: Duration = Duration::from_millis(250);
const REOPEN_SUPPRESS_WINDOW: Duration = Duration::from_millis(250);

struct NoiceCancellerApp {
    controller: AppController,
    ui_state: ui::StudioUiState,
    tray: Option<TrayHandle>,
    tray_init_attempted: bool,
    tray_error: Option<String>,
    bypass_hotkey: Option<BypassHotkey>,
    hotkey_init_attempted: bool,
    hotkey_error: Option<String>,
    hud: Option<BypassHud>,
    hud_init_attempted: bool,
    last_bypass: bool,
    last_low_power: bool,
    window_visible: bool,
    initial_hide_pending: bool,
    opened_at: Option<Instant>,
    last_auto_hide: Option<Instant>,
    quitting: bool,
}

impl NoiceCancellerApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        widgets::apply_studio_theme(&cc.egui_ctx);
        // Hide immediately on frame 0 so macOS/winit doesn't leave the window visible at launch.
        cc.egui_ctx
            .send_viewport_cmd(egui::ViewportCommand::Visible(false));
        let controller = AppController::new(ProfileStore::default_path());
        let last_bypass = controller.current_params().bypass;
        let last_low_power = controller.low_power_active();
        Self {
            controller,
            ui_state: ui::StudioUiState::default(),
            tray: None,
            tray_init_attempted: false,
            tray_error: None,
            bypass_hotkey: None,
            hotkey_init_attempted: false,
            hotkey_error: None,
            hud: None,
            hud_init_attempted: false,
            last_bypass,
            last_low_power,
            window_visible: false,
            initial_hide_pending: true,
            opened_at: None,
            last_auto_hide: None,
            quitting: false,
        }
    }

    fn show_popover(&mut self, ctx: &egui::Context) {
        if let Some((x, y)) = popover_origin_at_cursor(ui::WINDOW_WIDTH) {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(x, y)));
        }
        self.window_visible = true;
        self.opened_at = Some(Instant::now());
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn hide_popover(&mut self, ctx: &egui::Context) {
        self.window_visible = false;
        self.opened_at = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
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

    fn ensure_hud(&mut self) {
        if self.hud_init_attempted {
            return;
        }
        self.hud_init_attempted = true;
        self.hud = BypassHud::new();
    }

    fn ensure_tray(&mut self, ctx: &egui::Context) {
        if self.tray_init_attempted {
            return;
        }
        self.tray_init_attempted = true;
        match TrayHandle::new(self.controller.status(), self.controller.low_power_active()) {
            Ok(handle) => {
                self.tray = Some(handle);
                if self.initial_hide_pending && !self.window_visible {
                    self.initial_hide_pending = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                }
            }
            Err(err) => {
                self.initial_hide_pending = false;
                self.tray_error = Some(err);
                self.show_popover(ctx);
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
                    if self.window_visible {
                        self.hide_popover(ctx);
                    } else if self
                        .last_auto_hide
                        .is_some_and(|t| t.elapsed() < REOPEN_SUPPRESS_WINDOW)
                    {
                        // Clicking the tray icon to dismiss blurred the popover moments ago;
                        // don't immediately pop it back open.
                        self.last_auto_hide = None;
                    } else {
                        self.show_popover(ctx);
                    }
                }
                TrayEvent::ToggleBypass => {
                    let next_bypass = !self.controller.current_params().bypass;
                    self.controller.set_bypass(next_bypass);
                    self.ui_state.trigger_hotkey_pulse();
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
        // On macOS, tray-icon, global-hotkey, and the HUD panel initialize on the main thread.
        self.ensure_tray(ctx);
        self.ensure_hotkey();
        self.ensure_hud();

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

        // Show top-center Dynamic Island HUD pill whenever bypass flips, or when
        // low power mode toggles while noise cleanup is active.
        let current_bypass = self.controller.current_params().bypass;
        let current_low_power = self.controller.low_power_active();
        let bypass_changed = current_bypass != self.last_bypass;
        let low_power_changed = current_low_power != self.last_low_power;
        if bypass_changed || low_power_changed {
            self.last_bypass = current_bypass;
            self.last_low_power = current_low_power;
            if bypass_changed || !current_bypass {
                if let Some(hud) = self.hud.as_mut() {
                    hud.show(!current_bypass, current_low_power);
                }
            }
        }
        let hud_active = self.hud.as_mut().is_some_and(BypassHud::tick);

        if let Some(tray) = self.tray.as_mut() {
            tray.update_status(self.controller.status(), current_low_power);
        }

        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.quitting && self.tray.is_some() {
                self.hide_popover(ctx);
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else {
                self.controller.flush_save();
            }
        }

        // Popover UX: close on Escape or when clicking outside once focus settles.
        if self.window_visible && self.tray.is_some() && !self.quitting {
            let esc_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if esc_pressed {
                self.hide_popover(ctx);
            } else if self
                .opened_at
                .is_some_and(|opened| opened.elapsed() >= AUTO_HIDE_GRACE)
                && ctx.input(|i| i.viewport().focused == Some(false))
            {
                self.last_auto_hide = Some(Instant::now());
                self.hide_popover(ctx);
            }
        }

        let interval = if hud_active {
            HUD_ANIM_INTERVAL
        } else if self.window_visible {
            if current_low_power {
                VISIBLE_POLL_INTERVAL_LOW_POWER
            } else {
                VISIBLE_POLL_INTERVAL_AC
            }
        } else if current_low_power {
            HIDDEN_POLL_INTERVAL_LOW_POWER
        } else {
            HIDDEN_POLL_INTERVAL_AC
        };
        ctx.request_repaint_after(interval);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let panel_frame = egui::Frame::central_panel(&ui.ctx().global_style())
            .fill(widgets::CANVAS)
            .stroke(egui::Stroke::new(1.0, widgets::HAIRLINE))
            .corner_radius(egui::CornerRadius::same(12))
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

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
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
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_minimize_button(false)
        .with_maximize_button(false)
        .with_always_on_top()
        .with_visible(false);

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
