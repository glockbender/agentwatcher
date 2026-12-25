import AgentWatchCoreBridge
import Foundation

/// Asks Git what a repository says about a branch before the destination is asked for its current
/// default branch. What the answers mean is the core's (`GitRulesCore.evidence`).
public enum GitDeletionPreview {
    /// Git locks the repository config for each write. Matching the exact previous value avoids
    /// replacing other branches, including concurrent edits from a second working copy. Every
    /// spelling of the name goes, since every one of them protects the branch.
    public static func setProjectRule(
        in folder: URL, branch: String, protected: Bool
    ) throws -> GitRulesCore.Evidence {
        let key = GitRulesCore.protectedBranchKey
        let current = try read(in: folder, branch: branch)
        switch (protected, current) {
        case (true, .dependsOnRemote):
            let result = try GitCommand.run(
                ["config", "--local", "--fixed-value", "--replace-all", "--", key, branch, branch], in: folder)
            guard result.status == 0 else { throw PreviewError.writeFailed }
        case (false, .projectRule):
            let own = try values(in: folder, includeFiles: false)
            guard let spellings = GitRulesCore.protectedSpellings(of: branch, in: own) else {
                throw PreviewError.writeFailed
            }
            for spelling in spellings {
                let result = try GitCommand.run(
                    ["config", "--local", "--fixed-value", "--unset-all", "--", key, spelling], in: folder)
                // Another writer may already have removed the rule. Read the effective setting below.
                guard result.status == 0 || result.status == 5 else { throw PreviewError.writeFailed }
            }
        default:
            return current
        }
        return try read(in: folder, branch: branch)
    }

    public static func read(in folder: URL, branch: String) throws -> GitRulesCore.Evidence {
        guard GitRulesCore.canNameABranch(branch) else { throw PreviewError.invalidBranch }
        let root = try GitCommand.run(["rev-parse", "--show-toplevel"], in: folder)
        guard root.status == 0 else { throw PreviewError.unreadableRepository }
        let format = try GitCommand.run(["check-ref-format", "refs/heads/" + branch], in: folder)
        if format.status == 1 { throw PreviewError.invalidBranch }
        guard format.status == 0 else { throw PreviewError.unreadableRepository }
        guard
            let evidence = GitRulesCore.evidence(
                branch: branch, own: try values(in: folder, includeFiles: false),
                included: try values(in: folder, includeFiles: true))
        else { throw PreviewError.unreadableRepository }
        return evidence
    }

    private static func values(in folder: URL, includeFiles: Bool) throws -> [String] {
        let config = try GitCommand.run(
            [
                "config", "--local", includeFiles ? "--includes" : "--no-includes", "--null", "--get-all",
                GitRulesCore.protectedBranchKey,
            ],
            in: folder)
        guard config.status == 0 || config.status == 1 else { throw PreviewError.unreadableRepository }
        return config.output.split(separator: 0).map { String(decoding: $0, as: UTF8.self) }
    }

    private enum PreviewError: LocalizedError {
        case invalidBranch, unreadableRepository, writeFailed

        var errorDescription: String? {
            switch self {
            case .invalidBranch: GitRulesCore.texts.invalidBranch
            case .unreadableRepository: GitRulesCore.texts.unreadableRepository
            case .writeFailed: GitRulesCore.texts.projectRuleNotSaved
            }
        }
    }
}
