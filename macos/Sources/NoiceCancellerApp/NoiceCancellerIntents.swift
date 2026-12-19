import AppIntents
import Foundation

/// AppEnum exposing tuning presets to Shortcuts, Siri, Spotlight, and Focus Filters.
enum PresetAppOption: String, AppEnum {
    case natural
    case balanced
    case studio

    static let typeDisplayRepresentation = TypeDisplayRepresentation(name: "Noise Cleanup Preset")

    static let caseDisplayRepresentations: [PresetAppOption: DisplayRepresentation] = [
        .natural: DisplayRepresentation(title: "Natural", subtitle: "Light cleanup (35%)"),
        .balanced: DisplayRepresentation(title: "Balanced", subtitle: "Everyday calls (65%)"),
        .studio: DisplayRepresentation(title: "Studio", subtitle: "Strong isolation (85%)"),
    ]

    var tuningPreset: TuningPreset {
        switch self {
        case .natural: return .natural
        case .balanced: return .balanced
        case .studio: return .studio
        }
    }
}

/// Toggles noise cleanup between Active and Bypassed.
struct ToggleNoiseCleanupIntent: AppIntent {
    static let title: LocalizedStringResource = "Toggle Noise Cleanup"
    static let description = IntentDescription("Switches NoiceCanceller between active cleanup and bypassed raw microphone audio.")
    static let openAppWhenRun = false

    @MainActor
    func perform() async throws -> some IntentResult {
        if let bridge = EngineBridge.shared {
            bridge.toggleBypass()
        } else {
            SharedControlSnapshot.postCommand(SharedIPC.cmdToggleBypassNotification)
        }
        return .result()
    }
}

/// Sets Noise Cleanup ON or OFF (powers Control Center `ControlWidgetToggle`).
struct SetNoiseCleanupIntent: SetValueIntent {
    static let title: LocalizedStringResource = "Set Noise Cleanup"
    static let description = IntentDescription("Turns real-time noise cancellation on or off.")
    static let openAppWhenRun = false

    @Parameter(title: "Enabled")
    var value: Bool

    @MainActor
    func perform() async throws -> some IntentResult {
        if let bridge = EngineBridge.shared {
            bridge.setBypass(!value, showHUD: true)
        } else {
            SharedControlSnapshot.postCommand(
                value ? SharedIPC.cmdSetBypassOffNotification : SharedIPC.cmdSetBypassOnNotification
            )
        }
        return .result()
    }
}

/// Sets Low Power Mode ON or OFF (powers Control Center `ControlWidgetToggle`).
struct SetLowPowerIntent: SetValueIntent {
    static let title: LocalizedStringResource = "Set Low Power Mode"
    static let description = IntentDescription("Enables or disables the lightweight Low Power audio engine.")
    static let openAppWhenRun = false

    @Parameter(title: "Low Power")
    var value: Bool

    @MainActor
    func perform() async throws -> some IntentResult {
        if let bridge = EngineBridge.shared {
            bridge.setLowPowerSetting(value ? .on : .off)
        } else {
            SharedControlSnapshot.postCommand(
                value ? SharedIPC.cmdSetLowPowerOnNotification : SharedIPC.cmdSetLowPowerOffNotification
            )
        }
        return .result()
    }
}

/// Applies a specific NoiceCanceller tuning preset (`Natural`, `Balanced`, `Studio`).
struct SetPresetIntent: AppIntent {
    static let title: LocalizedStringResource = "Set Noise Cleanup Preset"
    static let description = IntentDescription("Switches NoiceCanceller to Natural, Balanced, or Studio preset.")
    static let openAppWhenRun = false

    @Parameter(title: "Preset")
    var preset: PresetAppOption

    @MainActor
    func perform() async throws -> some IntentResult {
        if let bridge = EngineBridge.shared {
            bridge.applyPreset(preset.tuningPreset)
        } else {
            let cmd: String = switch preset {
            case .natural: SharedIPC.cmdPresetNaturalNotification
            case .balanced: SharedIPC.cmdPresetBalancedNotification
            case .studio: SharedIPC.cmdPresetStudioNotification
            }
            SharedControlSnapshot.postCommand(cmd)
        }
        return .result()
    }
}

/// macOS Focus Filter letting users auto-configure preset & Low Power per Focus (e.g. Work Focus).
struct NoiceCancellerFocusFilter: SetFocusFilterIntent {
    static let title: LocalizedStringResource = "Set NoiceCanceller Profile"
    static let description: IntentDescription? = IntentDescription(
        "Automatically switch NoiceCanceller preset and Low Power Mode when this Focus activates."
    )

    @Parameter(title: "Preset")
    var preset: PresetAppOption?

    @Parameter(title: "Low Power Mode")
    var lowPower: Bool?

    var displayRepresentation: DisplayRepresentation {
        let subtitle: LocalizedStringResource
        switch (preset, lowPower) {
        case let (p?, lp?):
            subtitle = lp ? "\(p.rawValue.capitalized) · Low Power" : "\(p.rawValue.capitalized) · Full Quality"
        case let (p?, nil):
            subtitle = "\(p.rawValue.capitalized)"
        case let (nil, lp?):
            subtitle = lp ? "Low Power" : "Full Quality"
        case (nil, nil):
            subtitle = "No changes"
        }
        return DisplayRepresentation(title: "NoiceCanceller", subtitle: subtitle)
    }

    @MainActor
    func perform() async throws -> some IntentResult {
        if let preset {
            if let bridge = EngineBridge.shared {
                bridge.applyPreset(preset.tuningPreset)
            } else {
                let cmd: String = switch preset {
                case .natural: SharedIPC.cmdPresetNaturalNotification
                case .balanced: SharedIPC.cmdPresetBalancedNotification
                case .studio: SharedIPC.cmdPresetStudioNotification
                }
                SharedControlSnapshot.postCommand(cmd)
            }
        }
        if let lowPower {
            if let bridge = EngineBridge.shared {
                bridge.setLowPowerSetting(lowPower ? .on : .off)
            } else {
                SharedControlSnapshot.postCommand(
                    lowPower ? SharedIPC.cmdSetLowPowerOnNotification : SharedIPC.cmdSetLowPowerOffNotification
                )
            }
        }
        return .result()
    }
}

/// Surfaces ready-to-use commands in Shortcuts, Siri, and Spotlight.
struct NoiceCancellerShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: ToggleNoiseCleanupIntent(),
            phrases: [
                "Toggle \(.applicationName)",
                "Toggle noise cleanup in \(.applicationName)",
            ],
            shortTitle: "Toggle Noise Cleanup",
            systemImageName: "waveform"
        )
        AppShortcut(
            intent: SetPresetIntent(),
            phrases: [
                "Set \(.applicationName) to \(\.$preset)",
            ],
            shortTitle: "Set Preset",
            systemImageName: "waveform.badge.mic"
        )
        AppShortcut(
            intent: SetLowPowerIntent(),
            phrases: [
                "Set low power mode in \(.applicationName)",
            ],
            shortTitle: "Low Power Mode",
            systemImageName: "waveform.low"
        )
    }
}
