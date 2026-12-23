import AgentWatchCore
import Darwin
import Foundation

/// The `codex` programs of this person's that have a terminal: what may be showing a thread of the
/// server terminals share. Which of them does is the core's to say (`codex_clients`).
public enum CodexTerminalPrograms {
    public static func running() -> [CodexTerminalProgram] {
        AgentProcessScanner.allProcessIDs().compactMap { processID in
            // The name first: it is one call, and all but a few processes stop at it.
            guard
                AgentProcessLocator.commandName(of: processID)?.lowercased() == "codex",
                AgentProcessLocator.terminalState(of: processID) == .attached,
                let arguments = AgentProcessLocator.commandArguments(of: processID)
            else {
                return nil
            }
            return CodexTerminalProgram(
                processID: processID, arguments: arguments,
                workingDirectory: AgentProcessLocator.workingDirectoryPath(of: processID))
        }
    }
}
