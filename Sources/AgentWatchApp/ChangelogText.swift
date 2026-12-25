import AgentWatchCore
import AgentWatchCoreBridge
import AppKit

/// The changes since the running version, set as text for Sparkle's update window.
///
/// The window shows an attributed string in a plain text view, which draws no headings and no
/// list markers of its own. So the few shapes `CHANGELOG.md` uses, which the core tells apart
/// (`changelog::note_lines`), are drawn here: a version heading and a section name in bold, a
/// bullet with its lines aligned. Inside a line, Markdown keeps doing the rest — code, emphasis,
/// links.
enum ChangelogText {
    static func attributed(_ markdown: String) -> NSAttributedString {
        let result = NSMutableAttributedString()
        let body = NSFont.systemFont(ofSize: NSFont.systemFontSize)
        let bold = NSFont.boldSystemFont(ofSize: NSFont.systemFontSize)
        var first = true
        for line in ChangelogCore.noteLines(of: markdown) {
            let (font, spaceBefore): (NSFont, CGFloat) =
                switch line.kind {
                case .version: (bold, 14)
                case .section: (bold, 6)
                case .bullet, .text: (body, 3)
                }
            let paragraph = NSMutableParagraphStyle()
            paragraph.paragraphSpacingBefore = first ? 0 : spaceBefore
            if line.kind == .bullet {
                paragraph.headIndent = 12
            }
            let piece = NSMutableAttributedString(attributedString: inline(line.text))
            let whole = NSRange(location: 0, length: piece.length)
            piece.addAttribute(.font, value: font, range: whole)
            piece.addAttribute(.foregroundColor, value: NSColor.labelColor, range: whole)
            // Markdown marks code and emphasis as intents, which a text view does not draw.
            piece.enumerateAttribute(.inlinePresentationIntent, in: whole) { value, range, _ in
                guard let raw = (value as? NSNumber)?.uintValue else {
                    return
                }
                let intent = InlinePresentationIntent(rawValue: raw)
                if intent.contains(.code) {
                    piece.addAttribute(
                        .font, value: NSFont.monospacedSystemFont(ofSize: font.pointSize - 1, weight: .regular),
                        range: range)
                } else if intent.contains(.stronglyEmphasized) {
                    piece.addAttribute(.font, value: bold, range: range)
                }
            }
            piece.addAttribute(.paragraphStyle, value: paragraph, range: whole)
            if !first {
                result.append(NSAttributedString(string: "\n"))
            }
            result.append(piece)
            first = false
        }
        return result
    }

    /// Code, emphasis and links inside one line, or the line as it is when it does not parse.
    private static func inline(_ text: String) -> NSAttributedString {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        guard let parsed = try? AttributedString(markdown: text, options: options) else {
            return NSAttributedString(string: text)
        }
        return NSAttributedString(parsed)
    }
}
