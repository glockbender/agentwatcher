import AgentWatchCore
import Foundation

/// Reads what a session says about itself in its own files, as the app reads them.
///
/// The hook sender is Rust (`native/sender`) and reads the same files by the twin rules in
/// `native/core/src/session_description.rs`; tests of the same names on both sides keep the two
/// agreeing. The app never receives a path: it finds the transcript itself through
/// `TranscriptLocator` and reads it here.
///
/// Every step is fail-open. The on-disk shapes below are undocumented internals of Claude
/// Code and Codex — they have changed before — so a missing file or an unfamiliar layout
/// must degrade to "not known", never to an error or a stall.
public enum SessionDescriptionResolver {
    /// Claude rewrites these records on most turns, so a tail is enough and a full read of a
    /// multi-megabyte transcript is never warranted.
    ///
    /// The window is generous on purpose. Measured across eight recent transcripts, the last
    /// title sat between 0.5 KB and 30 KB from the end — one large tool result past it would
    /// have pushed it out of a 64 KB window, and the session would then have shown the
    /// generic fallback name with nothing to explain it.
    ///
    /// Reading it costs nothing worth protecting: with the Swift sender this replaced, an
    /// invocation that read the tail of an 85 MB transcript and one that opened no file at all
    /// both took 0.77 s, which was process start-up and nothing else. So the hook sender reads
    /// it on every event rather than only on turn boundaries — a session already running when
    /// the widget starts would otherwise keep a placeholder name until its next turn ended.
    public static let transcriptTailByteCount = 256 * 1024
    /// Measured on Codex 0.162.0-alpha.2: a transcript opens with `session_meta`, which carries
    /// the instructions the thread started with, 23 KB on this machine. A window that ends
    /// before that record's newline reads as a record not yet written.
    static let codexSessionMetaByteCount = 64 * 1024

    /// Claude writes the session's name and `gitBranch` into the transcript.
    /// The backward pass stops once it finds both.
    public static func claudeDescription(inTranscriptTail tail: Data) -> SessionDescription {
        let lines = linesNewestFirst(in: tail)
        var title = customTitle(inLinesNewestFirst: lines)
        var branch: String?

        for fields in lines.lazy.compactMap(object(inLine:)) {
            if title == nil, case .string("ai-title")? = fields["type"], case let .string(value)? = fields["aiTitle"] {
                title = value
            }
            if branch == nil, case let .string(value)? = fields["gitBranch"], !value.isEmpty {
                branch = value
            }
            if title != nil, branch != nil {
                break
            }
        }
        return SessionDescription(title: title, gitBranch: branch)
    }

    /// The name a person gave the session with `/rename` or `claude --name`. Claude Code puts
    /// it above its own `ai-title`, in the terminal tab and in `/resume`, so the widget does
    /// too — and it is the only name a session has when Claude Code generates none.
    ///
    /// Only the newest record counts: an empty one is how a name is taken back, and the name
    /// it replaced must not come back. Lines are matched as text before any is decoded, the
    /// way Claude Code finds this record itself: a session nobody named has none, and proving
    /// that by decoding would cost a decode of every line in the tail on every event.
    private static func customTitle(inLinesNewestFirst lines: [Substring]) -> String? {
        let newest = lines.lazy
            .filter { $0.contains(#""custom-title""#) }
            .compactMap(object(inLine:))
            .first { fields in
                if case .string("custom-title")? = fields["type"] { true } else { false }
            }
        guard
            case let .string(name)? = newest?["customTitle"],
            !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else {
            return nil
        }
        return name
    }

    /// The lines of a JSON-lines tail, newest first.
    ///
    /// Two details matter. The bytes are decoded with `String(decoding:as:)`, not
    /// `String(data:encoding:)`: a tail can begin in the middle of a multi-byte character —
    /// routine for Cyrillic or emoji — and the strict initialiser would return nothing for
    /// the whole buffer, defeating the per-line recovery. And a partial tail read slices its
    /// first line in half, so a caller skips an unparsable line rather than treating it as the
    /// end of useful data.
    private static func linesNewestFirst(in data: Data) -> [Substring] {
        String(decoding: data, as: UTF8.self)
            .split(separator: "\n", omittingEmptySubsequences: true)
            .reversed()
    }

    private static func object(inLine line: Substring) -> [String: JSONValue]? {
        guard
            let value = try? JSONDecoder().decode(JSONValue.self, from: Data(line.utf8)),
            case let .object(fields) = value
        else {
            return nil
        }
        return fields
    }
}

/// The file reads the resolver needs, isolated so tests can exercise the parsing without
/// touching a real home directory.
public struct TitleFileSystem: Sendable {
    public let readTail: @Sendable (String, Int) -> Data?
    public let readHead: @Sendable (String, Int) -> Data?

    public init(
        readTail: @escaping @Sendable (String, Int) -> Data?,
        readHead: @escaping @Sendable (String, Int) -> Data? = { _, _ in nil }
    ) {
        self.readTail = readTail
        self.readHead = readHead
    }

    public static let live = TitleFileSystem(
        readTail: { path, byteCount in
            guard byteCount > 0, let handle = FileHandle(forReadingAtPath: path) else {
                return nil
            }
            defer { try? handle.close() }
            guard let end = try? handle.seekToEnd() else {
                return nil
            }
            // Unsigned arithmetic: subtracting from a file shorter than the window would wrap.
            let offset = end > UInt64(byteCount) ? end - UInt64(byteCount) : 0
            guard (try? handle.seek(toOffset: offset)) != nil else {
                return nil
            }
            return try? handle.readToEnd()
        },
        readHead: { path, byteCount in
            guard byteCount > 0, let handle = FileHandle(forReadingAtPath: path) else {
                return nil
            }
            defer { try? handle.close() }
            return try? handle.read(upToCount: byteCount)
        }
    )
}
