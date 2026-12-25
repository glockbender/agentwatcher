import AgentWatchCore
import AgentWatchCoreBridge
import Foundation

@testable import AgentWatchApp

extension GitHookInstaller {
    /// The command the app writes into an empty profile, for a test that writes the profile itself.
    func hookCommand(for source: AgentSource) -> String {
        guard
            case let .write(data, _)? = GitHookProfileCore.edit(
                nil, action: .install, source: source, script: script, file: ""),
            let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            let events = root["hooks"] as? [String: Any],
            let groups = events["PreToolUse"] as? [[String: Any]],
            let entry = (groups.first?["hooks"] as? [[String: Any]])?.first
        else { return "" }
        return entry["command"] as? String ?? ""
    }
}
