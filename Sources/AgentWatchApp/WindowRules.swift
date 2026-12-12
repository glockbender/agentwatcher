import AgentWatchCoreBridge

/// Where the window rules are answered: the core (`WindowCore`) first, the Swift rules beside each
/// call when the core refuses or a number is not finite. The fixture test
/// (`WindowRulesFixtureTests`) records through the Swift rules and checks the core answers the
/// same.
enum WindowRules {
    @TaskLocal static var usesSwiftRules = false
}
