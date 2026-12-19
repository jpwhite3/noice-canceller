//! Lightweight top-center "Dynamic Island" HUD pill for audio state changes.

use std::time::{Duration, Instant};

use crate::platform;

/// Fade-in duration when the HUD appears.
const FADE_IN: Duration = Duration::from_millis(120);
/// Time the HUD remains fully opaque before fading out.
const HOLD: Duration = Duration::from_millis(1300);
/// Fade-out duration before hiding the HUD panel.
const FADE_OUT: Duration = Duration::from_millis(320);

const HUD_HEIGHT: f64 = 38.0;
const HUD_TOP_GAP: f64 = 8.0;

/// Specific notification shown in the transient Dynamic Island HUD pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudNotice {
    NoiseCleanupOn,
    Bypassed,
    LowPowerManualOn,
    LowPowerAutoBattery,
    FullQualityManualOn,
    FullQualityAutoAc,
}

/// Visual spec for a [`HudNotice`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HudSpec {
    pub label: &'static str,
    pub rgb: [u8; 3],
    pub show_bypass_badge: bool,
    pub width: f64,
}

/// Returns label, accent RGB, shortcut-badge visibility, and pill width for `notice`.
pub fn hud_spec(notice: HudNotice) -> HudSpec {
    match notice {
        HudNotice::NoiseCleanupOn => HudSpec {
            label: "Noise Cleanup On",
            rgb: [0x10, 0xB9, 0x81],
            show_bypass_badge: true,
            width: 228.0,
        },
        HudNotice::Bypassed => HudSpec {
            label: "Bypassed",
            rgb: [0xF5, 0x9E, 0x0B],
            show_bypass_badge: true,
            width: 174.0,
        },
        HudNotice::LowPowerManualOn => HudSpec {
            label: "Low Power On",
            rgb: [0x3B, 0x82, 0xF6],
            show_bypass_badge: false,
            width: 162.0,
        },
        HudNotice::LowPowerAutoBattery => HudSpec {
            label: "Low Power · Battery",
            rgb: [0x3B, 0x82, 0xF6],
            show_bypass_badge: false,
            width: 196.0,
        },
        HudNotice::FullQualityManualOn => HudSpec {
            label: "Full Quality On",
            rgb: [0x10, 0xB9, 0x81],
            show_bypass_badge: false,
            width: 168.0,
        },
        HudNotice::FullQualityAutoAc => HudSpec {
            label: "Full Quality · AC",
            rgb: [0x10, 0xB9, 0x81],
            show_bypass_badge: false,
            width: 184.0,
        },
    }
}

/// Legacy helper mapping `(active, low_power)` to label and RGB.
pub fn hud_appearance(active: bool, low_power: bool) -> (&'static str, [u8; 3]) {
    let spec = match (active, low_power) {
        (true, true) => hud_spec(HudNotice::LowPowerManualOn),
        (true, false) => hud_spec(HudNotice::NoiseCleanupOn),
        (false, _) => hud_spec(HudNotice::Bypassed),
    };
    (spec.label, spec.rgb)
}

/// Computes the HUD opacity `[0.0, 1.0]` for the elapsed display duration.
///
/// Honors `reduce_motion` by skipping fade ramps. Returns `None` once expired.
pub fn compute_hud_alpha(elapsed: Duration) -> Option<f64> {
    compute_hud_alpha_with_motion(elapsed, false)
}

/// Computes the HUD opacity `[0.0, 1.0]`, skipping fade ramps when `reduce_motion` is true.
pub fn compute_hud_alpha_with_motion(elapsed: Duration, reduce_motion: bool) -> Option<f64> {
    let total = if reduce_motion {
        HOLD
    } else {
        FADE_IN + HOLD + FADE_OUT
    };
    if elapsed >= total {
        return None;
    }
    if reduce_motion {
        return Some(1.0);
    }
    if elapsed < FADE_IN {
        let t = elapsed.as_secs_f64() / FADE_IN.as_secs_f64();
        return Some(1.0 - (1.0 - t) * (1.0 - t));
    }
    if elapsed < FADE_IN + HOLD {
        return Some(1.0);
    }
    let out_elapsed = elapsed - (FADE_IN + HOLD);
    let t = (out_elapsed.as_secs_f64() / FADE_OUT.as_secs_f64()).clamp(0.0, 1.0);
    Some(1.0 - t * t)
}

#[cfg(target_os = "macos")]
mod native {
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

    const NS_STATUS_WINDOW_LEVEL: isize = 25;

    pub struct NativeHud {
        panel: Retained<NSPanel>,
        pill: Retained<NSBox>,
        dot: Retained<NSBox>,
        label: Retained<NSTextField>,
        badge: Retained<NSTextField>,
        shown_at: Option<Instant>,
        reduce_motion: bool,
        current_width: f64,
    }

    impl NativeHud {
        pub fn new() -> Option<Self> {
            let mtm = MainThreadMarker::new()?;
            let init_w = 228.0;
            let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(init_w, HUD_HEIGHT));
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
                NSPoint::new(init_w - 46.0, 10.5),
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
                badge,
                shown_at: None,
                reduce_motion: false,
                current_width: init_w,
            })
        }

        pub fn show(&mut self, notice: HudNotice) {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };

            let spec = hud_spec(notice);
            let [r, g, b] = spec.rgb;
            let accent = NSColor::colorWithSRGBRed_green_blue_alpha(
                r as f64 / 255.0,
                g as f64 / 255.0,
                b as f64 / 255.0,
                1.0,
            );
            let border = NSColor::colorWithSRGBRed_green_blue_alpha(
                r as f64 / 255.0,
                g as f64 / 255.0,
                b as f64 / 255.0,
                0.55,
            );

            self.dot.setFillColor(&accent);
            self.pill.setBorderColor(&border);
            self.label.setStringValue(&NSString::from_str(spec.label));
            self.badge.setHidden(!spec.show_bypass_badge);

            self.current_width = spec.width;
            let label_w = if spec.show_bypass_badge {
                (spec.width - 80.0).max(70.0)
            } else {
                (spec.width - 48.0).max(90.0)
            };
            self.pill.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(spec.width, HUD_HEIGHT),
            ));
            self.label.setFrame(NSRect::new(
                NSPoint::new(34.0, 9.5),
                NSSize::new(label_w, 19.0),
            ));
            self.badge.setFrame(NSRect::new(
                NSPoint::new(spec.width - 46.0, 10.5),
                NSSize::new(36.0, 17.0),
            ));

            if let Some(frame) = hud_frame_for_active_screen(mtm, spec.width) {
                self.panel.setFrame_display(frame, true);
            }

            self.reduce_motion = platform::reduce_motion();
            let was_visible = self.shown_at.is_some();
            self.shown_at = Some(Instant::now());
            if self.reduce_motion || was_visible {
                self.panel.setAlphaValue(1.0);
            } else {
                self.panel.setAlphaValue(0.05);
            }
            self.panel.orderFrontRegardless();
        }

        pub fn tick(&mut self) -> bool {
            let Some(shown_at) = self.shown_at else {
                return false;
            };
            match compute_hud_alpha_with_motion(shown_at.elapsed(), self.reduce_motion) {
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

    fn hud_frame_for_active_screen(mtm: MainThreadMarker, width: f64) -> Option<NSRect> {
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
        let x = visible.origin.x + (visible.size.width - width) * 0.5;
        let y = (visible.origin.y + visible.size.height) - HUD_HEIGHT - HUD_TOP_GAP;
        Some(NSRect::new(
            NSPoint::new(x, y),
            NSSize::new(width, HUD_HEIGHT),
        ))
    }
}

#[cfg(not(target_os = "macos"))]
mod native {
    use super::HudNotice;

    pub struct NativeHud;

    impl NativeHud {
        pub fn new() -> Option<Self> {
            Some(Self)
        }

        pub fn show(&mut self, _notice: HudNotice) {}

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
    inner: native::NativeHud,
}

impl BypassHud {
    /// Creates the HUD overlay panel on the main thread (macOS).
    pub fn new() -> Option<Self> {
        native::NativeHud::new().map(|inner| Self { inner })
    }

    /// Shows the HUD pill for a specific [`HudNotice`].
    pub fn show(&mut self, notice: HudNotice) {
        self.inner.show(notice);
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

    #[test]
    fn hud_alpha_respects_reduce_motion() {
        assert_eq!(
            compute_hud_alpha_with_motion(Duration::ZERO, true),
            Some(1.0)
        );
        assert_eq!(
            compute_hud_alpha_with_motion(HOLD - Duration::from_millis(10), true),
            Some(1.0)
        );
        assert_eq!(compute_hud_alpha_with_motion(HOLD, true), None);
    }

    #[test]
    fn hud_spec_shows_bypass_badge_only_on_bypass_notices() {
        assert!(hud_spec(HudNotice::NoiseCleanupOn).show_bypass_badge);
        assert!(hud_spec(HudNotice::Bypassed).show_bypass_badge);
        assert!(!hud_spec(HudNotice::LowPowerManualOn).show_bypass_badge);
        assert!(!hud_spec(HudNotice::LowPowerAutoBattery).show_bypass_badge);
        assert!(!hud_spec(HudNotice::FullQualityManualOn).show_bypass_badge);
        assert!(!hud_spec(HudNotice::FullQualityAutoAc).show_bypass_badge);

        assert_eq!(
            hud_spec(HudNotice::LowPowerManualOn).rgb,
            [0x3B, 0x82, 0xF6]
        );
        assert_eq!(
            hud_spec(HudNotice::LowPowerAutoBattery).label,
            "Low Power · Battery"
        );
    }
}
