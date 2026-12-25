import Foundation

/// How the ends of a session's files are read, handed in so tests can stand in for the disk.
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
