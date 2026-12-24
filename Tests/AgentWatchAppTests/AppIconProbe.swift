import AgentWatchCore
import AppKit
import XCTest

@testable import AgentWatchApp

/// Draws the app's own icon for `Resources/AppIcon.icns`: the menu bar's sphere with one session
/// that needs a person, one at work and one done, in the built-in theme's colours, on the plate
/// macOS icons have. The Windows app's icon holds the same sphere. `task app-icon` runs it.
@MainActor
final class AppIconProbe: XCTestCase {
    func testDrawTheAppIcon() throws {
        guard let directory = ProcessInfo.processInfo.environment["ICON_RENDER_DIR"] else {
            throw XCTSkip("Set ICON_RENDER_DIR to draw the app's icon")
        }
        let before = ThemeInUse.look
        ThemeInUse.look = WidgetTheme.standard.dark
        defer { ThemeInUse.look = before }
        let folder = URL(fileURLWithPath: directory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        for points in [16, 32, 128, 256, 512] {
            for scale in [1, 2] {
                let name = "icon_\(points)x\(points)\(scale == 2 ? "@2x" : "").png"
                try icon(pixels: points * scale).write(to: folder.appendingPathComponent(name))
            }
        }
    }

    /// Apple's grid: a plate 824 of 1024 wide, its corners 185.
    private func icon(pixels: Int) throws -> Data {
        let side = CGFloat(pixels)
        let sphereSide = side * 0.56
        let cells = MenuBarIconCell.cells(for: SessionAttentionCounts(needsPerson: 1, working: 1, done: 1, quiet: 0))
        let drawing = try XCTUnwrap(
            MenuBarSphereRenderer.draw(cells, dark: true, scale: sphereSide / MenuBarSphereMetrics.diameter))
        let bitmap = try XCTUnwrap(
            NSBitmapImageRep(
                bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8, samplesPerPixel: 4,
                hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)?
                .retagging(with: .sRGB))
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        NSGraphicsContext.current?.imageInterpolation = .high
        let plate = NSRect(x: 0, y: 0, width: side, height: side).insetBy(dx: side * 100 / 1024, dy: side * 100 / 1024)
        let shape = NSBezierPath(roundedRect: plate, xRadius: side * 185 / 1024, yRadius: side * 185 / 1024)
        try XCTUnwrap(NSGradient(starting: NSColor(sRGB: "#1B1E24"), ending: NSColor(sRGB: "#343A45")))
            .draw(in: shape, angle: 90)
        let height = sphereSide * drawing.size.height / drawing.size.width
        let frame = NSRect(x: (side - sphereSide) / 2, y: (side - height) / 2, width: sphereSide, height: height)
        for part in drawing.parts {
            part.image.draw(in: frame)
        }
        return try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
    }
}
