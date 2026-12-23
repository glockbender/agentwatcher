import Foundation

/// What the Git Protection page does to the rules and says about them, apart from its views.
extension GitProtectionRules {
    public enum Change {
        case save(GitBranchType)
        case moveEarlier, moveLater
        case remove
    }

    /// Changes one operation's rules, everywhere or in one repository, and says whether there was
    /// anything to change. The first rule that matches decides, so a new one goes first.
    /// `index` is the rule the change is about; none means a new rule.
    @discardableResult
    public mutating func edit(
        _ operation: GitBranchOperation, repository: String?, index: Int?, change: Change
    ) -> Bool {
        var scoped = repository.map { repositories[$0] ?? Rules() } ?? global
        var list = scoped[operation]
        if let index, !list.indices.contains(index) { return false }
        switch (change, index) {
        case (.save(let rule), let index?): list[index] = rule
        case (.save(let rule), nil): list.insert(rule, at: 0)
        case (.moveEarlier, let index?) where index > 0: list.swapAt(index, index - 1)
        case (.moveLater, let index?) where index + 1 < list.count: list.swapAt(index, index + 1)
        case (.remove, let index?): list.remove(at: index)
        default: return false
        }
        scoped[operation] = list
        if let repository {
            repositories[repository] = scoped.isEmpty ? nil : scoped
        } else {
            global = scoped
        }
        return true
    }

    /// The level a branch would get, and why.
    public func preview(
        _ operation: GitBranchOperation, branch: String, repository: String?, evidence: GitDeletionPreview
    ) -> (level: GitCheckLevel, reason: String) {
        let protected = evidence == .builtIn || (operation != .push && evidence != .dependsOnRemote)
        let choice = level(for: operation, branch: branch, repository: repository, protected: protected)
        var reason =
            choice.source.map { "Matches rule “\($0)”." }
            ?? (protected ? "Uses the Protected branches rule." : "Uses the default for \(operation.title).")
        if operation != .push && evidence == .dependsOnRemote {
            let remote = level(for: operation, branch: branch, repository: repository, protected: true).level
            if remote != choice.level {
                reason += " If this is the remote’s default branch: \(remote.title)."
            }
        }
        return (choice.level, reason)
    }
}

extension GitBranchType {
    /// The patterns typed into the rule's field, separated by spaces or lines.
    public static func patterns(typed: String) -> [String] {
        typed.split(whereSeparator: \.isWhitespace).map(String.init)
    }

    /// The rule as saved from the editor. A rule named by its patterns is renamed with them; one
    /// with a name of its own keeps it.
    public static func saved(_ existing: Self?, patterns: [String], level: GitCheckLevel) -> Self {
        let name = patterns.joined(separator: " ")
        var rule = existing ?? Self(name: name, patterns: [], level: level)
        if rule.name == rule.patterns.joined(separator: " ") { rule.name = name }
        rule.patterns = patterns
        rule.level = level
        return rule
    }
}

extension GitBranchOperation {
    public var title: String {
        switch self {
        case .push: "Push"
        case .forcePush: "Force Push"
        case .delete: "Delete Remote Branch"
        }
    }
}

extension GitCheckLevel {
    public var title: String {
        switch self {
        case .none: "Allow"
        case .click: "Confirm"
        case .name: "Confirm + type repository name"
        case .forbid: "Block"
        }
    }
}
