import AppKit

/// Visual mode of the macOS menu-bar status icon.
enum MenuBarIconMode: Equatable {
    case fullQuality
    case lowPower
    case bypassed
    case error
}

/// Renders a crisp, Retina-sharp (`@2x`) menu-bar waveform icon that stays
/// unmistakably branded, colorblind-safe, and alive with voice/call activity.
enum MenuBarIconRenderer {
    static let logicalSize = NSSize(width: 22, height: 18)

    static func render(
        mode: MenuBarIconMode,
        levelNorm: CGFloat,
        phase: CGFloat,
        isLive: Bool,
        reduceMotion: Bool
    ) -> NSImage {
        let image = NSImage(size: logicalSize, flipped: false) { rect in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            ctx.setAllowsAntialiasing(true)
            ctx.setShouldAntialias(true)

            let color: NSColor = {
                switch mode {
                case .fullQuality: return .systemGreen
                case .lowPower: return .systemBlue
                case .bypassed: return .systemOrange
                case .error: return .systemRed
                }
            }()

            let midY = rect.midY
            let midX = rect.midX

            switch mode {
            case .error:
                // Bold red circular alert badge with crisp white `!`.
                let badgeRect = CGRect(x: midX - 7.5, y: midY - 7.5, width: 15, height: 15)
                ctx.setFillColor(color.cgColor)
                ctx.fillEllipse(in: badgeRect)

                ctx.setFillColor(NSColor.white.cgColor)
                let stem = CGRect(x: midX - 1.15, y: midY - 1.6, width: 2.3, height: 5.8)
                ctx.addPath(CGPath(roundedRect: stem, cornerWidth: 1.15, cornerHeight: 1.15, transform: nil))
                ctx.fillPath()
                ctx.fillEllipse(in: CGRect(x: midX - 1.25, y: midY - 5.1, width: 2.5, height: 2.5))

            case .fullQuality, .lowPower, .bypassed:
                let barCount = (mode == .lowPower) ? 3 : 5
                let barW: CGFloat = (mode == .lowPower) ? 2.8 : 2.1
                let spacing: CGFloat = (mode == .lowPower) ? 4.8 : 3.5
                let totalW = CGFloat(barCount - 1) * spacing
                let maxH: CGFloat = (mode == .lowPower) ? 10.5 : 13.0
                let minH: CGFloat = 3.2
                let clampedLevel = max(0, min(1, levelNorm))

                // Subtle glowing status halo when actively on a call / hearing voice.
                if isLive && mode != .bypassed {
                    let halo = CGRect(x: midX - 9.5, y: midY - 8.0, width: 19, height: 16)
                    ctx.setFillColor(color.withAlphaComponent(0.18).cgColor)
                    ctx.addPath(CGPath(roundedRect: halo, cornerWidth: 6.5, cornerHeight: 6.5, transform: nil))
                    ctx.fillPath()
                }

                // Draw crisp rounded vertical waveform bars.
                let barColor = (mode == .bypassed) ? color.withAlphaComponent(0.88) : color
                ctx.setFillColor(barColor.cgColor)

                for i in 0..<barCount {
                    let frac = barCount == 1 ? 0.5 : CGFloat(i) / CGFloat(barCount - 1)
                    let bell = sin(frac * .pi) * 0.65 + 0.35
                    let baseShape: CGFloat = (mode == .lowPower)
                        ? [0.58, 0.92, 0.64][i]
                        : [0.42, 0.78, 1.0, 0.72, 0.46][i]

                    let animFactor: CGFloat
                    if reduceMotion || mode == .bypassed {
                        animFactor = 1.0
                    } else if isLive || clampedLevel > 0.08 {
                        let wave = 0.62 + 0.38 * sin(phase * 3.8 + CGFloat(i) * 1.15)
                        animFactor = (0.55 + 0.65 * clampedLevel) * wave
                    } else {
                        // Gentle, calm breathing cadence so the user always sees it is ON and listening.
                        animFactor = 0.84 + 0.16 * sin(phase * 1.5 + CGFloat(i) * 0.75)
                    }

                    let h = min(maxH, max(minH, maxH * baseShape * bell * animFactor + (clampedLevel * 3.0 * bell)))
                    let x = midX - totalW * 0.5 + CGFloat(i) * spacing - barW * 0.5
                    let barRect = CGRect(x: x, y: midY - h * 0.5, width: barW, height: h)
                    ctx.addPath(CGPath(roundedRect: barRect, cornerWidth: barW * 0.5, cornerHeight: barW * 0.5, transform: nil))
                    ctx.fillPath()
                }

                // Crisp diagonal slash for Bypassed (colorblind-safe).
                if mode == .bypassed {
                    ctx.setStrokeColor(NSColor.windowBackgroundColor.withAlphaComponent(0.95).cgColor)
                    ctx.setLineWidth(3.2)
                    ctx.setLineCap(.round)
                    ctx.move(to: CGPoint(x: midX - 6.8, y: midY + 5.6))
                    ctx.addLine(to: CGPoint(x: midX + 6.8, y: midY - 5.6))
                    ctx.strokePath()

                    ctx.setStrokeColor(color.cgColor)
                    ctx.setLineWidth(1.8)
                    ctx.move(to: CGPoint(x: midX - 6.8, y: midY + 5.6))
                    ctx.addLine(to: CGPoint(x: midX + 6.8, y: midY - 5.6))
                    ctx.strokePath()
                }

                // Subtle active indicator dot in top-right corner when on an active call.
                if isLive && mode != .bypassed {
                    let dotRect = CGRect(x: rect.maxX - 4.4, y: rect.maxY - 4.4, width: 3.8, height: 3.8)
                    ctx.setFillColor(color.cgColor)
                    ctx.fillEllipse(in: dotRect)
                }
            }

            return true
        }
        image.isTemplate = false
        return image
    }
}
