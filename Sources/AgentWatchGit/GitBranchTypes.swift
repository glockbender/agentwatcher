import Foundation

/// How a force push or a remote deletion of a branch is checked, weakest first.
public enum GitCheckLevel: String, Codable, CaseIterable, Comparable, Sendable {
    /// No window: the agent's own `git push` goes through.
    case none
    /// One confirmation.
    case click
    /// Confirmation plus typing the repository name.
    case name
    /// Always refused; the person runs the command from a terminal.
    case forbid

    private var rank: Int {
        switch self {
        case .none: 0
        case .click: 1
        case .name: 2
        case .forbid: 3
        }
    }

    public static func < (lhs: Self, rhs: Self) -> Bool { lhs.rank < rhs.rank }
}

/// A named group of branches, chosen by glob patterns on the branch name.
public struct GitBranchType: Codable, Identifiable, Sendable {
    /// Only for SwiftUI lists; the file has no identity for a type but its place.
    public var id = UUID()
    public var name: String
    public var patterns: [String]
    public var level: GitCheckLevel

    public init(name: String, patterns: [String], level: GitCheckLevel) {
        self.name = name
        self.patterns = patterns
        self.level = level
    }

    private enum CodingKeys: String, CodingKey {
        case name, patterns, level
    }
}

extension GitBranchType: Equatable {
    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.name == rhs.name && lhs.patterns == rhs.patterns && lhs.level == rhs.level
    }
}

/// Version 1 is read to migrate existing settings into GitProtectionRules.
enum LegacyGitBranchRules {
    struct Table: Decodable {
        let types: [GitBranchType]
    }
}

enum GitBranchTypes {
    /// `*` matches any run of characters, `/` included; `?` matches one character; everything
    /// else matches itself. Compared by Unicode scalar, as the Rust side compares `char`s.
    static func matches(pattern: String, name: String) -> Bool {
        let pattern = Array(pattern.unicodeScalars)
        let name = Array(name.unicodeScalars)
        var p = 0
        var n = 0
        var star: (pattern: Int, name: Int)?
        while n < name.count {
            if p < pattern.count, pattern[p] == "?" || pattern[p] == name[n] {
                p += 1
                n += 1
            } else if p < pattern.count, pattern[p] == "*" {
                star = (p, n)
                p += 1
            } else if let last = star {
                p = last.pattern + 1
                n = last.name + 1
                star = (last.pattern, last.name + 1)
            } else {
                return false
            }
        }
        return pattern[p...].allSatisfy { $0 == "*" }
    }

}
