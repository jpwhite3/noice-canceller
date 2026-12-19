import Foundation
import Observation
import NoiceEngine
import WidgetKit

/// Thread-safe holder around the opaque `NcEngine*` handle (`NcEngine` is internally `Mutex`-synchronized).
private final class EngineHandleBox: @unchecked Sendable {
    let pointer: OpaquePointer

    init(_ pointer: OpaquePointer) {
        self.pointer = pointer
    }

    func meters() -> LiveMeters {
        let m = nc_engine_meters(pointer)
        return LiveMeters(
            inputRMS: m.input_rms,
            inputPeak: m.input_peak,
            outputRMS: m.output_rms,
            outputPeak: m.output_peak,
            inputRMSDB: m.input_rms_db,
            outputRMSDB: m.output_rms_db,
            outputPeakDB: m.output_peak_db,
            suppressionDB: m.suppression_db,
            sampleRateHz: m.sample_rate_hz
        )
    }

    func snapshotJSON() -> EngineSnapshot? {
        guard let cStr = nc_engine_snapshot_json(pointer) else { return nil }
        let json = String(cString: cStr)
        nc_string_free(cStr)
        guard let data = json.data(using: .utf8) else { return nil }
        return try? JSONDecoder().decode(EngineSnapshot.self, from: data)
    }

    func destroy() {
        nc_engine_destroy(pointer)
    }
}

/// Safe `@MainActor` Observable wrapper around the Rust `libnoice_engine` C ABI.
///
/// All potentially blocking engine lifecycle operations (model loading, `cpal` stream restart,
/// `AudioSession::stop()` joins) run on a dedicated serial background queue so `@MainActor`
/// never stalls or triggers priority-inversion hang warnings.
@MainActor
@Observable
final class EngineBridge {
    private(set) var snapshot: EngineSnapshot = .empty
    private(set) var meters: LiveMeters = LiveMeters()
    private(set) var onBattery: Bool = false
    private(set) var systemLowPower: Bool = false
    private(set) var isVirtualMicInUse: Bool = false
    private(set) var lowPowerSetting: LowPowerSetting = .auto
    private(set) var micTestRemaining: Double? = nil
    private(set) var holdToABActive: Bool = false
    var activeView: PopoverViewMode = .main
    var showRoutingTip: Bool = true

    @ObservationIgnored private var handleBox: EngineHandleBox?
    // Match Rust DSP worker thread QoS (`.default`) to avoid priority-inversion warnings when joining on restart/stop.
    @ObservationIgnored private let engineQueue = DispatchQueue(label: "com.noicecanceller.engine", qos: .default)
    @ObservationIgnored private var observers: SystemObservers?
    @ObservationIgnored private var healthTimer: Timer?
    @ObservationIgnored private var meterTimer: Timer?
    @ObservationIgnored private var micTestDeadline: Date?
    @ObservationIgnored private var micTestPrevMonitor: Bool = false
    @ObservationIgnored private var hotkeyPressedAt: Date?
    @ObservationIgnored private var hotkeyHoldEnteredAB: Bool = false
    @ObservationIgnored private var bypassBeforeHold: Bool = false
    @ObservationIgnored private var lastSharedSnapshot: SharedControlSnapshot?
    @ObservationIgnored private var lastAnnouncedInputID: String?
    @ObservationIgnored let hud = HudOverlay()

    static weak var shared: EngineBridge?

    init() {
        onBattery = SystemObservers.currentOnBattery()
        systemLowPower = SystemObservers.currentSystemLowPower()
        let initialLP = onBattery || systemLowPower

        if let raw = nc_engine_create(nil) {
            let box = EngineHandleBox(raw)
            handleBox = box
            // Start device enumeration & model loading off `@MainActor` to eliminate launch hangs.
            engineQueue.async { [weak self] in
                nc_engine_set_low_power(box.pointer, initialLP)
                nc_engine_refresh_devices(box.pointer)
                let snap = box.snapshotJSON()
                Task { @MainActor [weak self] in
                    if let snap {
                        self?.applySnapshot(snap)
                    }
                }
            }
        }

        let obs = SystemObservers(
            onDevicesChanged: { [weak self] in self?.refreshDevices() },
            onPowerChanged: { [weak self] batt, sysLP in self?.handlePowerChange(onBattery: batt, systemLowPower: sysLP) },
            onVirtualMicInUseChanged: { [weak self] inUse in self?.handleVirtualMicInUse(inUse) },
            onHotkeyDown: { [weak self] in self?.handleHotkeyDown() },
            onHotkeyUp: { [weak self] in self?.handleHotkeyUp() },
            onWidgetToggleBypass: { [weak self] in self?.toggleBypass() },
            onWidgetSetBypass: { [weak self] bypass in self?.setBypass(bypass, showHUD: true) },
            onWidgetToggleLowPower: { [weak self] in self?.toggleLowPowerManual() },
            onWidgetSetLowPower: { [weak self] on in self?.setLowPowerSetting(on ? .on : .off) },
            onWidgetSetPreset: { [weak self] preset in self?.applyPreset(preset) }
        )
        obs.start()
        observers = obs
        Self.shared = self

        let ht = Timer(timeInterval: 1.0, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.tickHealth() }
        }
        RunLoop.main.add(ht, forMode: .common)
        healthTimer = ht
    }

    func shutdown() {
        healthTimer?.invalidate()
        healthTimer = nil
        meterTimer?.invalidate()
        meterTimer = nil
        observers?.stop()
        observers = nil
        if let box = handleBox {
            handleBox = nil
            engineQueue.async {
                box.destroy()
            }
        }
    }

    // MARK: - Computed UI Semantics

    var effectiveLowPower: Bool {
        switch lowPowerSetting {
        case .auto: return onBattery || systemLowPower
        case .on: return true
        case .off: return false
        }
    }

    var canToggleBypass: Bool {
        snapshot.status == "active" || snapshot.status == "bypassed"
    }

    var isActive: Bool {
        snapshot.status == "active"
    }

    var isLiveCall: Bool {
        isActive && (isVirtualMicInUse || snapshot.monitorEnabled)
    }

    var activePreset: TuningPreset? {
        TuningPreset.matching(cleanup: snapshot.cleanupPct, boost: snapshot.voiceBoostPct)
    }

    var menuBarSymbol: String {
        switch snapshot.status {
        case "driver_missing", "error": return "exclamationmark.triangle.fill"
        case "bypassed": return "waveform.slash"
        case "active": return snapshot.lowPower ? "waveform.low" : "waveform"
        default: return "waveform"
        }
    }

    var statusSubtitle: String {
        switch snapshot.status {
        case "driver_missing": return "Virtual mic missing"
        case "error": return snapshot.error ?? "Audio device error"
        case "bypassed": return holdToABActive ? "Raw A/B Preview" : "Bypassed · Raw audio"
        case "active":
            if snapshot.lowPower {
                return isVirtualMicInUse ? "Low Power · On Call" : "Low Power · Ready"
            }
            return isVirtualMicInUse ? "Active · On Call" : "Ready · Idle"
        default: return "Starting…"
        }
    }

    // MARK: - Meter Lifecycle (zero timer work when popover is closed)

    func setPopoverVisible(_ visible: Bool) {
        if visible {
            startMeterSampling()
        } else {
            stopMeterSampling()
        }
    }

    private func startMeterSampling() {
        guard meterTimer == nil else { return }
        sampleMeters()
        let interval: TimeInterval = snapshot.lowPower ? 0.040 : 0.025
        let mt = Timer(timeInterval: interval, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.sampleMeters() }
        }
        // Schedule in `.common` so meters keep updating smoothly during mouse press-and-hold (Raw A/B) & scrolling.
        RunLoop.main.add(mt, forMode: .common)
        meterTimer = mt
    }

    private func stopMeterSampling() {
        meterTimer?.invalidate()
        meterTimer = nil
    }

    private func sampleMeters() {
        if let box = handleBox {
            // Pure lock-free atomic reads — zero blocking or allocations.
            meters = box.meters()
        }
        if let deadline = micTestDeadline {
            let rem = deadline.timeIntervalSinceNow
            if rem <= 0 {
                stopMicTest()
            } else {
                micTestRemaining = rem
            }
        }
    }

    // MARK: - Async Engine Commands

    private func runEngineWork(_ work: @escaping @Sendable (EngineHandleBox) -> Void) {
        guard let box = handleBox else { return }
        engineQueue.async { [weak self] in
            work(box)
            let snap = box.snapshotJSON()
            Task { @MainActor [weak self] in
                if let snap {
                    self?.applySnapshot(snap)
                }
            }
        }
    }

    private func tickHealth() {
        if let deadline = micTestDeadline, Date() >= deadline {
            stopMicTest()
        }
        runEngineWork { box in
            nc_engine_tick(box.pointer)
        }
    }

    func refreshDevices() {
        runEngineWork { box in
            nc_engine_refresh_devices(box.pointer)
        }
    }

    func toggleBypass() {
        guard canToggleBypass else { return }
        setBypass(!snapshot.bypass, showHUD: true)
    }

    func setBypass(_ bypass: Bool, showHUD: Bool = false) {
        guard let box = handleBox, canToggleBypass else { return }
        // Optimistic immediate UI update; atomic flag flips synchronously with zero blocking.
        nc_engine_set_bypass(box.pointer, bypass)
        snapshot.bypass = bypass
        snapshot.status = bypass ? "bypassed" : "active"
        publishSharedStateIfChanged()
        if showHUD {
            hud.show(bypass ? .bypassed : (snapshot.lowPower ? .lowPowerOn : .noiseCleanupOn))
        }
    }

    func beginHoldToAB() {
        guard canToggleBypass, !holdToABActive else { return }
        bypassBeforeHold = snapshot.bypass
        holdToABActive = true
        if !bypassBeforeHold {
            setBypass(true, showHUD: false)
            hud.show(.rawAB)
        }
    }

    func endHoldToAB() {
        guard holdToABActive else { return }
        holdToABActive = false
        if !bypassBeforeHold {
            setBypass(false, showHUD: false)
        }
    }

    func applyPreset(_ preset: TuningPreset) {
        let v = preset.values
        updateParams(cleanupPct: v.cleanup, voiceBoostPct: v.boost)
    }

    func updateParams(
        cleanupPct: Float? = nil,
        humCut: Bool? = nil,
        humFreqHz: UInt32? = nil,
        voiceBoostPct: Float? = nil,
        mode: String? = nil
    ) {
        let c = cleanupPct ?? snapshot.cleanupPct
        let hc = humCut ?? snapshot.humCut
        let freqVal = humFreqHz ?? snapshot.humFreqHz
        let hf: UInt8 = freqVal == 50 ? 1 : 0
        let vb = voiceBoostPct ?? snapshot.voiceBoostPct
        let modeStr = mode ?? snapshot.mode
        let m: UInt8 = modeStr == "quality" ? 1 : 0

        snapshot.cleanupPct = c
        snapshot.humCut = hc
        snapshot.humFreqHz = freqVal
        snapshot.voiceBoostPct = vb
        snapshot.mode = modeStr
        publishSharedStateIfChanged()

        runEngineWork { box in
            nc_engine_set_params(box.pointer, c, hc, hf, vb, m)
        }
    }

    func setLowPowerSetting(_ setting: LowPowerSetting) {
        let wasActive = snapshot.lowPower
        lowPowerSetting = setting
        applyEffectiveLowPower(wasActive: wasActive, fromBatteryEvent: false)
    }

    func toggleLowPowerManual() {
        let next: LowPowerSetting = snapshot.lowPower ? .off : .on
        setLowPowerSetting(next)
    }

    private func handlePowerChange(onBattery: Bool, systemLowPower: Bool) {
        let wasActive = snapshot.lowPower
        self.onBattery = onBattery
        self.systemLowPower = systemLowPower
        if lowPowerSetting == .auto {
            applyEffectiveLowPower(wasActive: wasActive, fromBatteryEvent: true)
        }
    }

    private func applyEffectiveLowPower(wasActive: Bool, fromBatteryEvent: Bool) {
        let next = effectiveLowPower
        snapshot.lowPower = next
        publishSharedStateIfChanged()
        runEngineWork { box in
            nc_engine_set_low_power(box.pointer, next)
        }
        if wasActive != next && isActive {
            if fromBatteryEvent {
                hud.show(next ? .lowPowerAutoBattery : .fullQualityAutoAC)
            } else {
                hud.show(next ? .lowPowerOn : .fullQualityOn)
            }
        }
        if meterTimer != nil {
            stopMeterSampling()
            startMeterSampling()
        }
    }

    /// Single lock-free atomic meter read used by the adaptive menu-bar icon animator.
    func quickMeters() -> LiveMeters {
        handleBox?.meters() ?? LiveMeters()
    }

    private func handleVirtualMicInUse(_ inUse: Bool) {
        let wasInUse = isVirtualMicInUse
        isVirtualMicInUse = inUse
        if !wasInUse && inUse && isActive {
            hud.show(.callStarted(lowPower: snapshot.lowPower))
        }
        publishSharedStateIfChanged()
    }

    func selectDefaultInput() {
        runEngineWork { box in
            nc_engine_select_default_input(box.pointer)
        }
    }

    func selectInput(id: String) {
        runEngineWork { box in
            id.withCString { ptr in _ = nc_engine_select_input(box.pointer, ptr) }
        }
    }

    func selectOutput(id: String) {
        runEngineWork { box in
            id.withCString { ptr in _ = nc_engine_select_output(box.pointer, ptr) }
        }
    }

    @discardableResult
    func setMonitor(enabled: Bool, deviceID: String?) -> String? {
        if !enabled {
            micTestDeadline = nil
            micTestRemaining = nil
        }
        runEngineWork { box in
            let errPtr: UnsafeMutablePointer<CChar>? = deviceID.flatMap { id in
                id.withCString { ptr in nc_engine_set_monitor(box.pointer, enabled, ptr) }
            } ?? nc_engine_set_monitor(box.pointer, enabled, nil)
            if let errPtr {
                nc_string_free(errPtr)
            }
        }
        return nil
    }

    func startMicTest() {
        let candidates = snapshot.outputs.filter { $0.id != snapshot.selectedOutputID }
        let targetID = snapshot.monitorDeviceID.flatMap { id in
            candidates.contains(where: { $0.id == id }) ? id : nil
        } ?? candidates.first(where: { $0.isDefault })?.id ?? candidates.first?.id

        micTestPrevMonitor = snapshot.monitorEnabled
        if !snapshot.monitorEnabled {
            setMonitor(enabled: true, deviceID: targetID)
        }
        micTestDeadline = Date().addingTimeInterval(3.0)
        micTestRemaining = 3.0
    }

    func stopMicTest() {
        micTestDeadline = nil
        micTestRemaining = nil
        if !micTestPrevMonitor {
            setMonitor(enabled: false, deviceID: snapshot.monitorDeviceID)
        }
    }

    // MARK: - Tap vs Hold ⌃⌥B

    private func handleHotkeyDown() {
        hotkeyPressedAt = Date()
        hotkeyHoldEnteredAB = false
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(280))
            guard let self, let pressed = self.hotkeyPressedAt, !self.hotkeyHoldEnteredAB else { return }
            if Date().timeIntervalSince(pressed) >= 0.27 && !self.snapshot.bypass {
                self.hotkeyHoldEnteredAB = true
                self.beginHoldToAB()
            }
        }
    }

    private func handleHotkeyUp() {
        defer { hotkeyPressedAt = nil }
        if hotkeyHoldEnteredAB {
            hotkeyHoldEnteredAB = false
            endHoldToAB()
        } else {
            toggleBypass()
        }
    }

    // MARK: - Snapshot Sync

    private func applySnapshot(_ decoded: EngineSnapshot) {
        let prevInput = lastAnnouncedInputID
        if let nextID = decoded.selectedInputID, nextID != prevInput {
            lastAnnouncedInputID = nextID
            // Announce hot-swapped mics via Dynamic Island pill (skip initial boot).
            if prevInput != nil, let dev = decoded.inputs.first(where: { $0.id == nextID }) {
                let short = dev.name.count > 24 ? String(dev.name.prefix(23)) + "…" : dev.name
                hud.show(.micSwitched(name: short))
            }
        }
        snapshot = decoded
        publishSharedStateIfChanged()
    }

    private func publishSharedStateIfChanged() {
        let shared = SharedControlSnapshot(
            status: snapshot.status,
            bypass: snapshot.bypass,
            lowPower: snapshot.lowPower,
            inUse: isVirtualMicInUse,
            presetName: activePreset?.rawValue ?? "Custom",
            updatedAt: Date().timeIntervalSince1970
        )
        if shared != lastSharedSnapshot {
            lastSharedSnapshot = shared
            shared.writeAtomically()
            if #available(macOS 26.0, *) {
                ControlCenter.shared.reloadAllControls()
            }
        }
    }
}
