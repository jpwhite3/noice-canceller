import SwiftUI

struct MenuBarPopoverView: View {
    @Bindable var bridge: EngineBridge
    var onRequestResize: ((CGSize) -> Void)? = nil
    var onQuit: (() -> Void)? = nil
    @Environment(\.colorScheme) private var colorScheme
    @State private var showFineTune = false
    @State private var scrollContentHeight: CGFloat = 310
    @State private var launchAtLogin = SystemObservers.launchAtLoginEnabled
    @State private var loginError: String?

    private var accentColor: Color {
        switch bridge.snapshot.status {
        case "driver_missing", "error": return .red
        case "bypassed": return .orange
        case "active": return bridge.snapshot.lowPower ? .blue : .green
        default: return .secondary
        }
    }

    private var maxPanelContentHeight: CGFloat {
        let screenH = NSScreen.main?.visibleFrame.height ?? 900
        // Let the popover fit all cards cleanly with zero scrollbar unless genuinely taller than the screen.
        return max(360, screenH - 180)
    }

    private var needsScroll: Bool {
        scrollContentHeight > maxPanelContentHeight
    }

    var body: some View {
        VStack(spacing: 12) {
            headerRow

            Group {
                if needsScroll {
                    ScrollView(.vertical) {
                        popoverBodyStack
                    }
                    .scrollIndicators(.automatic)
                    .frame(height: maxPanelContentHeight)
                } else {
                    popoverBodyStack
                }
            }

            Divider().opacity(0.45)

            footerRow
        }
        .padding(14)
        .frame(width: 356)
        .background(
            // Subtle legibility scrim preserves Liquid Glass refraction while keeping text crisp on vibrant wallpapers.
            (colorScheme == .dark ? Color.black.opacity(0.28) : Color.white.opacity(0.32))
        )
        .fixedSize(horizontal: true, vertical: true)
        .background(
            GeometryReader { geo in
                Color.clear
                    .onAppear { onRequestResize?(geo.size) }
                    .onChange(of: geo.size) { _, newSize in
                        onRequestResize?(newSize)
                    }
            }
        )
        .onAppear {
            bridge.setPopoverVisible(true)
            launchAtLogin = SystemObservers.launchAtLoginEnabled
        }
        .onDisappear {
            bridge.setPopoverVisible(false)
            bridge.endHoldToAB()
        }
    }

    private var popoverBodyStack: some View {
        VStack(spacing: 10) {
            if bridge.activeView == .main {
                mainContent
            } else {
                settingsContent
            }
        }
        .frame(maxWidth: .infinity)
        .background(
            GeometryReader { innerGeo in
                Color.clear
                    .onAppear { scrollContentHeight = innerGeo.size.height }
                    .onChange(of: innerGeo.size.height) { _, h in
                        if abs(h - scrollContentHeight) > 1.0 {
                            scrollContentHeight = h
                        }
                    }
            }
        )
    }

    // MARK: - Header

    private var headerRow: some View {
        HStack(spacing: 10) {
            if bridge.activeView == .settings {
                Button {
                    withAnimation(.snappy(duration: 0.22)) {
                        bridge.activeView = .main
                    }
                } label: {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 13, weight: .semibold))
                        .frame(width: 26, height: 26)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("Back to controls")

                VStack(alignment: .leading, spacing: 1) {
                    Text("Settings")
                        .font(.system(size: 15, weight: .semibold))
                    Text("NoiceCanceller")
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                }
                Spacer()
            } else {
                // High-contrast status emblem (crisp white SF Symbol inside solid tinted badge).
                ZStack {
                    Circle()
                        .fill(accentColor.gradient)
                        .frame(width: 32, height: 32)
                        .shadow(color: accentColor.opacity(0.35), radius: 6, y: 2)
                    Image(systemName: bridge.menuBarSymbol)
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(.white)
                        .symbolEffect(.pulse, isActive: bridge.isLiveCall)
                }

                VStack(alignment: .leading, spacing: 2) {
                    Text("NoiceCanceller")
                        .font(.system(size: 15, weight: .semibold))
                    HStack(spacing: 4) {
                        Circle()
                            .fill(accentColor)
                            .frame(width: 6, height: 6)
                        Text(bridge.statusSubtitle)
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(.primary.opacity(0.88))
                            .lineLimit(1)
                    }
                }

                Spacer()

                Button {
                    bridge.toggleBypass()
                } label: {
                    Text(SharedIPC.bypassShortcutLabel)
                        .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 3)
                        .background(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .fill(.quaternary.opacity(0.7))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .strokeBorder(Color.primary.opacity(0.16), lineWidth: 0.75)
                        )
                }
                .buttonStyle(.plain)
                .disabled(!bridge.canToggleBypass)
                .help("Tap to toggle bypass, or hold \(SharedIPC.bypassShortcutLabel) to preview raw mic")

                Toggle("Noise Cleanup", isOn: Binding(
                    get: { bridge.canToggleBypass && !bridge.snapshot.bypass },
                    set: { enabled in bridge.setBypass(!enabled, showHUD: true) }
                ))
                .toggleStyle(.switch)
                .labelsHidden()
                .tint(bridge.snapshot.lowPower ? .blue : .green)
                .disabled(!bridge.canToggleBypass)

                Button {
                    launchAtLogin = SystemObservers.launchAtLoginEnabled
                    withAnimation(.snappy(duration: 0.22)) {
                        bridge.activeView = .settings
                    }
                } label: {
                    Image(systemName: "gearshape")
                        .font(.system(size: 13.5, weight: .medium))
                        .foregroundStyle(.secondary)
                        .frame(width: 26, height: 26)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("Settings")
            }
        }
    }

    // MARK: - Main View

    private var mainContent: some View {
        VStack(spacing: 10) {
            if bridge.snapshot.status == "driver_missing" {
                driverBanner
            } else if let err = bridge.snapshot.error {
                errorBanner(err)
            }

            if let warn = bridge.snapshot.modelWarning {
                warningBanner(warn)
            }

            // Centerpiece Live Waveform (Hold for Raw A/B)
            LiveWaveformView(
                meters: bridge.meters,
                tint: accentColor,
                isActive: bridge.isActive,
                isHoldingAB: bridge.holdToABActive,
                onHoldStart: { bridge.beginHoldToAB() },
                onHoldEnd: { bridge.endHoldToAB() }
            )

            // Preset Strip (honestly shows Custom when sliders diverge)
            presetSection

            // Input & Output routing card
            routingCard

            // Progressive Disclosure: Fine Tune
            fineTuneSection

            // Monitor & Preview 3s
            monitorCard
        }
    }

    private var driverBanner: some View {
        HStack(spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
            Text("Install NoiceCanceller Mic to start cleaning your voice.")
                .font(.system(size: 11.5))
                .foregroundStyle(.primary)
            Spacer()
            Button("Refresh") { bridge.refreshDevices() }
                .controlSize(.small)
        }
        .padding(10)
        .background(Color.orange.opacity(0.14), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func errorBanner(_ message: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(message)
                .font(.system(size: 11.5))
                .foregroundStyle(.red)
            HStack {
                Button("Retry") { bridge.refreshDevices() }
                    .controlSize(.small)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(Color.red.opacity(0.14), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func warningBanner(_ message: String) -> some View {
        Text(message)
            .font(.system(size: 11))
            .foregroundStyle(.orange)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(8)
            .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }

    private var presetSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Preset")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(.secondary)
                if bridge.activePreset == nil {
                    Text("Custom")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1.5)
                        .background(.quaternary, in: Capsule())
                }
                Spacer()
            }

            HStack(spacing: 6) {
                ForEach(TuningPreset.allCases) { preset in
                    let isSelected = bridge.activePreset == preset
                    Button {
                        withAnimation(.snappy(duration: 0.18)) {
                            bridge.applyPreset(preset)
                        }
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: preset.symbolName)
                                .font(.system(size: 11, weight: .semibold))
                            Text(preset.rawValue)
                                .font(.system(size: 11.5, weight: .medium))
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 7)
                        .foregroundStyle(isSelected ? .white : .primary)
                        .background(
                            RoundedRectangle(cornerRadius: 9, style: .continuous)
                                .fill(isSelected ? accentColor : Color.primary.opacity(0.06))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 9, style: .continuous)
                                .strokeBorder(isSelected ? .clear : Color.primary.opacity(0.08), lineWidth: 1)
                        )
                    }
                    .buttonStyle(.plain)
                    .disabled(!bridge.isActive)
                }
            }
        }
    }

    private var routingCard: some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "mic.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
                    .frame(width: 16)

                Picker("Input", selection: Binding(
                    get: { bridge.snapshot.followDefaultInput ? "__default__" : (bridge.snapshot.selectedInputID ?? "__default__") },
                    set: { next in
                        if next == "__default__" {
                            bridge.selectDefaultInput()
                        } else {
                            bridge.selectInput(id: next)
                        }
                    }
                )) {
                    Text(defaultInputLabel).tag("__default__")
                    if !bridge.snapshot.inputs.isEmpty {
                        Divider()
                        ForEach(bridge.snapshot.inputs) { dev in
                            Text(dev.name).tag(dev.id)
                        }
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .frame(maxWidth: .infinity, alignment: .leading)
            }

            if bridge.snapshot.status != "driver_missing" {
                Divider().opacity(0.5)
                HStack(spacing: 6) {
                    Image(systemName: "arrow.right")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                    Text(selectedOutputName)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                    Spacer()
                    if bridge.showRoutingTip {
                        Text("Pick in Zoom / Meet")
                            .font(.system(size: 10))
                            .foregroundStyle(.tertiary)
                        Button {
                            withAnimation(.snappy) { bridge.showRoutingTip = false }
                        } label: {
                            Image(systemName: "xmark")
                                .font(.system(size: 8.5, weight: .bold))
                                .foregroundStyle(.tertiary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Dismiss tip")
                    }
                }
            }
        }
        .padding(10)
        .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private var fineTuneSection: some View {
        VStack(spacing: 8) {
            Button {
                withAnimation(.snappy(duration: 0.22)) {
                    showFineTune.toggle()
                }
            } label: {
                HStack {
                    Text("Fine Tune")
                        .font(.system(size: 12, weight: .semibold))
                    Spacer()
                    Text("\(Int(bridge.snapshot.cleanupPct.rounded()))% · \(bridge.snapshot.lowPower ? "Low Power" : "Full")")
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(.secondary)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                        .rotationEffect(.degrees(showFineTune ? 90 : 0))
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if showFineTune {
                VStack(spacing: 10) {
                    sliderRow(
                        title: "Noise Cleanup",
                        value: Double(bridge.snapshot.cleanupPct),
                        defaultValue: 65,
                        onChange: { bridge.updateParams(cleanupPct: Float($0)) }
                    )
                    sliderRow(
                        title: "Voice Boost",
                        value: Double(bridge.snapshot.voiceBoostPct),
                        defaultValue: 20,
                        onChange: { bridge.updateParams(voiceBoostPct: Float($0)) }
                    )

                    Divider().opacity(0.5)

                    HStack {
                        VStack(alignment: .leading, spacing: 1) {
                            Text("Hum Cut")
                                .font(.system(size: 12))
                            Button {
                                let next: UInt32 = bridge.snapshot.humFreqHz == 60 ? 50 : 60
                                bridge.updateParams(humFreqHz: next)
                            } label: {
                                Text("\(bridge.snapshot.humFreqHz) Hz ›")
                                    .font(.system(size: 10.5))
                                    .foregroundStyle(.secondary)
                            }
                            .buttonStyle(.plain)
                        }
                        Spacer()
                        Toggle("Hum Cut", isOn: Binding(
                            get: { bridge.snapshot.humCut },
                            set: { bridge.updateParams(humCut: $0) }
                        ))
                        .toggleStyle(.switch)
                        .labelsHidden()
                        .controlSize(.small)
                        .tint(accentColor)
                    }

                    Divider().opacity(0.5)

                    HStack {
                        VStack(alignment: .leading, spacing: 1) {
                            Text("Low Power")
                                .font(.system(size: 12))
                            Text(lowPowerSubtitle)
                                .font(.system(size: 10.5, weight: bridge.snapshot.lowPower ? .medium : .regular))
                                .foregroundStyle(bridge.snapshot.lowPower ? Color.primary.opacity(0.82) : Color.secondary)
                        }
                        Spacer()
                        Picker("Low Power", selection: Binding(
                            get: { bridge.lowPowerSetting },
                            set: { bridge.setLowPowerSetting($0) }
                        )) {
                            ForEach(LowPowerSetting.allCases) { opt in
                                Text(opt.rawValue).tag(opt)
                            }
                        }
                        .pickerStyle(.segmented)
                        .labelsHidden()
                        .frame(width: 146)
                    }
                }
                .padding(.top, 4)
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .padding(10)
        .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func sliderRow(
        title: String,
        value: Double,
        defaultValue: Double,
        onChange: @escaping @MainActor @Sendable (Double) -> Void
    ) -> some View {
        VStack(spacing: 3) {
            HStack {
                Text(title)
                    .font(.system(size: 12))
                    .foregroundStyle(bridge.isActive ? .primary : .secondary)
                Spacer()
                Text("\(Int(value.rounded()))%")
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(.secondary)
            }
            Slider(
                value: Binding(get: { value }, set: onChange),
                in: 0...100
            )
            .tint(accentColor)
            .disabled(!bridge.isActive)
            .onTapGesture(count: 2) { onChange(defaultValue) }
        }
    }

    private var monitorCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 1) {
                    Text("Monitor")
                        .font(.system(size: 12, weight: .medium))
                    Text("Headphones only · A/B")
                        .font(.system(size: 10.5))
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Button {
                    if bridge.micTestRemaining != nil {
                        bridge.stopMicTest()
                    } else {
                        bridge.startMicTest()
                    }
                } label: {
                    Text(bridge.micTestRemaining.map { String(format: "Stop · %.1fs", $0) } ?? "Preview 3s")
                        .font(.system(size: 11, weight: .medium))
                }
                .buttonStyle(.bordered)
                .tint(bridge.micTestRemaining != nil ? .orange : .secondary)
                .controlSize(.small)

                Toggle("Monitor", isOn: Binding(
                    get: { bridge.snapshot.monitorEnabled },
                    set: { enabled in
                        let candidates = bridge.snapshot.outputs.filter { $0.id != bridge.snapshot.selectedOutputID }
                        let target = bridge.snapshot.monitorDeviceID ?? candidates.first(where: { $0.isDefault })?.id ?? candidates.first?.id
                        bridge.setMonitor(enabled: enabled, deviceID: target)
                    }
                ))
                .toggleStyle(.switch)
                .labelsHidden()
                .controlSize(.small)
                .tint(.orange)
            }

            if bridge.snapshot.monitorEnabled {
                Text("Use headphones to avoid speaker feedback.")
                    .font(.system(size: 10.5))
                    .foregroundStyle(.orange)
            }
            if let warn = bridge.snapshot.monitorWarning {
                Text(warn)
                    .font(.system(size: 10.5))
                    .foregroundStyle(.orange)
            }
        }
        .padding(10)
        .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(bridge.snapshot.monitorEnabled ? Color.orange.opacity(0.55) : .clear, lineWidth: 1)
        )
    }

    // MARK: - Settings View

    private var settingsContent: some View {
        VStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 8) {
                Text("AUDIO ENGINE")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(.secondary)

                HStack {
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Full Quality Mode")
                            .font(.system(size: 12))
                        Text(bridge.snapshot.lowPower ? "Overridden while Low Power is on" : "Used when Low Power is off")
                            .font(.system(size: 10.5))
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Picker("Mode", selection: Binding(
                        get: { bridge.snapshot.mode },
                        set: { bridge.updateParams(mode: $0) }
                    )) {
                        Text("Low-Lat").tag("low_latency")
                        Text("Quality").tag("quality")
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(width: 136)
                    .disabled(bridge.snapshot.lowPower)
                }

                Divider().opacity(0.5)

                HStack {
                    Text("Hum Filter Frequency")
                        .font(.system(size: 12))
                    Spacer()
                    Picker("Hum", selection: Binding(
                        get: { bridge.snapshot.humFreqHz },
                        set: { bridge.updateParams(humFreqHz: $0) }
                    )) {
                        Text("60 Hz").tag(UInt32(60))
                        Text("50 Hz").tag(UInt32(50))
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(width: 118)
                    .disabled(!bridge.snapshot.humCut)
                }
            }
            .padding(10)
            .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: 12, style: .continuous))

            VStack(alignment: .leading, spacing: 8) {
                Text("VIRTUAL MIC OUTPUT")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(.secondary)
                Text("Keep set to NoiceCanceller Mic unless routing to another virtual device.")
                    .font(.system(size: 10.5))
                    .foregroundStyle(.secondary)
                HStack {
                    Picker("Output", selection: Binding(
                        get: { bridge.snapshot.selectedOutputID ?? "" },
                        set: { bridge.selectOutput(id: $0) }
                    )) {
                        ForEach(bridge.snapshot.outputs) { dev in
                            Text(dev.name).tag(dev.id)
                        }
                    }
                    .labelsHidden()
                    Button("Refresh") { bridge.refreshDevices() }
                        .controlSize(.small)
                }
            }
            .padding(10)
            .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: 12, style: .continuous))

            VStack(alignment: .leading, spacing: 8) {
                Text("SYSTEM")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(.secondary)
                Toggle("Launch at Login", isOn: Binding(
                    get: { launchAtLogin },
                    set: { next in
                        if let err = SystemObservers.setLaunchAtLogin(next) {
                            loginError = err
                        } else {
                            loginError = nil
                            launchAtLogin = next
                        }
                    }
                ))
                .font(.system(size: 12))

                if let loginError {
                    Text(loginError)
                        .font(.system(size: 10.5))
                        .foregroundStyle(.orange)
                }

                Divider().opacity(0.5)
                HStack {
                    Text("Shortcut")
                        .font(.system(size: 12))
                    Spacer()
                    Text("Tap \(SharedIPC.bypassShortcutLabel) · Hold A/B")
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
            }
            .padding(10)
            .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        }
    }

    // MARK: - Footer

    private var footerRow: some View {
        HStack {
            Text("\(bridge.snapshot.sampleRateHz / 1000) kHz · ~\(bridge.snapshot.latencyMs) ms")
                .font(.system(size: 10.5, design: .monospaced))
                .foregroundStyle(.tertiary)
            Spacer()
            Text(appVersionLabel)
                .font(.system(size: 10.5))
                .foregroundStyle(.secondary.opacity(0.8))
            Text("·")
                .foregroundStyle(.tertiary)
            Button("Quit") {
                if let onQuit {
                    onQuit()
                } else {
                    bridge.shutdown()
                    NSApplication.shared.terminate(nil)
                }
            }
            .buttonStyle(.plain)
            .font(.system(size: 10.5, weight: .medium))
            .foregroundStyle(.secondary)
            .keyboardShortcut("q", modifiers: .command)
        }
    }

    private var appVersionLabel: String {
        let ver = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.2.0"
        let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
        return "v\(ver) (\(build))"
    }

    private var defaultInputLabel: String {
        if let def = bridge.snapshot.inputs.first(where: { $0.isDefault }) {
            return "Default (\(def.name))"
        }
        return "System Default"
    }

    private var selectedOutputName: String {
        bridge.snapshot.outputs.first(where: { $0.id == bridge.snapshot.selectedOutputID })?.name ?? "Not installed"
    }

    private var lowPowerSubtitle: String {
        switch bridge.lowPowerSetting {
        case .auto:
            if bridge.systemLowPower { return "Auto · System Low Power" }
            return bridge.onBattery ? "Auto · On battery" : "Auto when unplugged"
        case .on: return "Manual · Battery Saver"
        case .off: return "Manual · Full Quality"
        }
    }
}
