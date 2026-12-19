import SwiftUI

/// Centerpiece dual-layer waveform comparing raw room noise (translucent ghost)
/// against cleaned voice output. Press and hold to preview raw microphone audio (A/B).
struct LiveWaveformView: View {
    let meters: LiveMeters
    let tint: Color
    let isActive: Bool
    let isHoldingAB: Bool
    let onHoldStart: () -> Void
    let onHoldEnd: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private let barCount = 28

    private var hasSuppression: Bool {
        isActive && meters.suppressionDB >= 2.0
    }

    var body: some View {
        VStack(spacing: 6) {
            TimelineView(.animation(minimumInterval: reduceMotion ? 0.2 : 1.0 / 30.0)) { timeline in
                let t = reduceMotion ? 0.0 : timeline.date.timeIntervalSinceReferenceDate
                Canvas { context, size in
                    drawBars(in: &context, size: size, time: t)
                }
            }
            .frame(height: 50)

            // Separate stable slots for hint/status (left) and dB readout (right) — zero overlap or flicker.
            HStack(spacing: 8) {
                HStack(spacing: 4) {
                    Image(systemName: isHoldingAB ? "waveform.slash" : "hand.tap")
                        .font(.system(size: 9.5, weight: .semibold))
                    Text(isHoldingAB ? "RAW A/B PREVIEW" : "Hold for Raw A/B")
                        .font(.system(size: 10, weight: isHoldingAB ? .semibold : .medium))
                }
                .foregroundStyle(isHoldingAB ? Color.orange : Color.secondary.opacity(0.75))

                Spacer()

                HStack(spacing: 3) {
                    Image(systemName: "arrow.down.right")
                        .font(.system(size: 8.5, weight: .bold))
                    Text(hasSuppression ? "−\(Int(meters.suppressionDB.rounded())) dB" : "0 dB")
                        .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                        .monospacedDigit()
                }
                .foregroundStyle(hasSuppression ? tint : Color.secondary.opacity(0.5))
                .opacity(hasSuppression ? 1.0 : 0.45)
                .padding(.horizontal, 7)
                .padding(.vertical, 2)
                .background(.ultraThinMaterial, in: Capsule())
                .animation(.easeInOut(duration: 0.18), value: hasSuppression)
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 10)
        .padding(.bottom, 8)
        .frame(maxWidth: .infinity)
        .background(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(.quaternary.opacity(0.45))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(
                    isHoldingAB ? Color.orange.opacity(0.75) : Color.primary.opacity(0.08),
                    lineWidth: 1
                )
        )
        .contentShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { _ in
                    if !isHoldingAB { onHoldStart() }
                }
                .onEnded { _ in
                    onHoldEnd()
                }
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(isHoldingAB ? "Raw microphone preview active" : "Audio noise reduction waveform")
        .accessibilityHint("Press and hold to temporarily hear your unprocessed microphone")
    }

    private func dbToNorm(_ db: Float) -> Double {
        guard db.isFinite else { return 0 }
        return Double(max(0, min(1, (db + 60) / 60)))
    }

    private func drawBars(in context: inout GraphicsContext, size: CGSize, time: TimeInterval) {
        let inLevel = dbToNorm(meters.inputRMSDB)
        let outLevel = dbToNorm(meters.outputRMSDB)
        let spacing = size.width / CGFloat(barCount)
        let barW = max(2.5, spacing * 0.48)
        let midY = size.height * 0.5

        for i in 0..<barCount {
            let normIdx = Double(i) / Double(barCount - 1)
            let bell = sin(normIdx * .pi)
            let ripple = 0.72 + 0.28 * sin(time * 4.2 + Double(i) * 0.55)
            let noiseRipple = 0.68 + 0.32 * cos(time * 3.1 + Double(i) * 0.85)

            let rawH = max(4.0, (inLevel * 0.92 * bell * noiseRipple) * size.height * 0.88)
            let cleanH = max(3.0, (outLevel * bell * ripple) * size.height * 0.88)
            let x = CGFloat(i) * spacing + (spacing - barW) * 0.5

            // Translucent raw-input ghost bar (reveals background noise removed).
            let rawRect = CGRect(x: x, y: midY - rawH * 0.5, width: barW, height: rawH)
            context.fill(
                Path(roundedRect: rawRect, cornerRadius: barW * 0.5),
                with: .color(Color.primary.opacity(isHoldingAB ? 0.32 : 0.16))
            )

            // Foreground bar: live tint when cleaning, bright orange during Raw A/B hold.
            let cleanRect = CGRect(x: x, y: midY - cleanH * 0.5, width: barW, height: cleanH)
            let barColor: Color = isHoldingAB ? .orange : (isActive ? tint : Color.secondary.opacity(0.45))
            context.fill(
                Path(roundedRect: cleanRect, cornerRadius: barW * 0.5),
                with: .color(barColor.opacity(0.92))
            )
        }
    }
}
