/// A `codex` that has a terminal. Its arguments may hold what a person typed: they are compared and
/// forgotten, never written anywhere.
public struct CodexTerminalProgram: Equatable, Sendable, Encodable {
    public let processID: Int32
    public let arguments: [String]
    /// The folder it works in, or `nil` when the system will not say.
    public let workingDirectory: String?

    public init(processID: Int32, arguments: [String], workingDirectory: String?) {
        self.processID = processID
        self.arguments = arguments
        self.workingDirectory = workingDirectory
    }
}
