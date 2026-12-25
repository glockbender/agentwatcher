import Foundation

/// What is known about whether an agent's hook records have ever run.
///
/// Not readable from any configuration: a file says what an agent is asked for, never what it
/// does with it. Codex skips a hook it has not been told to trust, so complete records and a
/// silent agent look identical on disk.
public enum HookDelivery: Equatable, Sendable {
    /// An event has arrived from this agent. Proof, and it does not expire.
    case arrived
    /// Agent Watch installed these records itself and has heard nothing from the agent since.
    case nothingSinceInstall
    /// Nothing is known. The records predate this app keeping track, so silence says nothing
    /// about them — the alternative would be to announce a fault on the first launch of every
    /// setup that already worked.
    case unknown
}

/// How much of Agent Watch is installed in one agent.
public enum ToolingInstallationState: Equatable, Sendable {
    /// Nothing of ours is there.
    case absent
    /// Every hook is registered against a sender that exists, and at least one event has
    /// arrived from this agent.
    case installed
    /// Registered and complete, and not one event has ever arrived from this agent.
    ///
    /// Reading this as `installed` states something nothing has shown. For Codex it is the
    /// ordinary state right after installing: it skips a hook whose definition it has not been
    /// asked to trust, so the records sit there and nothing fires — and a person has no way to
    /// notice, because it looks exactly like an agent nobody used today.
    ///
    /// Only "never", not "not lately". An agent somebody has not opened this week is not a
    /// fault, and saying so would be the nagging this design avoids.
    case unheard
    /// Some hooks are not there.
    ///
    /// They are named rather than counted, in the order the set declares them: "2 of 15
    /// missing" says there is a problem and nothing about which one, and what to do about it
    /// depends on which.
    case incomplete(missing: [String])
    /// Registered, but naming a sender that is no longer there.
    ///
    /// The test is whether the file exists, not whether the path is the one this app would
    /// write today. A development build and an installed bundle both work — the sender only
    /// delivers to a socket — so comparing an entry against "what I would write now" would
    /// call a working setup broken every time a person switched between them.
    case stale(senderPaths: [String])
    /// The file is there and this app cannot read it.
    ///
    /// Deliberately not `absent`, which is what it used to read as. Absent invites installing,
    /// and installing writes — over a file whose contents nobody can state. The two look the
    /// same to a reader and are opposites to a writer, which is the whole reason this case
    /// exists rather than being folded into the one beside it.
    case unreadable
}
