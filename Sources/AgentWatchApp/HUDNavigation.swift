import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

@MainActor
struct HUDNavigation {
    let projects: () -> Void
    let settings: () -> Void

    /// Puts the strip at the widget's bottom edge, and answers where what stands above it ends.
    @discardableResult
    func install(in backdrop: Backdrop, background: WidgetBackground, style: WidgetStyle) -> HUDStrip {
        let strip = HUDStrip(navigation: self, background: background, style: style)
        strip.translatesAutoresizingMaskIntoConstraints = false
        backdrop.content.addSubview(strip)
        NSLayoutConstraint.activate([
            strip.leadingAnchor.constraint(equalTo: backdrop.leadingAnchor),
            strip.trailingAnchor.constraint(equalTo: backdrop.trailingAnchor),
            strip.bottomAnchor.constraint(equalTo: backdrop.bottomAnchor),
            strip.heightAnchor.constraint(equalToConstant: style.navigationHeight),
        ])
        return strip
    }
}

/// The strip under the widget's list: Projects and Settings on the left, and on the right how
/// many rows are out of sight each way. The rest of it drags the widget.
///
/// The counters used to lie over the end rows and covered what those say, the `×` above all. The
/// strip is there anyway, so here they cost the list nothing and cover nothing.
///
/// Placed by frames rather than by constraints. The counts are taken inside AppKit's own layout
/// pass, after the rows have their frames, and activating a constraint there hung the widget once
/// — captured as `_layoutSubtreeWithOldSize:` recursing on itself. So both forms of the buttons are
/// built and measured once, a count's text is measured in a label of its own outside the window,
/// and a new count only moves views and shows or hides them.
@MainActor
final class HUDStrip: NSView {
    /// Under the buttons, so that the widget's edge stays free to be dragged by.
    static let bottomInset: CGFloat = 7

    let above: HUDOverflowBadge
    let below: HUDOverflowBadge
    /// What the counters say, and the colours they say it in.
    private var shown = (hidden: HiddenRows.none, needingYou: HiddenRows.none)
    private var colors = HUDOverflowBadge.Colors.inUse
    /// Projects and Settings, each in words and as a symbol for a strip without room for them.
    private let words: [HUDActionButton]
    private let symbols: [HUDActionButton]
    private let style: WidgetStyle

    init(navigation: HUDNavigation, background: WidgetBackground, style: WidgetStyle) {
        self.style = style
        above = HUDOverflowBadge(.above, background: background, style: style)
        below = HUDOverflowBadge(.below, background: background, style: style)
        let actions = [
            ("Projects", "folder", navigation.projects), ("Settings", "gearshape", navigation.settings),
        ]
        words = actions.map { title, _, perform in
            HUDActionButton(title, background: background, style: style, perform: perform)
        }
        symbols = actions.map { title, symbol, perform in
            HUDActionButton(title, symbol: symbol, background: background, style: style, perform: perform)
        }
        super.init(frame: .zero)
        for view in words + symbols + [above, below] {
            addSubview(view)
        }
        arrange()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    /// Names the rows out of sight past each end, `needingYou` of them waiting for a person.
    /// Safe inside a layout pass.
    func show(_ hidden: HiddenRows, needingYou: HiddenRows) {
        shown = (hidden, needingYou)
        colors = .inUse
        above.show(hidden.above, needingYou: needingYou.above, in: colors)
        below.show(hidden.below, needingYou: needingYou.below, in: colors)
        arrange()
    }

    /// Writes the counters again in the theme's colours of now: a theme can change them with the
    /// list and its counts left as they are.
    func refreshColors() {
        guard colors != .inUse else {
            return
        }
        show(shown.hidden, needingYou: shown.needingYou)
    }

    override func layout() {
        super.layout()
        arrange()
    }

    /// The buttons' words give way first, since their symbols say the same; then the counters'
    /// words, whose border keeps the colour of a session that waits.
    private func arrange() {
        let inset = max(Self.bottomInset, style.contentInset)
        let room = bounds.width - 2 * inset
        let gap = style.points(8)
        let badges = [above, below].filter { !$0.isHidden }

        func width(_ widths: [CGFloat]) -> CGFloat {
            widths.reduce(0, +) + style.elementSpacing * CGFloat(max(widths.count - 1, 0))
        }
        let symbolsWidth = width(symbols.map(\.naturalWidth))
        let isShort = !badges.isEmpty && symbolsWidth + gap + width(badges.map(\.fullWidth)) > room
        for badge in badges {
            badge.isShort = isShort
        }
        let height = bounds.height - Self.bottomInset
        // The buttons stop shrinking before the widget does, and at half size two counters no
        // longer fit beside them in a line; one over the other they do.
        let isStacked =
            badges.count == 2 && symbolsWidth + gap + width(badges.map(\.shownWidth)) > room
            && above.naturalHeight + below.naturalHeight <= height
        let badgesWidth = isStacked ? max(above.shownWidth, below.shownWidth) : width(badges.map(\.shownWidth))
        let taken = badges.isEmpty ? 0 : gap + badgesWidth
        let asSymbols = width(words.map(\.naturalWidth)) + taken > room

        var x = inset
        for button in asSymbols ? symbols : words {
            button.frame = button.frame(
                forAlignmentRect: NSRect(x: x, y: Self.bottomInset, width: button.naturalWidth, height: height))
            x += button.naturalWidth + style.elementSpacing
        }
        for (word, symbol) in zip(words, symbols) {
            word.isHidden = asSymbols
            symbol.isHidden = !asSymbols
        }

        x = bounds.width - inset - badgesWidth
        for badge in badges {
            let size = NSSize(width: badge.shownWidth, height: badge.naturalHeight)
            if isStacked {
                let y = badge === above ? bounds.height - size.height : Self.bottomInset
                badge.frame = NSRect(origin: NSPoint(x: bounds.width - inset - size.width, y: y), size: size)
                continue
            }
            badge.frame = NSRect(
                origin: NSPoint(x: x, y: Self.bottomInset + ((height - size.height) / 2).rounded()), size: size)
            x += size.width + style.elementSpacing
        }
    }

    /// Only the buttons take a press; between them it is the widget's, to be moved by.
    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        return hit === self ? nil : hit
    }
}

/// How many rows are out of sight past one end of the list: `↓ +5`, and when some of those need a
/// person, those too, in that state's colour: `↓ +5 · 2 need you`.
///
/// Takes no clicks: the strip it stands in moves the widget, and this is a label.
@MainActor
final class HUDOverflowBadge: NSView {
    enum Side: String {
        case above, below

        var arrow: String { self == .above ? "↑" : "↓" }
    }

    /// What a counter takes from the theme beside the widget's own background.
    struct Colors: Equatable {
        let urgent: NSColor
        let border: CGFloat
        let quietBorder: CGFloat

        @MainActor static var inUse: Colors {
            Colors(
                urgent: SessionAttention.needsPerson.accent, border: ThemeInUse.timing.widget.counterBorder,
                quietBorder: ThemeInUse.timing.widget.counterBorderQuiet)
        }
    }

    let label = NSTextField(labelWithString: "")
    /// The count alone, for a strip without room for the words.
    var isShort = false {
        didSet {
            guard isShort != oldValue else { return }
            write()
        }
    }
    private(set) var fullWidth: CGFloat = 0
    private var shortWidth: CGFloat = 0
    var shownWidth: CGFloat { isShort ? shortWidth : fullWidth }
    let naturalHeight: CGFloat

    private let side: Side
    private let font: NSFont
    private let countColor: NSColor
    private let horizontalPadding: CGFloat
    private let verticalPadding: CGFloat
    private var full = NSAttributedString()
    private var short = NSAttributedString()

    init(_ side: Side, background: WidgetBackground, style: WidgetStyle = .standard) {
        self.side = side
        horizontalPadding = style.points(4)
        verticalPadding = style.points(1)
        font = style.usageFont
        countColor = background.secondaryForegroundColor
        label.font = font
        label.stringValue = "+0"
        naturalHeight = ceil(label.fittingSize.height) + 2 * verticalPadding
        super.init(frame: .zero)
        isHidden = true
        addSubview(label)
        wantsLayer = true
        layer?.borderWidth = 1
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    func show(_ count: Int, needingYou: Int, in colors: Colors) {
        isHidden = count == 0
        guard count > 0 else {
            return
        }
        // The words are the core's (`overflow_badge`); without its answer the count alone.
        let badge = MenuCore.overflowBadge(hidden: count, needingYou: needingYou) ?? nil
        let urgent = colors.urgent
        short = NSAttributedString(
            string: "\(side.arrow) \(badge?.count ?? "+\(count)")",
            attributes: [.font: font, .foregroundColor: countColor])
        let words = NSMutableAttributedString(attributedString: short)
        if let needing = badge?.needingYou {
            words.append(NSAttributedString(string: needing, attributes: [.font: font, .foregroundColor: urgent]))
        }
        full = words
        shortWidth = width(of: short)
        fullWidth = width(of: full)
        // Whole whatever is drawn, and with the side in words: an arrow is not read aloud.
        setAccessibilityLabel("\(badge?.count ?? "+\(count)")\(badge?.needingYou ?? "") \(side.rawValue)")
        layer?.borderColor =
            needingYou > 0
            ? urgent.withAlphaComponent(colors.border).cgColor
            : countColor.withAlphaComponent(colors.quietBorder).cgColor
        write()
    }

    private func width(of text: NSAttributedString) -> CGFloat {
        labelWidth(of: text.string, font: font) + 2 * horizontalPadding
    }

    private func write() {
        label.attributedStringValue = isShort ? short : full
    }

    override func layout() {
        super.layout()
        // Not `insetBy`: of a badge not placed yet it makes the null rectangle, which is at infinity.
        label.frame = NSRect(
            x: horizontalPadding, y: verticalPadding, width: max(0, bounds.width - 2 * horizontalPadding),
            height: max(0, bounds.height - 2 * verticalPadding))
        // An oval, whatever the font metrics turn out to be: half the height rather than a radius
        // chosen once and left to go wrong when the text size changes.
        layer?.cornerRadius = bounds.height / 2
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// Left to AppKit the label inside is reached as an element of its own, and the count is read
    /// twice.
    override func accessibilityChildren() -> [Any]? { [] }
}

@MainActor
final class HUDActionButton: NSButton {
    private let perform: () -> Void
    /// How wide it is drawn, measured once: the strip places it inside a layout pass.
    private(set) var naturalWidth: CGFloat = 0

    /// - Parameter symbol: what it shows in place of its title, which it is still called by.
    init(
        _ title: String, symbol: String? = nil, background: WidgetBackground, style: WidgetStyle,
        perform: @escaping () -> Void
    ) {
        self.perform = perform
        super.init(frame: .zero)
        self.title = title
        bezelStyle = .inline
        controlSize = .small
        attributedTitle = NSAttributedString(
            string: title, attributes: [.font: style.usageFont, .foregroundColor: background.foregroundColor])
        if let symbol {
            // Coloured in the image itself: this bezel ignores `contentTintColor` and draws a
            // template image in a grey of its own.
            image = NSImage(systemSymbolName: symbol, accessibilityDescription: title)?.withSymbolConfiguration(
                NSImage.SymbolConfiguration(pointSize: style.usageFont.pointSize, weight: .medium)
                    .applying(.init(paletteColors: [background.foregroundColor])))
            imagePosition = .imageOnly
        }
        toolTip = "Open " + title
        setAccessibilityLabel("Open " + title)
        target = self
        action = #selector(pressed)
        naturalWidth = ceil(alignedWidth)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    @objc private func pressed() { perform() }
}
