import AppKit
import SwiftUI

@main
struct NoiceCancellerNativeApp: App {
    @State private var bridge = EngineBridge()
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    init() {
        delegate.onTerminate = {
            // Shutdown hook wired on appear via shared reference below.
        }
    }

    var body: some Scene {
        MenuBarExtra {
            MenuBarPopoverView(bridge: bridge)
                .onAppear {
                    delegate.onTerminate = { [bridge] in
                        bridge.shutdown()
                    }
                }
        } label: {
            MenuBarStatusIcon(
                symbol: bridge.menuBarSymbol,
                tint: menuBarTint,
                isLiveCall: bridge.isLiveCall
            )
        }
        .menuBarExtraStyle(.window)
    }

    private var menuBarTint: Color {
        switch bridge.snapshot.status {
        case "driver_missing", "error": return .red
        case "bypassed": return .orange
        case "active":
            // Calm monochrome at rest; light up only when an app is actively reading the mic!
            guard bridge.isLiveCall else { return .primary }
            return bridge.snapshot.lowPower ? .blue : .green
        default: return .primary
        }
    }
}

private struct MenuBarStatusIcon: View {
    let symbol: String
    let tint: Color
    let isLiveCall: Bool

    var body: some View {
        Image(systemName: symbol)
            .symbolRenderingMode(.hierarchical)
            .foregroundStyle(tint)
            .symbolEffect(.variableColor.iterative, isActive: isLiveCall)
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    var onTerminate: (() -> Void)?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)
    }

    func applicationWillTerminate(_ notification: Notification) {
        onTerminate?()
    }
}
