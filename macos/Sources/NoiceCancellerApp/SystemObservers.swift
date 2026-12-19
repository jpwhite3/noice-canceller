import Foundation
import CoreAudio
import IOKit.ps
import Carbon
import ServiceManagement

/// Zero-poll native macOS observers for devices, active call detection, power, and global hotkeys.
@MainActor
final class SystemObservers {
    private let onDevicesChanged: @MainActor () -> Void
    private let onPowerChanged: @MainActor (_ onBattery: Bool, _ systemLowPower: Bool) -> Void
    private let onVirtualMicInUseChanged: @MainActor (_ inUse: Bool) -> Void
    private let onHotkeyDown: @MainActor () -> Void
    private let onHotkeyUp: @MainActor () -> Void
    private let onWidgetToggleBypass: @MainActor () -> Void
    private let onWidgetSetBypass: @MainActor (_ bypass: Bool) -> Void
    private let onWidgetToggleLowPower: @MainActor () -> Void
    private let onWidgetSetLowPower: @MainActor (_ enabled: Bool) -> Void
    private let onWidgetSetPreset: @MainActor (_ preset: TuningPreset) -> Void

    private var powerRunLoopSource: CFRunLoopSource?
    private var virtualMicID: AudioObjectID = kAudioObjectUnknown
    private var devicesListenerInstalled = false
    private var defaultInputListenerInstalled = false
    private var runningListenerInstalled = false
    private var hotKeyRef: EventHotKeyRef?
    private var eventHandlerRef: EventHandlerRef?
    private var powerObserver: NSObjectProtocol?

    init(
        onDevicesChanged: @escaping @MainActor () -> Void,
        onPowerChanged: @escaping @MainActor (_ onBattery: Bool, _ systemLowPower: Bool) -> Void,
        onVirtualMicInUseChanged: @escaping @MainActor (_ inUse: Bool) -> Void,
        onHotkeyDown: @escaping @MainActor () -> Void,
        onHotkeyUp: @escaping @MainActor () -> Void,
        onWidgetToggleBypass: @escaping @MainActor () -> Void,
        onWidgetSetBypass: @escaping @MainActor (_ bypass: Bool) -> Void,
        onWidgetToggleLowPower: @escaping @MainActor () -> Void,
        onWidgetSetLowPower: @escaping @MainActor (_ enabled: Bool) -> Void,
        onWidgetSetPreset: @escaping @MainActor (_ preset: TuningPreset) -> Void
    ) {
        self.onDevicesChanged = onDevicesChanged
        self.onPowerChanged = onPowerChanged
        self.onVirtualMicInUseChanged = onVirtualMicInUseChanged
        self.onHotkeyDown = onHotkeyDown
        self.onHotkeyUp = onHotkeyUp
        self.onWidgetToggleBypass = onWidgetToggleBypass
        self.onWidgetSetBypass = onWidgetSetBypass
        self.onWidgetToggleLowPower = onWidgetToggleLowPower
        self.onWidgetSetLowPower = onWidgetSetLowPower
        self.onWidgetSetPreset = onWidgetSetPreset
    }

    func start() {
        installCoreAudioDeviceListeners()
        refreshVirtualMicClientListener()
        installPowerListeners()
        installGlobalHotkey()
        installDarwinCommandListeners()
    }

    func stop() {
        removeCoreAudioListeners()
        if let src = powerRunLoopSource {
            CFRunLoopRemoveSource(CFRunLoopGetMain(), src, .commonModes)
            powerRunLoopSource = nil
        }
        if let obs = powerObserver {
            NotificationCenter.default.removeObserver(obs)
            powerObserver = nil
        }
        if let hk = hotKeyRef {
            UnregisterEventHotKey(hk)
            hotKeyRef = nil
        }
        if let eh = eventHandlerRef {
            RemoveEventHandler(eh)
            eventHandlerRef = nil
        }
        let center = CFNotificationCenterGetDarwinNotifyCenter()
        CFNotificationCenterRemoveEveryObserver(center, Unmanaged.passUnretained(self).toOpaque())
    }

    // MARK: - Power (IOPowerSources + NSProcessInfo.isLowPowerModeEnabled)

    static func currentOnBattery() -> Bool {
        guard let info = IOPSCopyPowerSourcesInfo()?.takeRetainedValue(),
              let type = IOPSGetProvidingPowerSourceType(info)?.takeRetainedValue() as String?
        else {
            return false
        }
        return type == kIOPSBatteryPowerValue
    }

    static func currentSystemLowPower() -> Bool {
        ProcessInfo.processInfo.isLowPowerModeEnabled
    }

    private func installPowerListeners() {
        let context = Unmanaged.passUnretained(self).toOpaque()
        if let source = IOPSNotificationCreateRunLoopSource({ ctx in
            guard let ctx else { return }
            let me = Unmanaged<SystemObservers>.fromOpaque(ctx).takeUnretainedValue()
            Task { @MainActor in
                me.onPowerChanged(
                    SystemObservers.currentOnBattery(),
                    SystemObservers.currentSystemLowPower()
                )
            }
        }, context)?.takeRetainedValue() {
            powerRunLoopSource = source
            CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
        }

        powerObserver = NotificationCenter.default.addObserver(
            forName: .NSProcessInfoPowerStateDidChange,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.onPowerChanged(Self.currentOnBattery(), Self.currentSystemLowPower())
            }
        }
    }

    // MARK: - CoreAudio Push Listeners (Zero Polling)

    private func installCoreAudioDeviceListeners() {
        let system = AudioObjectID(kAudioObjectSystemObject)
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()

        var devicesAddr = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        if AudioObjectAddPropertyListener(system, &devicesAddr, coreAudioCallback, selfPtr) == noErr {
            devicesListenerInstalled = true
        }

        var defaultInAddr = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultInputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        if AudioObjectAddPropertyListener(system, &defaultInAddr, coreAudioCallback, selfPtr) == noErr {
            defaultInputListenerInstalled = true
        }
    }

    func refreshVirtualMicClientListener() {
        let foundID = findVirtualMicAudioObjectID()
        if foundID != virtualMicID {
            removeRunningListener()
            virtualMicID = foundID
            if virtualMicID != kAudioObjectUnknown {
                var addr = AudioObjectPropertyAddress(
                    mSelector: kAudioDevicePropertyDeviceIsRunningSomewhere,
                    mScope: kAudioObjectPropertyScopeInput,
                    mElement: kAudioObjectPropertyElementMain
                )
                let selfPtr = Unmanaged.passUnretained(self).toOpaque()
                if AudioObjectAddPropertyListener(virtualMicID, &addr, coreAudioCallback, selfPtr) == noErr {
                    runningListenerInstalled = true
                }
            }
        }
        onVirtualMicInUseChanged(Self.isDeviceRunningSomewhere(virtualMicID))
    }

    private func removeRunningListener() {
        if runningListenerInstalled && virtualMicID != kAudioObjectUnknown {
            var addr = AudioObjectPropertyAddress(
                mSelector: kAudioDevicePropertyDeviceIsRunningSomewhere,
                mScope: kAudioObjectPropertyScopeInput,
                mElement: kAudioObjectPropertyElementMain
            )
            let selfPtr = Unmanaged.passUnretained(self).toOpaque()
            AudioObjectRemovePropertyListener(virtualMicID, &addr, coreAudioCallback, selfPtr)
        }
        runningListenerInstalled = false
    }

    private func removeCoreAudioListeners() {
        let system = AudioObjectID(kAudioObjectSystemObject)
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        if devicesListenerInstalled {
            var addr = AudioObjectPropertyAddress(
                mSelector: kAudioHardwarePropertyDevices,
                mScope: kAudioObjectPropertyScopeGlobal,
                mElement: kAudioObjectPropertyElementMain
            )
            AudioObjectRemovePropertyListener(system, &addr, coreAudioCallback, selfPtr)
            devicesListenerInstalled = false
        }
        if defaultInputListenerInstalled {
            var addr = AudioObjectPropertyAddress(
                mSelector: kAudioHardwarePropertyDefaultInputDevice,
                mScope: kAudioObjectPropertyScopeGlobal,
                mElement: kAudioObjectPropertyElementMain
            )
            AudioObjectRemovePropertyListener(system, &addr, coreAudioCallback, selfPtr)
            defaultInputListenerInstalled = false
        }
        removeRunningListener()
    }

    private func handleCoreAudioEvent(selector: AudioObjectPropertySelector) {
        if selector == kAudioDevicePropertyDeviceIsRunningSomewhere {
            onVirtualMicInUseChanged(Self.isDeviceRunningSomewhere(virtualMicID))
        } else {
            refreshVirtualMicClientListener()
            onDevicesChanged()
        }
    }

    private static func isDeviceRunningSomewhere(_ deviceID: AudioObjectID) -> Bool {
        guard deviceID != kAudioObjectUnknown else { return false }
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyDeviceIsRunningSomewhere,
            mScope: kAudioObjectPropertyScopeInput,
            mElement: kAudioObjectPropertyElementMain
        )
        var running: UInt32 = 0
        var size = UInt32(MemoryLayout<UInt32>.size)
        let status = AudioObjectGetPropertyData(deviceID, &addr, 0, nil, &size, &running)
        return status == noErr && running != 0
    }

    private func findVirtualMicAudioObjectID() -> AudioObjectID {
        let system = AudioObjectID(kAudioObjectSystemObject)
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var dataSize: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(system, &addr, 0, nil, &dataSize) == noErr, dataSize > 0 else {
            return kAudioObjectUnknown
        }
        let count = Int(dataSize) / MemoryLayout<AudioObjectID>.size
        var ids = Array(repeating: AudioObjectID(0), count: count)
        guard AudioObjectGetPropertyData(system, &addr, 0, nil, &dataSize, &ids) == noErr else {
            return kAudioObjectUnknown
        }

        for id in ids {
            var nameAddr = AudioObjectPropertyAddress(
                mSelector: kAudioObjectPropertyName,
                mScope: kAudioObjectPropertyScopeGlobal,
                mElement: kAudioObjectPropertyElementMain
            )
            var cfName: Unmanaged<CFString>?
            var nameSize = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
            let ok = AudioObjectGetPropertyData(id, &nameAddr, 0, nil, &nameSize, &cfName)
            if ok == noErr, let name = cfName?.takeRetainedValue() as String?, name == SharedIPC.virtualMicName {
                return id
            }
        }
        return kAudioObjectUnknown
    }

    // MARK: - Global Hotkey ⌃⌥B (supports tap-to-toggle & Hold-to-A/B)

    private func installGlobalHotkey() {
        var eventTypes = [
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed)),
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyReleased)),
        ]
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        let status = InstallEventHandler(
            GetApplicationEventTarget(),
            { _, event, userData -> OSStatus in
                guard let event, let userData else { return noErr }
                let me = Unmanaged<SystemObservers>.fromOpaque(userData).takeUnretainedValue()
                let kind = GetEventKind(event)
                Task { @MainActor in
                    if kind == UInt32(kEventHotKeyPressed) {
                        me.onHotkeyDown()
                    } else if kind == UInt32(kEventHotKeyReleased) {
                        me.onHotkeyUp()
                    }
                }
                return noErr
            },
            eventTypes.count,
            &eventTypes,
            selfPtr,
            &eventHandlerRef
        )
        guard status == noErr else { return }

        let hotKeyID = EventHotKeyID(signature: 0x4E434D43, id: 1) // "NCMC"
        let modifiers = UInt32(controlKey | optionKey)
        let keyCode = UInt32(kVK_ANSI_B)
        RegisterEventHotKey(keyCode, modifiers, hotKeyID, GetApplicationEventTarget(), 0, &hotKeyRef)
    }

    // MARK: - Darwin Commands from Phase 3 Control Center Widgets

    private func installDarwinCommandListeners() {
        let center = CFNotificationCenterGetDarwinNotifyCenter()
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()

        func observe(_ name: String, _ callback: CFNotificationCallback) {
            CFNotificationCenterAddObserver(
                center,
                selfPtr,
                callback,
                name as CFString,
                nil,
                .deliverImmediately
            )
        }

        observe(SharedIPC.cmdToggleBypassNotification) { _, observer, _, _, _ in
            guard let observer else { return }
            let me = Unmanaged<SystemObservers>.fromOpaque(observer).takeUnretainedValue()
            Task { @MainActor in me.onWidgetToggleBypass() }
        }
        observe(SharedIPC.cmdSetBypassOnNotification) { _, observer, _, _, _ in
            guard let observer else { return }
            let me = Unmanaged<SystemObservers>.fromOpaque(observer).takeUnretainedValue()
            Task { @MainActor in me.onWidgetSetBypass(true) }
        }
        observe(SharedIPC.cmdSetBypassOffNotification) { _, observer, _, _, _ in
            guard let observer else { return }
            let me = Unmanaged<SystemObservers>.fromOpaque(observer).takeUnretainedValue()
            Task { @MainActor in me.onWidgetSetBypass(false) }
        }
        observe(SharedIPC.cmdToggleLowPowerNotification) { _, observer, _, _, _ in
            guard let observer else { return }
            let me = Unmanaged<SystemObservers>.fromOpaque(observer).takeUnretainedValue()
            Task { @MainActor in me.onWidgetToggleLowPower() }
        }
        observe(SharedIPC.cmdSetLowPowerOnNotification) { _, observer, _, _, _ in
            guard let observer else { return }
            let me = Unmanaged<SystemObservers>.fromOpaque(observer).takeUnretainedValue()
            Task { @MainActor in me.onWidgetSetLowPower(true) }
        }
        observe(SharedIPC.cmdSetLowPowerOffNotification) { _, observer, _, _, _ in
            guard let observer else { return }
            let me = Unmanaged<SystemObservers>.fromOpaque(observer).takeUnretainedValue()
            Task { @MainActor in me.onWidgetSetLowPower(false) }
        }
        observe(SharedIPC.cmdPresetNaturalNotification) { _, observer, _, _, _ in
            guard let observer else { return }
            let me = Unmanaged<SystemObservers>.fromOpaque(observer).takeUnretainedValue()
            Task { @MainActor in me.onWidgetSetPreset(.natural) }
        }
        observe(SharedIPC.cmdPresetBalancedNotification) { _, observer, _, _, _ in
            guard let observer else { return }
            let me = Unmanaged<SystemObservers>.fromOpaque(observer).takeUnretainedValue()
            Task { @MainActor in me.onWidgetSetPreset(.balanced) }
        }
        observe(SharedIPC.cmdPresetStudioNotification) { _, observer, _, _, _ in
            guard let observer else { return }
            let me = Unmanaged<SystemObservers>.fromOpaque(observer).takeUnretainedValue()
            Task { @MainActor in me.onWidgetSetPreset(.studio) }
        }
    }

    // MARK: - Native Launch at Login (`SMAppService.mainApp`)

    static var launchAtLoginEnabled: Bool {
        SMAppService.mainApp.status == .enabled
    }

    static func setLaunchAtLogin(_ enabled: Bool) -> String? {
        do {
            if enabled {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    fileprivate func forwardCoreAudio(selector: AudioObjectPropertySelector) {
        handleCoreAudioEvent(selector: selector)
    }
}

private func coreAudioCallback(
    _ objectID: AudioObjectID,
    _ numberAddresses: UInt32,
    _ addresses: UnsafePointer<AudioObjectPropertyAddress>,
    _ clientData: UnsafeMutableRawPointer?
) -> OSStatus {
    guard let clientData else { return noErr }
    let me = Unmanaged<SystemObservers>.fromOpaque(clientData).takeUnretainedValue()
    let selector = numberAddresses > 0 ? addresses[0].mSelector : 0
    Task { @MainActor in
        me.forwardCoreAudio(selector: selector)
    }
    return noErr
}
