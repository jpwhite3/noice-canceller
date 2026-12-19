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
    private var statusUpdateTimer: Timer?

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

        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let button = item.button {
            button.target = self
            button.action = #selector(handleStatusButtonClick(_:))
            button.sendAction(on: [.leftMouseUp, .rightMouseUp])
            button.imagePosition = .imageOnly
        }
        self.statusItem = item
        self.contextMenu = buildContextMenu()

        updateStatusItemAppearance()
        statusUpdateTimer = Timer.scheduledTimer(withTimeInterval: 0.4, repeats: true) { [weak self] _ in
            Task { @MainActor in
                self?.updateStatusItemAppearance()
            }
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        statusUpdateTimer?.invalidate()
        statusUpdateTimer = nil
        bridge?.shutdown()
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

        let symbolName = bridge.menuBarSymbol
        let tint: NSColor = {
            switch bridge.snapshot.status {
            case "driver_missing", "error": return .systemRed
            case "bypassed": return .systemOrange
            case "active":
                guard bridge.isLiveCall else { return .labelColor }
                return bridge.snapshot.lowPower ? .systemBlue : .systemGreen
            default: return .labelColor
            }
        }()

        let isTemplate = (bridge.snapshot.status == "active" && !bridge.isLiveCall)
        if let base = NSImage(systemSymbolName: symbolName, accessibilityDescription: "NoiceCanceller") {
            let config: NSImage.SymbolConfiguration
            if isTemplate {
                config = NSImage.SymbolConfiguration(pointSize: 14, weight: .medium)
                base.isTemplate = true
                button.image = base.withSymbolConfiguration(config)
            } else {
                config = NSImage.SymbolConfiguration(pointSize: 14, weight: .semibold)
                    .applying(.init(paletteColors: [tint]))
                let colored = base.withSymbolConfiguration(config)
                colored?.isTemplate = false
                button.image = colored
            }
        }
        button.toolTip = "NoiceCanceller: \(bridge.statusSubtitle)"

        statusMenuItem?.title = "NoiceCanceller — \(bridge.statusSubtitle)"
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
