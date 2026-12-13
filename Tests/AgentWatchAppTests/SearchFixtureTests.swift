import AgentWatchTestSupport
import Foundation
import XCTest

/// The Swift side of `Fixtures/Search/contains.json`: whether `localizedCaseInsensitiveContains`
/// finds a needle in a text, the match the waiting chats and the chat catalog filter by. The Rust
/// core's `contains_ignoring_case` checks itself against it (`native/core/tests/search_fixture.rs`).
///
/// Recorded on macOS 27.2 with English as the system language. The answer follows the language
/// (Turkish folds `I` otherwise), so the file names it, and the test checks nothing under another.
/// `AGENT_WATCH_RECORD_FIXTURES=SearchFixtureTests swift test --filter SearchFixtureTests`
/// writes it again.
final class SearchFixtureTests: XCTestCase {
    private static let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Fixtures/Search/contains.json")

    private struct Case: Encodable {
        let text: String
        let needle: String
        let contains: Bool
    }

    private struct Recording: Encodable {
        let language: String
        let cases: [Case]
    }

    /// Plain text and folder names first, then each way Unicode makes two spellings of one text:
    /// case that folds to more than one letter, letters composed and decomposed, ligatures, the
    /// Turkish dotted I, final sigma, emoji with a modifier, and matches that would start or end
    /// inside a letter.
    private static let pairs: [(String, String)] = [
        ("Project", "proj"), ("Project", "PROJ"), ("Project", ""), ("", ""), ("", "a"), ("agent-watch", "watch"),
        ("agent-watch", "Agent-W"), ("agent watch", "agent-watch"), ("my_repo", "REPO"), ("a.b", "."),
        ("Проект", "проект"), ("ПРОЕКТ", "оек"), ("Ёлка", "ёл"), ("ёлка", "ЁЛ"), ("Йошкар", "йош"),
        ("й", "и\u{306}"), ("и\u{306}", "й"), ("ё", "е\u{308}"), ("е\u{308}", "ё"), ("и\u{306}", "и"), ("й", "и"),
        ("café", "cafe\u{301}"), ("cafe\u{301}", "café"), ("cafe\u{301}", "cafe"), ("café", "cafe"),
        ("cafe\u{301} x", "e"), ("cafe\u{301} x", "é x"), ("e\u{301}", "\u{301}"),
        ("Straße", "STRASSE"), ("STRASSE", "straße"), ("Straße", "ß"), ("ss", "ß"), ("ß", "ss"), ("Straße", "stras"),
        ("Straße", "sse"), ("Straße", "s"), ("Straße", "aß"), ("ẞ", "ss"), ("ẞ", "ß"),
        ("ﬁle", "fi"), ("ﬁle", "f"), ("ﬁle", "ile"), ("ﬁle", "FILE"), ("ﬃ", "ff"), ("ﬃ", "fi"), ("ﬆ", "st"),
        ("ﬀ", "F"), ("ŉ", "ʼn"), ("ǰ", "j"), ("ǅ", "ǆ"), ("ǅ", "dž"),
        ("İstanbul", "istanbul"), ("istanbul", "İstanbul"), ("İ", "i"), ("i", "İ"), ("İx", "i"), ("xİ", "xi"),
        ("İ", "İ"), ("i\u{307}", "İ"), ("İ", "i\u{307}"), ("I", "ı"), ("ı", "I"), ("ı", "i"),
        ("ΟΔΟΣ", "οδος"), ("οδος", "ΟΔΟΣ"), ("ΣΑΣ", "σας"), ("Σ", "ς"), ("ς", "σ"), ("ΟΔΟΣ", "Σ"), ("οδος", "σ"),
        ("K", "k"), ("Å", "å"), ("Ω", "ω"), ("Ꮳ", "ꮳ"),
        ("👍🏽", "👍"), ("👍🏽", "👍🏽"), ("x👍🏽", "x"), ("🇩🇪", "🇩"), ("👨‍👩‍👧", "👩"), ("a\r\nb", "\n"), ("a\r\nb", "\r\n"),
        ("tab\there", "\t"), ("ＡＢＣ", "abc"), ("ａｂｃ", "ＡＢＣ"), ("Ⅻ", "ⅻ"), ("①", "1"),
        ("한국", "하"), ("한", "ᄒ"), ("하", "한"), ("한국", "한"), ("café", "\u{301}"), ("ﬁle", "le"),
        ("ſ", "s"), ("S", "ſ"), ("µs", "μ"), ("µ", "Μ"), ("ϐ", "β"), ("ϑ", "θ"), ("ϕ", "φ"), ("ϖ", "π"),
        ("ϰ", "κ"), ("ϱ", "ρ"), ("ϵ", "ε"), ("ẛ", "ṡ"), ("ᲃ", "с"), ("ᾳ", "αι"), ("ᾳ", "α"), ("ﬅ", "st"),
        ("ſt", "st"), ("ﬅ", "ſt"),
        ("x🏽", "x"), ("⚠️", "⚠"), ("1️⃣", "1"), ("e\u{301}\u{302}", "\u{301}"), ("e\u{301}\u{302}", "\u{302}"),
        ("\u{1C80}", "в"), ("\u{1C81}", "д"), ("\u{1C82}", "о"), ("\u{1C83}", "с"), ("\u{1C84}", "т"),
        ("\u{1C86}", "ъ"), ("\u{1C87}", "ѣ"), ("\u{1C88}", "ꙋ"), ("\u{345}", "ι"), ("ι", "\u{345}"), ("ᾼ", "αι"),
        ("ᾳ", "ᾼ"), ("ǰ", "J\u{30C}"), ("ﬆ", "ſt"), ("ı", "ı"), ("I", "i"), ("2️⃣", "2"), ("#️⃣", "#"), ("©️", "©"),
        ("a\u{302}\u{323}", "a\u{323}\u{302}"), ("ậ", "a\u{302}\u{323}"),
    ]

    /// The system language, which decides how the search folds (Turkish folds `I` otherwise); the
    /// region, and a region override such as `@rg=`, do not.
    private static var language: String { Locale.current.language.languageCode?.identifier ?? "?" }

    func testTheMatchIsWhatWasRecorded() throws {
        let recording = Recording(
            language: Self.language,
            cases: Self.pairs.map { Case(text: $0, needle: $1, contains: $0.localizedCaseInsensitiveContains($1)) })
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        let bytes = try encoder.encode(recording)
        if recordsFixtures(of: Self.self) {
            try FileManager.default.createDirectory(
                at: Self.fixture.deletingLastPathComponent(), withIntermediateDirectories: true)
            try bytes.write(to: Self.fixture)
            return
        }
        let recorded = try JSONSerialization.jsonObject(with: Data(contentsOf: Self.fixture)) as? [String: Any]
        guard (recorded?["language"] as? String) == Self.language else {
            throw XCTSkip("recorded in \(recorded?["language"] ?? "?"), running in \(Self.language)")
        }
        XCTAssertEqual(
            String(decoding: bytes, as: UTF8.self), String(decoding: try Data(contentsOf: Self.fixture), as: UTF8.self))
    }
}
