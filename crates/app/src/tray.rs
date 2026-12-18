//! System tray / menu-bar icon integration built on `tray-icon`.

use audio_engine::branding;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::controller::AppStatus;

/// Width and height of the procedurally generated menu-bar status icon (px).
pub const ICON_SIZE: u32 = 22;

/// High-level events emitted by the menu-bar icon and its context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    ToggleWindow,
    ToggleBypass,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayClickAction {
    ToggleWindow,
    ToggleBypass,
    ShowMenu,
}

/// Tracks left/right press state so:
/// - left-click alone toggles the panel window,
/// - right-click alone opens the context menu,
/// - simultaneous left+right click toggles bypass once (suppressing both panel and menu).
#[derive(Default)]
struct TrayClickTracker {
    left_down: bool,
    right_down: bool,
    chord_triggered: bool,
}

impl TrayClickTracker {
    fn handle(&mut self, button: MouseButton, state: MouseButtonState) -> Option<TrayClickAction> {
        match (button, state) {
            (MouseButton::Left, MouseButtonState::Down) => {
                self.left_down = true;
                if self.right_down && !self.chord_triggered {
                    self.chord_triggered = true;
                    return Some(TrayClickAction::ToggleBypass);
                }
                None
            }
            (MouseButton::Right, MouseButtonState::Down) => {
                self.right_down = true;
                if self.left_down && !self.chord_triggered {
                    self.chord_triggered = true;
                    return Some(TrayClickAction::ToggleBypass);
                }
                None
            }
            (MouseButton::Left, MouseButtonState::Up) => {
                self.left_down = false;
                if self.chord_triggered {
                    if !self.right_down {
                        self.chord_triggered = false;
                    }
                    None
                } else {
                    Some(TrayClickAction::ToggleWindow)
                }
            }
            (MouseButton::Right, MouseButtonState::Up) => {
                self.right_down = false;
                if self.chord_triggered {
                    if !self.left_down {
                        self.chord_triggered = false;
                    }
                    None
                } else {
                    Some(TrayClickAction::ShowMenu)
                }
            }
            _ => None,
        }
    }
}

/// Manages the native menu-bar icon, context menu, and status tinting.
pub struct TrayHandle {
    tray: TrayIcon,
    status_item: MenuItem,
    toggle_window_id: MenuId,
    bypass_item: MenuItem,
    toggle_bypass_id: MenuId,
    quit_id: MenuId,
    last_status: AppStatus,
    clicks: TrayClickTracker,
}

impl TrayHandle {
    /// Creates and registers the tray icon on the current thread.
    ///
    /// On macOS this must be called on the main thread after the AppKit event
    /// loop has started running.
    pub fn new(status: AppStatus) -> Result<Self, String> {
        let menu = Menu::new();

        let status_item = MenuItem::new(status_menu_text(&status), false, None);
        let toggle_window_item = MenuItem::new("Show / Hide Panel", true, None);
        let bypass_item = MenuItem::new(bypass_menu_text(&status), true, None);
        let quit_item = MenuItem::new(format!("Quit {}", branding::APP_NAME), true, None);

        let toggle_window_id = toggle_window_item.id().clone();
        let toggle_bypass_id = bypass_item.id().clone();
        let quit_id = quit_item.id().clone();

        menu.append(&status_item)
            .map_err(|err| format!("failed to append tray status item: {err}"))?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|err| format!("failed to append tray separator: {err}"))?;
        menu.append(&toggle_window_item)
            .map_err(|err| format!("failed to append toggle window item: {err}"))?;
        menu.append(&bypass_item)
            .map_err(|err| format!("failed to append bypass item: {err}"))?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|err| format!("failed to append tray separator: {err}"))?;
        menu.append(&quit_item)
            .map_err(|err| format!("failed to append quit item: {err}"))?;

        let icon = build_status_icon(&status)?;
        let tray = TrayIconBuilder::new()
            .with_autosave_name(format!("{}.tray", branding::APP_BUNDLE_ID))
            .with_tooltip(status_tooltip(&status))
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|err| format!("failed to create tray icon: {err}"))?;
        // Defer context menu to Right Up so a simultaneous Left+Right chord can
        // toggle bypass without popping up the menu on Right Down.
        tray.set_show_menu_on_right_click(false);

        Ok(Self {
            tray,
            status_item,
            toggle_window_id,
            bypass_item,
            toggle_bypass_id,
            quit_id,
            last_status: status,
            clicks: TrayClickTracker::default(),
        })
    }

    /// Updates the icon tint, tooltip, and menu labels when `status` changes.
    pub fn update_status(&mut self, status: AppStatus) {
        if status == self.last_status {
            return;
        }
        if let Ok(icon) = build_status_icon(&status) {
            let _ = self.tray.set_icon(Some(icon));
        }
        let _ = self.tray.set_tooltip(Some(status_tooltip(&status)));
        self.status_item.set_text(status_menu_text(&status));
        self.bypass_item.set_text(bypass_menu_text(&status));
        self.last_status = status;
    }

    /// Drains all pending tray icon and menu events.
    pub fn poll_events(&mut self) -> Vec<TrayEvent> {
        let mut events = Vec::new();
        let mut show_menu = false;

        for icon_event in TrayIconEvent::receiver().try_iter() {
            if let TrayIconEvent::Click {
                id,
                button,
                button_state,
                ..
            } = icon_event
            {
                if id == self.tray.id() {
                    match self.clicks.handle(button, button_state) {
                        Some(TrayClickAction::ToggleWindow) => {
                            events.push(TrayEvent::ToggleWindow);
                        }
                        Some(TrayClickAction::ToggleBypass) => {
                            events.push(TrayEvent::ToggleBypass);
                        }
                        Some(TrayClickAction::ShowMenu) => {
                            show_menu = true;
                        }
                        None => {}
                    }
                }
            }
        }

        if show_menu {
            self.tray.show_menu();
        }

        for menu_event in MenuEvent::receiver().try_iter() {
            if menu_event.id == self.toggle_window_id {
                events.push(TrayEvent::ToggleWindow);
            } else if menu_event.id == self.toggle_bypass_id {
                events.push(TrayEvent::ToggleBypass);
            } else if menu_event.id == self.quit_id {
                events.push(TrayEvent::Quit);
            }
        }

        events
    }
}

fn status_short_label(status: &AppStatus) -> &'static str {
    match status {
        AppStatus::Active => "Active",
        AppStatus::Bypassed => "Bypassed",
        AppStatus::DriverMissing => "Driver Missing",
        AppStatus::Error(_) => "Error",
    }
}

fn status_menu_text(status: &AppStatus) -> String {
    format!("{} — {}", branding::APP_NAME, status_short_label(status))
}

fn status_tooltip(status: &AppStatus) -> String {
    match status {
        AppStatus::Error(msg) => format!("{}: Error ({msg})", branding::APP_NAME),
        _ => format!("{}: {}", branding::APP_NAME, status_short_label(status)),
    }
}

fn bypass_menu_text(status: &AppStatus) -> &'static str {
    if matches!(status, AppStatus::Bypassed) {
        "Resume Noise Cleanup"
    } else {
        "Bypass Noise Cleanup"
    }
}

fn status_icon_rgb(status: &AppStatus) -> [u8; 3] {
    match status {
        AppStatus::Active => [0x22, 0xC5, 0x5E],   // Green
        AppStatus::Bypassed => [0xF5, 0x9E, 0x0B], // Amber
        AppStatus::DriverMissing | AppStatus::Error(_) => [0xEF, 0x44, 0x44], // Red
    }
}

fn build_status_icon(status: &AppStatus) -> Result<Icon, String> {
    let rgba = generate_icon_rgba(status_icon_rgb(status), ICON_SIZE);
    Icon::from_rgba(rgba, ICON_SIZE, ICON_SIZE)
        .map_err(|err| format!("failed to build tray icon bitmap: {err}"))
}

/// Procedurally renders an anti-aliased status badge with a crisp 3-bar waveform glyph.
pub(crate) fn generate_icon_rgba(tint: [u8; 3], size: u32) -> Vec<u8> {
    let mut pixels = vec![0_u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) * 0.5;
    let outer_radius = size as f32 * 0.44;
    let ring_thickness = 1.2_f32;

    // Three vertical waveform bars centered in the badge (x offset, half-height, half-width).
    let bars: [(f32, f32, f32); 3] = [(-4.0, 2.8, 1.05), (0.0, 5.2, 1.05), (4.0, 3.4, 1.05)];

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();

            // Smooth anti-aliased badge alpha.
            let badge_alpha = (outer_radius + 0.5 - dist).clamp(0.0, 1.0);
            if badge_alpha <= 0.0 {
                continue;
            }

            // Slight dark rim improves contrast on both light and dark menu bars.
            let inner_t = (outer_radius - ring_thickness + 0.5 - dist).clamp(0.0, 1.0);
            let rim = [
                (tint[0] as f32 * 0.55) as u8,
                (tint[1] as f32 * 0.55) as u8,
                (tint[2] as f32 * 0.55) as u8,
            ];

            let mut r = rim[0] as f32 * (1.0 - inner_t) + tint[0] as f32 * inner_t;
            let mut g = rim[1] as f32 * (1.0 - inner_t) + tint[1] as f32 * inner_t;
            let mut b = rim[2] as f32 * (1.0 - inner_t) + tint[2] as f32 * inner_t;

            // Compute anti-aliased coverage for the centered waveform bars.
            let mut glyph_alpha = 0.0_f32;
            for (bx, half_h, half_w) in bars {
                let gx = (dx - bx).abs() - half_w;
                let gy = dy.abs() - half_h;
                let sdf = gx.max(gy);
                let cov = (0.5 - sdf).clamp(0.0, 1.0);
                glyph_alpha = glyph_alpha.max(cov);
            }

            // Blend crisp dark-tinted or white glyph inside badge (white gives strong legibility).
            if glyph_alpha > 0.0 {
                r = r * (1.0 - glyph_alpha) + 255.0 * glyph_alpha;
                g = g * (1.0 - glyph_alpha) + 255.0 * glyph_alpha;
                b = b * (1.0 - glyph_alpha) + 255.0 * glyph_alpha;
            }

            let idx = ((y * size + x) * 4) as usize;
            pixels[idx] = r.round().clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = b.round().clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = (badge_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_icons_have_expected_size_and_distinct_status_colors() {
        let active = generate_icon_rgba(status_icon_rgb(&AppStatus::Active), ICON_SIZE);
        let bypassed = generate_icon_rgba(status_icon_rgb(&AppStatus::Bypassed), ICON_SIZE);
        let missing = generate_icon_rgba(status_icon_rgb(&AppStatus::DriverMissing), ICON_SIZE);
        let err = generate_icon_rgba(status_icon_rgb(&AppStatus::Error("boom".into())), ICON_SIZE);

        let expected_len = (ICON_SIZE * ICON_SIZE * 4) as usize;
        assert_eq!(active.len(), expected_len);
        assert_eq!(bypassed.len(), expected_len);
        assert_eq!(missing.len(), expected_len);
        assert_eq!(err.len(), expected_len);

        // Corners remain transparent; center area is opaque.
        assert_eq!(active[3], 0);
        let center_idx = (((ICON_SIZE / 2) * ICON_SIZE + (ICON_SIZE / 2)) * 4) as usize;
        assert_eq!(active[center_idx + 3], 255);

        assert_ne!(active, bypassed);
        assert_ne!(active, missing);
        assert_ne!(bypassed, missing);
        assert_eq!(missing, err);
    }

    #[test]
    fn status_labels_and_tooltips_include_branding() {
        let active = status_tooltip(&AppStatus::Active);
        assert!(active.contains(branding::APP_NAME));
        assert!(active.contains("Active"));
        assert_eq!(bypass_menu_text(&AppStatus::Active), "Bypass Noise Cleanup");
        assert_eq!(
            bypass_menu_text(&AppStatus::Bypassed),
            "Resume Noise Cleanup"
        );
    }

    #[test]
    fn click_tracker_only_toggles_bypass_on_simultaneous_left_and_right() {
        // Left click alone toggles panel window.
        let mut tracker = TrayClickTracker::default();
        assert_eq!(
            tracker.handle(MouseButton::Left, MouseButtonState::Down),
            None
        );
        assert_eq!(
            tracker.handle(MouseButton::Left, MouseButtonState::Up),
            Some(TrayClickAction::ToggleWindow)
        );

        // Right click alone opens context menu (NOT bypass).
        assert_eq!(
            tracker.handle(MouseButton::Right, MouseButtonState::Down),
            None
        );
        assert_eq!(
            tracker.handle(MouseButton::Right, MouseButtonState::Up),
            Some(TrayClickAction::ShowMenu)
        );

        // Simultaneous left + right click (left first) toggles bypass once, never panel/menu.
        assert_eq!(
            tracker.handle(MouseButton::Left, MouseButtonState::Down),
            None
        );
        assert_eq!(
            tracker.handle(MouseButton::Right, MouseButtonState::Down),
            Some(TrayClickAction::ToggleBypass)
        );
        assert_eq!(
            tracker.handle(MouseButton::Left, MouseButtonState::Up),
            None
        );
        assert_eq!(
            tracker.handle(MouseButton::Right, MouseButtonState::Up),
            None
        );

        // Simultaneous right + left click (right first) toggles bypass once, never panel/menu.
        assert_eq!(
            tracker.handle(MouseButton::Right, MouseButtonState::Down),
            None
        );
        assert_eq!(
            tracker.handle(MouseButton::Left, MouseButtonState::Down),
            Some(TrayClickAction::ToggleBypass)
        );
        assert_eq!(
            tracker.handle(MouseButton::Right, MouseButtonState::Up),
            None
        );
        assert_eq!(
            tracker.handle(MouseButton::Left, MouseButtonState::Up),
            None
        );

        // Subsequent normal left click and right click work cleanly after chord reset.
        assert_eq!(
            tracker.handle(MouseButton::Left, MouseButtonState::Down),
            None
        );
        assert_eq!(
            tracker.handle(MouseButton::Left, MouseButtonState::Up),
            Some(TrayClickAction::ToggleWindow)
        );
        assert_eq!(
            tracker.handle(MouseButton::Right, MouseButtonState::Down),
            None
        );
        assert_eq!(
            tracker.handle(MouseButton::Right, MouseButtonState::Up),
            Some(TrayClickAction::ShowMenu)
        );
    }
}
