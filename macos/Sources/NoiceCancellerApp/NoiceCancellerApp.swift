import AppKit
import SwiftUI

@main
struct NoiceCancellerNativeApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    var body: some Scene {
        Settings {
            EmptyView()
        }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSPopoverDelegate {
    private var bridge: EngineBridge?
    private var statusItem: NSStatusItem?
    private var popover: NSPopover?
    private var contextMenu: NSMenu?
    private var iconTimer: Timer?
    private var animPhase: CGFloat = 0
    private var lastRenderedMode: MenuBarIconMode?
    private var currentTickInterval: TimeInterval = 0.45

    private var statusMenuItem: NSMenuItem?
    private var bypassMenuItem: NSMenuItem?
    private var lowPowerMenuItem: NSMenuItem?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)

        let bridge = EngineBridge()
        self.bridge = bridge

        let popover = NSPopover()
        popover.behavior = .transient
        popover.animates = true
        popover.delegate = self

        let rootView = MenuBarPopoverView(
            bridge: bridge,
            onRequestResize: { [weak self] size in
                self?.resizePopover(to: size)
            },
            onQuit: { [weak self] in
                self?.quitApp()
            }
        )
        let hosting = NSHostingController(rootView: rootView)
        hosting.sizingOptions = []
        popover.contentViewController = hosting
        popover.contentSize = NSSize(width: 348, height: 390)
        self.popover = popover

        let item = NSStatusBar.system.statusItem(withLength: 28)
        if let button = item.button {
            button.target = self
            button.action = #selector(handleStatusButtonClick(_:))
            button.sendAction(on: [.leftMouseUp, .rightMouseUp])
            button.imagePosition = .imageOnly
        }
        self.statusItem = item
        self.contextMenu = buildContextMenu()

        updateStatusItemAppearance()
        scheduleIconTimer(interval: 0.45)
    }

    func applicationWillTerminate(_ notification: Notification) {
        iconTimer?.invalidate()
        iconTimer = nil
        bridge?.shutdown()
    }

    private func scheduleIconTimer(interval: TimeInterval) {
        guard iconTimer == nil || abs(currentTickInterval - interval) > 0.02 else { return }
        iconTimer?.invalidate()
        currentTickInterval = interval
        let timer = Timer(timeInterval: interval, repeats: true) { [weak self] _ in
            Task { @MainActor in
                self?.updateStatusItemAppearance()
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        iconTimer = timer
    }

    @objc private func handleStatusButtonClick(_ sender: NSStatusBarButton) {
        guard let event = NSApp.currentEvent else {
            togglePopover(relativeTo: sender)
            return
        }
        if event.type == .rightMouseUp || (event.type == .leftMouseUp && event.modifierFlags.contains(.control)) {
            popover?.performClose(nil)
            showContextMenu(at: sender)
        } else {
            togglePopover(relativeTo: sender)
        }
    }

    private func togglePopover(relativeTo button: NSStatusBarButton) {
        guard let popover else { return }
        if popover.isShown {
            popover.performClose(nil)
            bridge?.setPopoverVisible(false)
            bridge?.endHoldToAB()
        } else {
            bridge?.activeView = .main
            bridge?.setPopoverVisible(true)
            updateStatusItemAppearance()
            popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
            popover.contentViewController?.view.window?.makeKey()
        }
    }

    func popoverDidClose(_ notification: Notification) {
        bridge?.setPopoverVisible(false)
        bridge?.endHoldToAB()
    }

    private func resizePopover(to preferred: CGSize) {
        guard let popover else { return }
        let maxHeight = (NSScreen.main?.visibleFrame.height ?? 900) - 60
        let clampedH = min(max(preferred.height, 260), maxHeight)
        let target = NSSize(width: 356, height: clampedH)
        if abs(popover.contentSize.height - target.height) > 1.0 || abs(popover.contentSize.width - target.width) > 1.0 {
            popover.contentSize = target
        }
    }

    private func updateStatusItemAppearance() {
        guard let bridge, let button = statusItem?.button else { return }

        let iconMode: MenuBarIconMode = {
            switch bridge.snapshot.status {
            case "driver_missing", "error": return .error
            case "bypassed": return .bypassed
            case "active": return bridge.snapshot.lowPower ? .lowPower : .fullQuality
            default: return .fullQuality
            }
        }()

        let m = bridge.quickMeters()
        let rawNorm: CGFloat = m.outputRMSDB.isFinite
            ? CGFloat(max(0, min(1, (m.outputRMSDB + 52) / 46)))
            : 0
        let isSpeaking = rawNorm > 0.08
        let isLive = bridge.isLiveCall || (bridge.isActive && isSpeaking)
        let reduceMotion = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion

        // Adaptive cadence: smooth 12 fps while voice/call is live, calm ~2.2 fps breathing at rest.
        let desiredInterval: TimeInterval
        if reduceMotion || iconMode == .error || iconMode == .bypassed {
            desiredInterval = 0.60
        } else if isLive {
            desiredInterval = 0.085
        } else {
            desiredInterval = 0.45
        }
        animPhase += CGFloat(desiredInterval) * (isLive ? 2.1 : 1.0)
        scheduleIconTimer(interval: desiredInterval)

        button.image = MenuBarIconRenderer.render(
            mode: iconMode,
            levelNorm: rawNorm,
            phase: animPhase,
            isLive: isLive,
            reduceMotion: reduceMotion
        )
        lastRenderedMode = iconMode

        let cutSuffix = (bridge.isActive && m.suppressionDB >= 2.0)
            ? " · −\(Int(m.suppressionDB.rounded())) dB"
            : ""
        button.toolTip = "NoiceCanceller: \(bridge.statusSubtitle)\(cutSuffix)"

        statusMenuItem?.title = "NoiceCanceller — \(bridge.statusSubtitle)\(cutSuffix)"
        bypassMenuItem?.isEnabled = bridge.canToggleBypass
        bypassMenuItem?.title = bridge.snapshot.bypass
            ? "Resume Noise Cleanup (\(SharedIPC.bypassShortcutLabel))"
            : "Bypass Noise Cleanup (\(SharedIPC.bypassShortcutLabel))"
        lowPowerMenuItem?.state = bridge.snapshot.lowPower ? .on : .off
        lowPowerMenuItem?.title = bridge.lowPowerSetting == .auto && bridge.onBattery
            ? "Low Power Mode (Battery)"
            : (bridge.lowPowerSetting == .auto ? "Low Power Mode (Auto)" : "Low Power Mode")
    }

    // MARK: - Native Right-Click Context Menu

    private func buildContextMenu() -> NSMenu {
        let menu = NSMenu()

        let status = NSMenuItem(title: "NoiceCanceller", action: nil, keyEquivalent: "")
        status.isEnabled = false
        statusMenuItem = status
        menu.addItem(status)

        let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.2.0"
        let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
        let versionItem = NSMenuItem(title: "Version \(version) (\(build))", action: nil, keyEquivalent: "")
        versionItem.isEnabled = false
        menu.addItem(versionItem)

        menu.addItem(.separator())

        let showItem = NSMenuItem(title: "Show / Hide Panel", action: #selector(menuTogglePanel), keyEquivalent: "")
        showItem.target = self
        menu.addItem(showItem)

        let bypassItem = NSMenuItem(
            title: "Bypass Noise Cleanup (\(SharedIPC.bypassShortcutLabel))",
            action: #selector(menuToggleBypass),
            keyEquivalent: ""
        )
        bypassItem.target = self
        bypassMenuItem = bypassItem
        menu.addItem(bypassItem)

        let lpItem = NSMenuItem(title: "Low Power Mode", action: #selector(menuToggleLowPower), keyEquivalent: "")
        lpItem.target = self
        lowPowerMenuItem = lpItem
        menu.addItem(lpItem)

        menu.addItem(.separator())

        let quitItem = NSMenuItem(title: "Quit NoiceCanceller", action: #selector(quitApp), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)

        return menu
    }

    private func showContextMenu(at button: NSStatusBarButton) {
        updateStatusItemAppearance()
        guard let contextMenu else { return }
        // Pop up cleanly at the clicked display's cursor coordinates (multi-display safe).
        contextMenu.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil)
        button.highlight(false)
    }

    @objc private func menuTogglePanel() {
        if let button = statusItem?.button {
            togglePopover(relativeTo: button)
        }
    }

    @objc private func menuToggleBypass() {
        bridge?.toggleBypass()
        updateStatusItemAppearance()
    }

    @objc private func menuToggleLowPower() {
        bridge?.toggleLowPowerManual()
        updateStatusItemAppearance()
    }

    @objc private func quitApp() {
        popover?.performClose(nil)
        bridge?.shutdown()
        NSApplication.shared.terminate(nil)
    }
}
