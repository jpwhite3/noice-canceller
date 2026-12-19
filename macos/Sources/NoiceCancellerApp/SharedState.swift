import Foundation

/// Constants and shared snapshot schema mirrored by Phase 3's Control Center WidgetKit extension.
enum SharedIPC {
    static let appGroupID = "group.com.noicecanceller.shared"
    static let virtualMicName = "NoiceCanceller Mic"
    static let bypassShortcutLabel = "⌃⌥B"

    static let stateChangedNotification = "com.noicecanceller.stateChanged"
    static let cmdToggleBypassNotification = "com.noicecanceller.cmd.toggleBypass"
    static let cmdSetBypassOnNotification = "com.noicecanceller.cmd.setBypassOn"
    static let cmdSetBypassOffNotification = "com.noicecanceller.cmd.setBypassOff"
    static let cmdToggleLowPowerNotification = "com.noicecanceller.cmd.toggleLowPower"
    static let cmdSetLowPowerOnNotification = "com.noicecanceller.cmd.setLowPowerOn"
    static let cmdSetLowPowerOffNotification = "com.noicecanceller.cmd.setLowPowerOff"
    static let cmdPresetNaturalNotification = "com.noicecanceller.cmd.preset.natural"
    static let cmdPresetBalancedNotification = "com.noicecanceller.cmd.preset.balanced"
    static let cmdPresetStudioNotification = "com.noicecanceller.cmd.preset.studio"

    static var sharedStateURL: URL {
        if let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: appGroupID) {
            return container.appendingPathComponent("control-state.json")
        }
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        return appSupport
            .appendingPathComponent("NoiceCanceller", isDirectory: true)
            .appendingPathComponent("control-state.json")
    }
}

/// Lightweight cross-process snapshot written for WidgetKit Control Center tiles.
struct SharedControlSnapshot: Codable, Equatable, Sendable {
    var status: String
    var bypass: Bool
    var lowPower: Bool
    var inUse: Bool
    var presetName: String
    var updatedAt: TimeInterval

    static let empty = SharedControlSnapshot(
        status: "driver_missing",
        bypass: false,
        lowPower: false,
        inUse: false,
        presetName: "Balanced",
        updatedAt: 0
    )

    static func read() -> SharedControlSnapshot {
        guard let data = try? Data(contentsOf: SharedIPC.sharedStateURL),
              let snap = try? JSONDecoder().decode(SharedControlSnapshot.self, from: data)
        else {
            return .empty
        }
        return snap
    }

    static func postCommand(_ name: String) {
        CFNotificationCenterPostNotification(
            CFNotificationCenterGetDarwinNotifyCenter(),
            CFNotificationName(name as CFString),
            nil,
            nil,
            true
        )
    }

    func writeAtomically() {
        let url = SharedIPC.sharedStateURL
        let dir = url.deletingLastPathComponent()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let encoder = JSONEncoder()
        guard let data = try? encoder.encode(self) else { return }
        try? data.write(to: url, options: .atomic)
        CFNotificationCenterPostNotification(
            CFNotificationCenterGetDarwinNotifyCenter(),
            CFNotificationName(SharedIPC.stateChangedNotification as CFString),
            nil,
            nil,
            true
        )
    }
}

/// Device metadata decoded from `nc_engine_snapshot_json`.
struct DeviceInfo: Codable, Identifiable, Equatable, Hashable, Sendable {
    let id: String
    let name: String
    let isDefault: Bool
    let sampleRate: UInt32
    let channels: UInt16

    enum CodingKeys: String, CodingKey {
        case id, name
        case isDefault = "is_default"
        case sampleRate = "sample_rate"
        case channels
    }
}

/// Full engine state decoded from `nc_engine_snapshot_json`.
struct EngineSnapshot: Codable, Equatable, Sendable {
    var status: String
    var error: String?
    var modelWarning: String?
    var monitorWarning: String?
    var followDefaultInput: Bool
    var selectedInputID: String?
    var selectedOutputID: String?
    var monitorEnabled: Bool
    var monitorDeviceID: String?
    var bypass: Bool
    var lowPower: Bool
    var cleanupPct: Float
    var humCut: Bool
    var humFreqHz: UInt32
    var voiceBoostPct: Float
    var mode: String
    var sampleRateHz: UInt32
    var latencyMs: UInt32
    var inputs: [DeviceInfo]
    var outputs: [DeviceInfo]

    enum CodingKeys: String, CodingKey {
        case status, error, bypass, mode, inputs, outputs
        case modelWarning = "model_warning"
        case monitorWarning = "monitor_warning"
        case followDefaultInput = "follow_default_input"
        case selectedInputID = "selected_input_id"
        case selectedOutputID = "selected_output_id"
        case monitorEnabled = "monitor_enabled"
        case monitorDeviceID = "monitor_device_id"
        case lowPower = "low_power"
        case cleanupPct = "cleanup_pct"
        case humCut = "hum_cut"
        case humFreqHz = "hum_freq_hz"
        case voiceBoostPct = "voice_boost_pct"
        case sampleRateHz = "sample_rate_hz"
        case latencyMs = "latency_ms"
    }

    static let empty = EngineSnapshot(
        status: "driver_missing",
        error: nil,
        modelWarning: nil,
        monitorWarning: nil,
        followDefaultInput: true,
        selectedInputID: nil,
        selectedOutputID: nil,
        monitorEnabled: false,
        monitorDeviceID: nil,
        bypass: false,
        lowPower: false,
        cleanupPct: 65,
        humCut: true,
        humFreqHz: 60,
        voiceBoostPct: 20,
        mode: "low_latency",
        sampleRateHz: 48_000,
        latencyMs: 10,
        inputs: [],
        outputs: []
    )
}

/// Zero-allocation meter reading mapped from `NcMeters`.
struct LiveMeters: Equatable, Sendable {
    var inputRMS: Float = 0
    var inputPeak: Float = 0
    var outputRMS: Float = 0
    var outputPeak: Float = 0
    var inputRMSDB: Float = -60
    var outputRMSDB: Float = -60
    var outputPeakDB: Float = -60
    var suppressionDB: Float = 0
    var sampleRateHz: Float = 48_000
}

enum LowPowerSetting: String, CaseIterable, Identifiable, Sendable {
    case auto = "Auto"
    case on = "On"
    case off = "Off"

    var id: String { rawValue }
}

enum TuningPreset: String, CaseIterable, Identifiable, Sendable {
    case natural = "Natural"
    case balanced = "Balanced"
    case studio = "Studio"

    var id: String { rawValue }

    var values: (cleanup: Float, boost: Float) {
        switch self {
        case .natural: return (35, 10)
        case .balanced: return (65, 20)
        case .studio: return (85, 40)
        }
    }

    var symbolName: String {
        switch self {
        case .natural: return "leaf"
        case .balanced: return "slider.horizontal.3"
        case .studio: return "waveform.badge.mic"
        }
    }

    static func matching(cleanup: Float, boost: Float) -> TuningPreset? {
        for preset in Self.allCases {
            let v = preset.values
            if abs(cleanup - v.cleanup) < 0.5 && abs(boost - v.boost) < 0.5 {
                return preset
            }
        }
        return nil
    }
}

enum PopoverViewMode: Equatable, Sendable {
    case main
    case settings
}
