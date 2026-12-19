//! System tray / menu-bar icon integration built on `tray-icon`.

use audio_engine::branding;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::controller::AppStatus;
use crate::hotkey::BYPASS_SHORTCUT_LABEL;

/// Width and height of the procedurally generated Retina menu-bar status icon (px @2x).
pub const ICON_SIZE: u32 = 44;

/// High-level events emitted by the menu-bar icon and its context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    ToggleWindow,
    ToggleBypass,
    Quit,
}

/// Manages the native menu-bar icon, context menu, and status tinting.
pub struct TrayHandle {
    tray: TrayIcon,
    #[cfg(target_os = "macos")]
    menu: Menu,
    status_item: MenuItem,
    toggle_window_id: MenuId,
    bypass_item: MenuItem,
    toggle_bypass_id: MenuId,
    quit_id: MenuId,
    last_status: AppStatus,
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
            .with_menu(Box::new(menu.clone()))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|err| format!("failed to create tray icon: {err}"))?;

        #[cfg(target_os = "macos")]
        // Show the context menu manually at the cursor so multi-display setups
        // open the menu on the display where the user clicked instead of the primary screen.
        tray.set_show_menu_on_right_click(false);

        Ok(Self {
            tray,
            #[cfg(target_os = "macos")]
            menu,
            status_item,
            toggle_window_id,
            bypass_item,
            toggle_bypass_id,
            quit_id,
            last_status: status,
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
    pub fn poll_events(&self) -> Vec<TrayEvent> {
        let mut events = Vec::new();
        #[cfg(target_os = "macos")]
        let mut show_menu_at_cursor = false;

        for icon_event in TrayIconEvent::receiver().try_iter() {
            if let TrayIconEvent::Click {
                id,
                button,
                button_state: MouseButtonState::Up,
                ..
            } = icon_event
            {
                if id == self.tray.id() {
                    match button {
                        MouseButton::Left => events.push(TrayEvent::ToggleWindow),
                        #[cfg(target_os = "macos")]
                        MouseButton::Right => show_menu_at_cursor = true,
                        _ => {}
                    }
                }
            }
        }

        #[cfg(target_os = "macos")]
        if show_menu_at_cursor {
            self.show_menu_at_cursor();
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

    #[cfg(target_os = "macos")]
    fn show_menu_at_cursor(&self) {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSEvent, NSMenu};
        use tray_icon::menu::ContextMenu;

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };

        let location = NSEvent::mouseLocation();
        let ns_menu_ptr = self.menu.ns_menu().cast::<NSMenu>();
        if let Some(ns_menu) = unsafe { ns_menu_ptr.as_ref() } {
            ns_menu.popUpMenuPositioningItem_atLocation_inView(None, location, None);
        }

        // `tray-icon` highlights the button on rightMouseDown without clearing it on rightMouseUp.
        if let Some(status_item) = self.tray.ns_status_item() {
            if let Some(button) = status_item.button(mtm) {
                button.highlight(false);
            }
        }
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

fn bypass_menu_text(status: &AppStatus) -> String {
    if matches!(status, AppStatus::Bypassed) {
        format!("Resume Noise Cleanup ({BYPASS_SHORTCUT_LABEL})")
    } else {
        format!("Bypass Noise Cleanup ({BYPASS_SHORTCUT_LABEL})")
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
    let ring_thickness = size as f32 * 0.055;

    // Three vertical rounded waveform bars scaled proportionally to `size`.
    let scale = size as f32 / 22.0;
    let bars: [(f32, f32, f32); 3] = [
        (-4.0 * scale, 2.8 * scale, 1.05 * scale),
        (0.0, 5.2 * scale, 1.05 * scale),
        (4.0 * scale, 3.4 * scale, 1.05 * scale),
    ];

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
        assert_eq!(
            bypass_menu_text(&AppStatus::Active),
            format!("Bypass Noise Cleanup ({BYPASS_SHORTCUT_LABEL})")
        );
        assert_eq!(
            bypass_menu_text(&AppStatus::Bypassed),
            format!("Resume Noise Cleanup ({BYPASS_SHORTCUT_LABEL})")
        );
    }
}
