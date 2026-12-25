import AgentWatchCoreBridge
import AppKit

@testable import AgentWatchApp

extension MenuBarIconDrawing {
    /// The strip as one picture, at a given point of the breath — `0` for a still icon.
    @MainActor
    func composited(phase: Double = 0) -> NSImage {
        let image = NSImage(size: size)
        image.lockFocus()
        // One question for every part of the frame.
        let fractions =
            MenuCore.breaths(depths: parts.map { Double($0.breathDepth) }, phase: phase)
            ?? Array(repeating: 1, count: parts.count)
        for (part, fraction) in zip(parts, fractions) {
            part.image.draw(in: part.frame, from: .zero, operation: .sourceOver, fraction: CGFloat(fraction))
        }
        image.unlockFocus()
        // Not a template: the system tints a template image with its own colour and would
        // throw the accents away. Worse, `contentTintColor` does not put them back — measured,
        // it paints the whole thing black, which on a dark bar is invisible rather than wrong.
        image.isTemplate = false
        return image
    }
}
