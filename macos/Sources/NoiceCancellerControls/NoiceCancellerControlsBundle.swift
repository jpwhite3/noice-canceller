import WidgetKit
import SwiftUI

@main
struct NoiceCancellerControlsBundle: WidgetBundle {
    var body: some Widget {
        NoiseCleanupControl()
        LowPowerControl()
    }
}
