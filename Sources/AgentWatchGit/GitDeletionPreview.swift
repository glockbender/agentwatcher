import AgentWatchCoreBridge
import Foundation

/// Asks Git what a repository says about a branch before the destination is asked for its current
/// default branch. What to ask, what the answers mean and which commands change the repository's
/// own rule are the core's (`GitCommandCore`).
public enum GitDeletionPreview {
    /// Makes the repository's own rule for the branch stand or go, and reads again.
    public static func setProjectRule(
        in folder: URL, branch: String, protected: Bool
    ) throws -> GitRulesCore.Evidence {
        let before = try reading(in: folder, branch: branch, protected: protected)
        guard !before.changes.isEmpty else { return before.evidence }
        for change in before.changes {
            let result = try GitCommand.run(change.arguments, in: folder)
            guard change.accepted.contains(result.status) else {
                throw GitRulesCore.Problem(text: GitRulesCore.texts.projectRuleNotSaved)
            }
        }
        return try read(in: folder, branch: branch)
    }

    public static func read(in folder: URL, branch: String) throws -> GitRulesCore.Evidence {
        try reading(in: folder, branch: branch, protected: nil).evidence
    }

    private static func reading(in folder: URL, branch: String, protected: Bool?) throws -> GitCommandCore.Reading {
        let answers = try GitCommandCore.questions(about: branch).map { question in
            let result = try GitCommand.run(question, in: folder)
            return GitCommandCore.Answer(status: result.status, output: result.output)
        }
        return try GitCommandCore.reading(of: branch, answers: answers, protected: protected)
    }
}
