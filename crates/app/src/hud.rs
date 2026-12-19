//! Lightweight top-center "Dynamic Island" HUD pill shown when bypass toggles.

use std::time::{Duration, Instant};

/// Fade-in duration when the HUD appears.
const FADE_IN: Duration = Duration::from_millis(120);
/// Time the HUD remains fully opaque before fading out.
const HOLD: Duration = Duration::from_millis(1300);
/// Fade-out duration before hiding the HUD panel.
const FADE_OUT: Duration = Duration::from_millis(320);

const HUD_WIDTH: f64 = 228.0;
const HUD_HEIGHT: f64 = 38.0;
const HUD_TOP_GAP: f64 = 8.0;

/// Computes the HUD opacity `[0.0, 1.0]` for the elapsed display duration.
///
/// Returns `None` once the animation has completed and the HUD should hide.
pub fn compute_hud_alpha(elapsed: Duration) -> Option<f64> {
    let total = FADE_IN + HOLD + FADE_OUT;
    if elapsed >= total {
        return None;
    }
    if elapsed < FADE_IN {
        let t = elapsed.as_secs_f64() / FADE_IN.as_secs_f64();
        // Smooth ease-out fade in.
        return Some(1.0 - (1.0 - t) * (1.0 - t));
    }
    if elapsed < FADE_IN + HOLD {
        return Some(1.0);
    }
    let out_elapsed = elapsed - (FADE_IN + HOLD);
    let t = (out_elapsed.as_secs_f64() / FADE_OUT.as_secs_f64()).clamp(0.0, 1.0);
    // Smooth ease-in fade out.
    Some(1.0 - t * t)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;

    use objc2::rc::Retained;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSBackingStoreType, NSBox, NSBoxType, NSColor, NSEvent, NSFont, NSFontWeightMedium,
        NSFontWeightSemibold, NSPanel, NSScreen, NSTextField, NSTitlePosition,
        NSWindowCollectionBehavior, NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    use crate::hotkey::BYPASS_SHORTCUT_LABEL;

    // AppKit `NSStatusWindowLevel` floats above standard windows and fullscreen apps.
    const NS_STATUS_WINDOW_LEVEL: isize = 25;

    pub struct NativeHud {
        panel: Retained<NSPanel>,
        pill: Retained<NSBox>,
        dot: Retained<NSBox>,
        label: Retained<NSTextField>,
        shown_at: Option<Instant>,
    }

    impl NativeHud {
        pub fn new() -> Option<Self> {
            let mtm = MainThreadMarker::new()?;
            let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(HUD_WIDTH, HUD_HEIGHT));
            let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;

            let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
                mtm.alloc::<NSPanel>(),
                rect,
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            panel.setOpaque(false);
            panel.setBackgroundColor(Some(&NSColor::clearColor()));
            panel.setHasShadow(true);
            panel.setIgnoresMouseEvents(true);
            panel.setLevel(NS_STATUS_WINDOW_LEVEL);
            panel.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::Stationary,
            );
            panel.setAlphaValue(0.0);

            let pill = NSBox::initWithFrame(mtm.alloc::<NSBox>(), rect);
            pill.setBoxType(NSBoxType::Custom);
            pill.setTitlePosition(NSTitlePosition::NoTitle);
            pill.setCornerRadius(HUD_HEIGHT * 0.5);
            pill.setBorderWidth(1.0);
            pill.setFillColor(&NSColor::colorWithSRGBRed_green_blue_alpha(
                0x0C as f64 / 255.0,
                0x11 as f64 / 255.0,
                0x1C as f64 / 255.0,
                0.94,
            ));

            // Glowing status dot (10x10 pt circle).
            let dot_size = 10.0;
            let dot_rect = NSRect::new(
                NSPoint::new(15.0, (HUD_HEIGHT - dot_size) * 0.5),
                NSSize::new(dot_size, dot_size),
            );
            let dot = NSBox::initWithFrame(mtm.alloc::<NSBox>(), dot_rect);
            dot.setBoxType(NSBoxType::Custom);
            dot.setTitlePosition(NSTitlePosition::NoTitle);
            dot.setCornerRadius(dot_size * 0.5);
            dot.setBorderWidth(0.0);

            // Primary status text.
            let label = NSTextField::labelWithString(&NSString::from_str("Noise Cleanup On"), mtm);
            let label_font = unsafe { NSFont::systemFontOfSize_weight(12.5, NSFontWeightSemibold) };
            label.setFont(Some(&label_font));
            label.setTextColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
                0xF8 as f64 / 255.0,
                0xFA as f64 / 255.0,
                0xFC as f64 / 255.0,
                1.0,
            )));
            label.setFrame(NSRect::new(
                NSPoint::new(34.0, 9.5),
                NSSize::new(146.0, 19.0),
            ));

            // Subtle shortcut badge on the right.
            let badge =
                NSTextField::labelWithString(&NSString::from_str(BYPASS_SHORTCUT_LABEL), mtm);
            let badge_font = unsafe { NSFont::systemFontOfSize_weight(11.0, NSFontWeightMedium) };
            badge.setFont(Some(&badge_font));
            badge.setTextColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
                0x94 as f64 / 255.0,
                0xA3 as f64 / 255.0,
                0xB8 as f64 / 255.0,
                0.9,
            )));
            badge.setFrame(NSRect::new(
                NSPoint::new(182.0, 10.5),
                NSSize::new(36.0, 17.0),
            ));

            pill.addSubview(&dot);
            pill.addSubview(&label);
            pill.addSubview(&badge);
            panel.setContentView(Some(&pill));

            Some(Self {
                panel,
                pill,
                dot,
                label,
                shown_at: None,
            })
        }

        pub fn show(&mut self, active: bool) {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };

            let (text, accent) = if active {
                (
                    "Noise Cleanup On",
                    NSColor::colorWithSRGBRed_green_blue_alpha(
                        0x10 as f64 / 255.0,
                        0xB9 as f64 / 255.0,
                        0x81 as f64 / 255.0,
                        1.0,
                    ),
                )
            } else {
                (
                    "Bypassed",
                    NSColor::colorWithSRGBRed_green_blue_alpha(
                        0xF5 as f64 / 255.0,
                        0x9E as f64 / 255.0,
                        0x0B as f64 / 255.0,
                        1.0,
                    ),
                )
            };

            let border = if active {
                NSColor::colorWithSRGBRed_green_blue_alpha(
                    0x10 as f64 / 255.0,
                    0xB9 as f64 / 255.0,
                    0x81 as f64 / 255.0,
                    0.55,
                )
            } else {
                NSColor::colorWithSRGBRed_green_blue_alpha(
                    0xF5 as f64 / 255.0,
                    0x9E as f64 / 255.0,
                    0x0B as f64 / 255.0,
                    0.55,
                )
            };

            self.dot.setFillColor(&accent);
            self.pill.setBorderColor(&border);
            self.label.setStringValue(&NSString::from_str(text));

            // Position top-center on the display containing the cursor.
            if let Some(frame) = hud_frame_for_active_screen(mtm) {
                self.panel.setFrame_display(frame, true);
            }

            let was_visible = self.shown_at.is_some();
            self.shown_at = Some(Instant::now());
            if !was_visible {
                self.panel.setAlphaValue(0.05);
            } else {
                self.panel.setAlphaValue(1.0);
            }
            self.panel.orderFrontRegardless();
        }

        pub fn tick(&mut self) -> bool {
            let Some(shown_at) = self.shown_at else {
                return false;
            };
            match compute_hud_alpha(shown_at.elapsed()) {
                Some(alpha) => {
                    self.panel.setAlphaValue(alpha);
                    true
                }
                None => {
                    self.panel.setAlphaValue(0.0);
                    self.panel.orderOut(None);
                    self.shown_at = None;
                    false
                }
            }
        }

        pub fn is_visible(&self) -> bool {
            self.shown_at.is_some()
        }
    }

    fn hud_frame_for_active_screen(mtm: MainThreadMarker) -> Option<NSRect> {
        let screens = NSScreen::screens(mtm);
        if screens.is_empty() {
            return None;
        }
        let cursor = NSEvent::mouseLocation();
        let chosen = screens
            .iter()
            .find(|s| {
                let f = s.frame();
                cursor.x >= f.origin.x
                    && cursor.x < f.origin.x + f.size.width
                    && cursor.y >= f.origin.y
                    && cursor.y < f.origin.y + f.size.height
            })
            .unwrap_or_else(|| screens.objectAtIndex(0));

        let visible = chosen.visibleFrame();
        let x = visible.origin.x + (visible.size.width - HUD_WIDTH) * 0.5;
        let y = (visible.origin.y + visible.size.height) - HUD_HEIGHT - HUD_TOP_GAP;
        Some(NSRect::new(
            NSPoint::new(x, y),
            NSSize::new(HUD_WIDTH, HUD_HEIGHT),
        ))
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    pub struct NativeHud;

    impl NativeHud {
        pub fn new() -> Option<Self> {
            Some(Self)
        }

        pub fn show(&mut self, _active: bool) {}

        pub fn tick(&mut self) -> bool {
            false
        }

        pub fn is_visible(&self) -> bool {
            false
        }
    }
}

/// Top-center transient pill notification for noise-cleanup state changes.
pub struct BypassHud {
    inner: platform::NativeHud,
}

impl BypassHud {
    /// Creates the HUD overlay panel on the main thread (macOS).
    pub fn new() -> Option<Self> {
        platform::NativeHud::new().map(|inner| Self { inner })
    }

    /// Shows the HUD pill for `active = true` ("Noise Cleanup On") or `false` ("Bypassed").
    pub fn show(&mut self, active: bool) {
        self.inner.show(active);
    }

    /// Advances fade animation; returns `true` while the HUD remains visible.
    pub fn tick(&mut self) -> bool {
        self.inner.tick()
    }

    /// Returns `true` if the HUD is currently visible on screen.
    pub fn is_visible(&self) -> bool {
        self.inner.is_visible()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_alpha_fades_in_holds_fades_out_and_expires() {
        let start = compute_hud_alpha(Duration::ZERO).expect("visible at start");
        assert!(start < 0.05);

        let mid_hold = compute_hud_alpha(Duration::from_millis(500)).expect("visible in hold");
        assert!((mid_hold - 1.0).abs() < 1e-6);

        let mid_out = compute_hud_alpha(FADE_IN + HOLD + Duration::from_millis(160))
            .expect("visible in fade out");
        assert!(mid_out > 0.2 && mid_out < 0.9);

        assert_eq!(compute_hud_alpha(FADE_IN + HOLD + FADE_OUT), None);
        assert_eq!(compute_hud_alpha(Duration::from_secs(5)), None);
    }
}
