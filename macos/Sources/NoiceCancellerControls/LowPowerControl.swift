import AppIntents
import SwiftUI
import WidgetKit

/// Control Center & Menu Bar toggle tile for Low Power Mode (uses `waveform.low`, never a battery bolt).
struct LowPowerControl: ControlWidget {
    nonisolated static let kind = "com.noicecanceller.control.lowpower"

    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: Self.kind, provider: LowPowerValueProvider()) { isOn in
            ControlWidgetToggle(
                "Low Power Audio",
                isOn: isOn,
                action: ToggleLowPowerControlIntent()
            ) { on in
                Label(
                    on ? "Low Power" : "Full Quality",
                    systemImage: on ? "waveform.low" : "waveform"
                )
            }
            .tint(.blue)
        }
        .displayName("Low Power Audio")
        .description("Switch NoiceCanceller to its lightweight Low Power audio engine.")
    }
}

struct LowPowerValueProvider: ControlValueProvider {
    var previewValue: Bool { false }

    func currentValue() async throws -> Bool {
        SharedControlSnapshot.read().lowPower
    }
}

struct ToggleLowPowerControlIntent: SetValueIntent {
    static let title: LocalizedStringResource = "Toggle Low Power Audio"
    static let openAppWhenRun = false

    @Parameter(title: "Low Power")
    var value: Bool

    func perform() async throws -> some IntentResult {
        var snap = SharedControlSnapshot.read()
        snap.lowPower = value
        snap.updatedAt = Date().timeIntervalSince1970
        snap.writeAtomically()

        SharedControlSnapshot.postCommand(
            value ? SharedIPC.cmdSetLowPowerOnNotification : SharedIPC.cmdSetLowPowerOffNotification
        )
        ControlCenter.shared.reloadControls(ofKind: LowPowerControl.kind)
        ControlCenter.shared.reloadControls(ofKind: NoiseCleanupControl.kind)
        return .result()
    }
}
