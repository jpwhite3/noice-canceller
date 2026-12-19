import AppKit
import SwiftUI

enum HudNotice: Equatable {
    case noiseCleanupOn
    case bypassed
    case rawAB
    case lowPowerOn
    case lowPowerAutoBattery
    case fullQualityOn
    case fullQualityAutoAC
    case callStarted(lowPower: Bool)
    case micSwitched(name: String)

    var title: String {
        switch self {
        case .noiseCleanupOn: return "Noise Cleanup On"
        case .bypassed: return "Bypassed"
        case .rawAB: return "Raw Mic A/B"
        case .lowPowerOn: return "Low Power On"
        case .lowPowerAutoBattery: return "Low Power · Battery"
        case .fullQualityOn: return "Full Quality On"
        case .fullQualityAutoAC: return "Full Quality · AC"
        case .callStarted(let lp): return lp ? "On Call · Low Power" : "On Call · Cleaning"
        case .micSwitched(let name): return "Mic · \(name)"
        }
    }

    var symbol: String {
        switch self {
        case .noiseCleanupOn, .fullQualityOn, .fullQualityAutoAC: return "waveform"
        case .bypassed, .rawAB: return "waveform.slash"
        case .lowPowerOn, .lowPowerAutoBattery: return "waveform.low"
        case .callStarted(let lp): return lp ? "waveform.low" : "waveform"
        case .micSwitched: return "mic.fill"
        }
    }

    var tint: Color {
        switch self {
        case .noiseCleanupOn, .fullQualityOn, .fullQualityAutoAC: return .green
        case .bypassed, .rawAB: return .orange
        case .lowPowerOn, .lowPowerAutoBattery: return .blue
        case .callStarted(let lp): return lp ? .blue : .green
        case .micSwitched: return .primary
        }
    }

    var showShortcutBadge: Bool {
        self == .noiseCleanupOn || self == .bypassed
    }
}

private struct HudPillContent: View {
    let notice: HudNotice

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: notice.symbol)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(notice.tint)
                .symbolRenderingMode(.hierarchical)

            Text(notice.title)
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(.primary)

            if notice.showShortcutBadge {
                Text(SharedIPC.bypassShortcutLabel)
                    .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 2)
                    .background(.quaternary, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .background(.ultraThinMaterial, in: Capsule())
        .overlay(
            Capsule()
                .strokeBorder(notice.tint.opacity(0.45), lineWidth: 1)
        )
        .shadow(color: .black.opacity(0.25), radius: 14, y: 6)
        .fixedSize()
    }
}

/// Click-through floating top-center Dynamic Island HUD pill using SwiftUI + AppKit `NSPanel`.
@MainActor
final class HudOverlay {
    private var panel: NSPanel?
    private var hideWorkItem: DispatchWorkItem?

    func show(_ notice: HudNotice) {
        let hosting = NSHostingView(rootView: HudPillContent(notice: notice))
        let size = hosting.fittingSize

        let win = ensurePanel(size: size)
        win.contentView = hosting

        if let screen = activeScreenForCursor() {
            let visible = screen.visibleFrame
            let x = visible.origin.x + (visible.width - size.width) * 0.5
            let y = visible.maxY - size.height - 6
            win.setFrame(NSRect(x: x, y: y, width: size.width, height: size.height), display: true)
        }

        hideWorkItem?.cancel()
        let reduceMotion = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        if reduceMotion {
            win.alphaValue = 1
            win.orderFrontRegardless()
        } else {
            if win.alphaValue < 0.1 {
                win.alphaValue = 0
                win.orderFrontRegardless()
                NSAnimationContext.runAnimationGroup { ctx in
                    ctx.duration = 0.16
                    win.animator().alphaValue = 1
                }
            } else {
                win.alphaValue = 1
                win.orderFrontRegardless()
            }
        }

        let work = DispatchWorkItem { [weak self] in
            self?.dismiss()
        }
        hideWorkItem = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.45, execute: work)
    }

    private func dismiss() {
        guard let win = panel else { return }
        let reduceMotion = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        if reduceMotion {
            win.alphaValue = 0
            win.orderOut(nil)
        } else {
            NSAnimationContext.runAnimationGroup({ ctx in
                ctx.duration = 0.28
                win.animator().alphaValue = 0
            }, completionHandler: {
                Task { @MainActor in
                    win.orderOut(nil)
                }
            })
        }
    }

    private func ensurePanel(size: NSSize) -> NSPanel {
        if let panel { return panel }
        let p = NSPanel(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        p.isOpaque = false
        p.backgroundColor = .clear
        p.hasShadow = false
        p.ignoresMouseEvents = true
        p.level = .statusBar
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        p.alphaValue = 0
        panel = p
        return p
    }

    private func activeScreenForCursor() -> NSScreen? {
        let loc = NSEvent.mouseLocation
        return NSScreen.screens.first(where: { $0.frame.contains(loc) }) ?? NSScreen.main
    }
}
