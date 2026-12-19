//! Platform-native appearance, typography, accessibility, vibrancy, and Launch at Login helpers.

use std::path::PathBuf;

use audio_engine::branding;
use egui::Context;

/// Builds the LaunchAgent plist XML pointing at `exe_path`.
pub fn render_launch_agent_plist(exe_path: &str) -> String {
    let escaped = exe_path
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{bundle_id}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{escaped}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
</dict>
</plist>
"#,
        bundle_id = branding::APP_BUNDLE_ID,
    )
}

/// Returns the user LaunchAgent plist path on macOS.
pub fn launch_at_login_plist_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{}.plist", branding::APP_BUNDLE_ID)),
    )
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use std::fs;
    use std::sync::Arc;

    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSApplication, NSAutoresizingMaskOptions, NSUserInterfaceItemIdentification, NSView,
        NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
        NSVisualEffectView, NSWindowOrderingMode, NSWorkspace,
    };
    use objc2_foundation::NSString;

    /// Returns `true` when macOS is currently in Dark Mode.
    pub fn is_dark_mode() -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return true;
        };
        let app = NSApplication::sharedApplication(mtm);
        let appearance = app.effectiveAppearance();
        let name = appearance.name().to_string();
        name.contains("Dark")
    }

    /// Returns `true` when the user enabled Reduce Motion in System Settings.
    pub fn reduce_motion() -> bool {
        let workspace = NSWorkspace::sharedWorkspace();
        workspace.accessibilityDisplayShouldReduceMotion()
    }

    /// Returns `true` when the user enabled Reduce Transparency in System Settings.
    pub fn reduce_transparency() -> bool {
        let workspace = NSWorkspace::sharedWorkspace();
        workspace.accessibilityDisplayShouldReduceTransparency()
    }

    /// Loads macOS San Francisco fonts (`SFNS.ttf` / `SFNSMono.ttf`) locally at runtime.
    ///
    /// Never redistributes Apple font files; gracefully falls back to `egui` defaults if absent.
    pub fn install_system_fonts(ctx: &Context) {
        let mut fonts = egui::FontDefinitions::default();
        let mut changed = false;

        if let Ok(bytes) = fs::read("/System/Library/Fonts/SFNS.ttf") {
            fonts.font_data.insert(
                "sf-pro".to_owned(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "sf-pro".to_owned());
            changed = true;
        }

        if let Ok(bytes) = fs::read("/System/Library/Fonts/SFNSMono.ttf") {
            fonts.font_data.insert(
                "sf-mono".to_owned(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "sf-mono".to_owned());
            changed = true;
        }

        if changed {
            ctx.set_fonts(fonts);
        }
    }

    /// Inserts a native `NSVisualEffectView` popover material as a sibling **behind**
    /// winit's `contentView` so it never paints over the `egui` Metal surface.
    ///
    /// Returns `true` if native vibrancy is active for the popover window.
    pub fn apply_popover_vibrancy(window_title: &str) -> bool {
        if reduce_transparency() {
            return false;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let app = NSApplication::sharedApplication(mtm);
        let windows = app.windows();
        let target_title = NSString::from_str(window_title);

        let Some(window) = windows.iter().find(|w| w.title() == target_title) else {
            return false;
        };
        let Some(content_view) = window.contentView() else {
            return false;
        };
        // CRITICAL: Adding `NSVisualEffectView` as a subview of `content_view` puts it
        // *above* winit's CAMetalLayer, hiding the entire UI. It must live on `superview`
        // as a sibling ordered strictly `Below` `content_view`.
        let Some(superview) = (unsafe { content_view.superview() }) else {
            return false;
        };

        let tag = NSString::from_str("NoiceCancellerVibrancy");
        let mut frame = content_view.frame();
        // Leave the top 7 pt transparent strip clear so vibrancy aligns with the rounded card below the chevron.
        frame.size.height = (frame.size.height - 7.0).max(0.0);

        for view in superview.subviews().iter() {
            if view.identifier().is_some_and(|id| id == tag) {
                view.setFrame(frame);
                return true;
            }
        }

        let effect = NSVisualEffectView::initWithFrame(mtm.alloc::<NSVisualEffectView>(), frame);
        effect.setIdentifier(Some(&tag));
        effect.setMaterial(NSVisualEffectMaterial::Popover);
        effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        effect.setState(NSVisualEffectState::Active);
        effect.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        effect.setWantsLayer(true);
        if let Some(layer) = effect.layer() {
            layer.setCornerRadius(12.0);
            layer.setMasksToBounds(true);
        }

        let effect_view: &NSView = &effect;
        superview.addSubview_positioned_relativeTo(
            effect_view,
            NSWindowOrderingMode::Below,
            Some(&content_view),
        );
        true
    }

    pub fn launch_at_login_enabled() -> bool {
        launch_at_login_plist_path().is_some_and(|p| p.exists())
    }

    pub fn set_launch_at_login(enabled: bool) -> Result<(), String> {
        let Some(plist_path) = launch_at_login_plist_path() else {
            return Err("Could not locate LaunchAgents directory".to_owned());
        };
        if !enabled {
            if plist_path.exists() {
                fs::remove_file(&plist_path)
                    .map_err(|err| format!("Failed to remove LaunchAgent: {err}"))?;
            }
            return Ok(());
        }
        let exe = std::env::current_exe()
            .map_err(|err| format!("Failed to resolve executable path: {err}"))?;
        let exe_str = exe.to_string_lossy();
        if let Some(parent) = plist_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("Failed to create LaunchAgents directory: {err}"))?;
        }
        fs::write(&plist_path, render_launch_agent_plist(&exe_str))
            .map_err(|err| format!("Failed to write LaunchAgent: {err}"))?;
        Ok(())
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;

    pub fn is_dark_mode() -> bool {
        true
    }

    pub fn reduce_motion() -> bool {
        false
    }

    pub fn reduce_transparency() -> bool {
        true
    }

    pub fn install_system_fonts(_ctx: &Context) {}

    pub fn apply_popover_vibrancy(_window_title: &str) -> bool {
        false
    }

    pub fn launch_at_login_enabled() -> bool {
        false
    }

    pub fn set_launch_at_login(_enabled: bool) -> Result<(), String> {
        Err("Launch at Login is only supported on macOS".to_owned())
    }
}

pub use imp::{
    apply_popover_vibrancy, install_system_fonts, is_dark_mode, launch_at_login_enabled,
    reduce_motion, reduce_transparency, set_launch_at_login,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_launch_agent_plist_escapes_xml_and_sets_bundle_id() {
        let xml = render_launch_agent_plist("/Applications/Noice & Co/NoiceCanceller");
        assert!(xml.contains(branding::APP_BUNDLE_ID));
        assert!(xml.contains("Noice &amp; Co"));
        assert!(xml.contains("<key>RunAtLoad</key>"));
        assert!(xml.contains("<true/>"));
    }
}
