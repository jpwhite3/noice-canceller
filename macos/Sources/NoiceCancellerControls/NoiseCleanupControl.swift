import AppIntents
import SwiftUI
import WidgetKit

/// Control Center & Menu Bar toggle tile for real-time noise cancellation.
struct NoiseCleanupControl: ControlWidget {
    nonisolated static let kind = "com.noicecanceller.control.cleanup"

    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: Self.kind, provider: CleanupValueProvider()) { state in
            ControlWidgetToggle(
                "Noise Cleanup",
                isOn: state.isEnabled,
                action: ToggleCleanupControlIntent()
            ) { isOn in
                Label(
                    isOn ? (state.lowPower ? "Low Power" : "On") : "Bypassed",
                    systemImage: isOn ? (state.lowPower ? "waveform.low" : "waveform") : "waveform.slash"
                )
            }
            .tint(state.lowPower ? .blue : .green)
        }
        .displayName("Noise Cleanup")
        .description("Toggle real-time microphone noise cancellation.")
    }
}

struct CleanupControlState: Sendable {
    var isEnabled: Bool
    var lowPower: Bool
}

struct CleanupValueProvider: ControlValueProvider {
    var previewValue: CleanupControlState {
        CleanupControlState(isEnabled: true, lowPower: false)
    }

    func currentValue() async throws -> CleanupControlState {
        let snap = SharedControlSnapshot.read()
        return CleanupControlState(isEnabled: !snap.bypass, lowPower: snap.lowPower)
    }
}

struct ToggleCleanupControlIntent: SetValueIntent {
    static let title: LocalizedStringResource = "Toggle Noise Cleanup"
    static let openAppWhenRun = false

    @Parameter(title: "Enabled")
    var value: Bool

    func perform() async throws -> some IntentResult {
        var snap = SharedControlSnapshot.read()
        snap.bypass = !value
        snap.status = value ? "active" : "bypassed"
        snap.updatedAt = Date().timeIntervalSince1970
        snap.writeAtomically()

        SharedControlSnapshot.postCommand(
            value ? SharedIPC.cmdSetBypassOffNotification : SharedIPC.cmdSetBypassOnNotification
        )
        ControlCenter.shared.reloadControls(ofKind: NoiseCleanupControl.kind)
        return .result()
    }
}
