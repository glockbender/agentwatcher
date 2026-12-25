import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

/// What the widget shows when no session is running.
///
/// Its own file beside `HUDSessionListView`, which is the other thing the widget's body can
/// be. The two are swapped into the same container and are read as a pair.
@MainActor
final class HUDEmptyStateView: NSView {
    private let openSetup: () -> Void

    /// - Parameter complaint: the one thing the widget is allowed to ask for — that some
    ///   agent is able to report to it at all. `nil` when one already can, and then the
    ///   widget says nothing about the rest: running only Claude on a machine that also has
    ///   Codex is a decision, not a half-finished setup.
    init(
        background: WidgetBackground,
        backgroundOpacity: CGFloat,
        style: WidgetStyle = .standard,
        complaint: String? = nil,
        navigation: HUDNavigation? = nil,
        openSetup: @escaping () -> Void = {}
    ) {
        self.openSetup = openSetup
        super.init(frame: .zero)
        let effectView = makeBackgroundView(for: background, opacity: backgroundOpacity)

        appearance = background.controlAppearance
        navigation?.install(in: effectView, background: background, style: style)

        let icon = NSImageView()
        icon.image = NSImage(
            systemSymbolName: "circle.grid.2x2.fill",
            accessibilityDescription: nil
        )
        icon.contentTintColor = background.secondaryForegroundColor
        icon.symbolConfiguration = .init(pointSize: style.emptyStateIconPointSize, weight: .medium)

        let title = NSTextField(labelWithString: "Agent Watch")
        title.font = style.emptyTitleFont
        title.textColor = background.foregroundColor

        let subtitle = NSTextField(
            labelWithString: complaint ?? MenuBarSummaryText.line(for: SessionAttentionCounts(sessions: [])))
        subtitle.font = style.emptySubtitleFont
        // An empty widget that cannot explain itself is the worst state this app has, so when
        // nothing can report to it the line says that instead of the ordinary "no sessions" —
        // and says it in the colour of something to act on.
        subtitle.textColor =
            complaint == nil ? background.secondaryForegroundColor : background.foregroundColor
        // Measured, not assumed: with the label's default compression resistance, a sentence
        // long enough to be useful pushed the whole widget wider than the width it was given.
        // Wrapping to two lines and yielding first is what keeps the window the size a person
        // chose.
        subtitle.usesSingleLineMode = false
        subtitle.maximumNumberOfLines = 2
        subtitle.cell?.wraps = true
        subtitle.cell?.isScrollable = false
        subtitle.lineBreakMode = .byWordWrapping
        subtitle.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let titleView: NSView
        if complaint != nil {
            let connect = SetupButton(
                title: SetupGuideCore.words.connectAgent, target: self, action: #selector(connectPressed))
            connect.bezelStyle = .rounded
            connect.font = style.emptyTitleFont
            connect.setAccessibilityLabel(SetupGuideCore.words.connectAgentSpoken)
            titleView = connect
        } else {
            titleView = title
        }
        let textStack = NSStackView(views: [titleView, subtitle])
        textStack.orientation = .vertical
        textStack.alignment = .leading
        textStack.spacing = style.emptyStateLineGap

        let contentStack = NSStackView(views: [icon, textStack])
        contentStack.orientation = .horizontal
        contentStack.alignment = .centerY
        contentStack.spacing = style.emptyStateIconGap
        contentStack.translatesAutoresizingMaskIntoConstraints = false
        effectView.content.addSubview(contentStack)

        NSLayoutConstraint.activate([
            contentStack.leadingAnchor.constraint(
                equalTo: effectView.leadingAnchor, constant: style.contentInset),
            contentStack.trailingAnchor.constraint(
                lessThanOrEqualTo: effectView.trailingAnchor, constant: -style.contentInset),
            contentStack.centerYAnchor.constraint(
                equalTo: effectView.centerYAnchor, constant: navigation == nil ? 0 : -style.navigationHeight / 2),
        ])

        addSubview(effectView)
        effectView.pinToEdges(of: self)
    }

    @objc private func connectPressed() { openSetup() }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        nil
    }
}

/// A real control consumes its press instead of starting the panel's background drag.
@MainActor
private final class SetupButton: NSButton {
    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}
