import AgentWatchCore
import AgentWatchCoreBridge
import AgentWatchLookup
import XCTest

@testable import AgentWatchApp

/// Codex asked to trust the app's hooks, against a stand-in for its `app-server`: a script that
/// lists the hooks of a file, keeps the trust it is told to write and notes every method it was
/// asked. No Codex is started.
@MainActor
final class CodexTrustTests: XCTestCase {
    private var home: URL!
    private var codex: URL { home.appendingPathComponent(".codex", isDirectory: true) }
    private var work: URL { home.appendingPathComponent("work", isDirectory: true) }
    private let git = GitHookInstaller(bundle: URL(fileURLWithPath: "/Applications/Agent Watch.app"))
    private let sender = "/Users/someone/Library/Application Support/AgentWatch/agent-watch-send"

    override func setUp() async throws {
        home = FileManager.default.temporaryDirectory.appendingPathComponent("CodexTrust.\(UUID().uuidString)")
        for folder in [codex, work] {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        }
    }

    override func tearDown() async throws {
        try FileManager.default.removeItem(at: home)
    }

    // MARK: - The exchange

    /// What is looked for is what the installers write: one drifting from the other would leave
    /// the button with nothing to trust. Another's hook in the same file is nobody's business.
    func testALookListsEveryHookTheInstallersWriteAndAsksCodexToWriteNothing() throws {
        try installHooks(in: codex)
        let hooks = try question(codex).look().get()

        let reporting = hooks.filter { $0.purpose == "reporting" }
        XCTAssertEqual(reporting.count, try eventsInstalled(in: codex))
        XCTAssertEqual(hooks.filter { $0.purpose == "gitProtection" }.count, 1)
        XCTAssertFalse(hooks.contains { $0.command.contains("somebody else") })
        XCTAssertEqual(CodexTrustCore.looked(hooks, purpose: "reporting"), .ask(hooks))
        XCTAssertEqual(read("asked"), "initialize\ninitialized\nhooks/list\n")
        XCTAssertEqual(read("trusted"), "")
    }

    func testAYesMakesCodexTrustOursAndNotTheNeighbour() throws {
        try installHooks(in: codex)
        let question = question(codex)
        let shown = try question.look().get()

        try question.trust(shown).get()

        let trusted = read("trusted").split(separator: "\n")
        XCTAssertEqual(trusted.count, shown.count)
        XCTAssertEqual(Set(trusted.map(String.init)), Set(shown.map { "\($0.key) \($0.hash)" }))
        XCTAssertEqual(CodexTrustCore.looked(try question.look().get(), purpose: "reporting"), .trusted)
    }

    /// Codex runs the account's own folder without its name, and finds trust only under the path
    /// it works out then.
    func testOnlyAListedFolderIsNamedToCodex() throws {
        try installHooks(in: codex)
        _ = try question(codex).look().get()
        XCTAssertEqual(read("codex-home"), "none")

        try installHooks(in: work)
        _ = try question(work).look().get()
        XCTAssertEqual(read("codex-home", in: work), work.path)
    }

    func testAFolderBehindALinkIsTheSameFolder() throws {
        try installHooks(in: work)
        try FileManager.default.removeItem(at: codex)
        try FileManager.default.createSymbolicLink(at: codex, withDestinationURL: work)
        XCTAssertFalse(try question(codex).look().get().isEmpty)
    }

    func testHooksThatChangedAfterTheyWereShownAreNotTrusted() throws {
        try installHooks(in: codex)
        let question = question(codex)
        let shown = try question.look().get()
        try Data("changed".utf8).write(to: codex.appendingPathComponent("salt"))

        XCTAssertEqual(problem(question.trust(shown)), "changed")
        XCTAssertEqual(read("trusted"), "")
    }

    func testAnotherProgramUnderOurWordsIsNotOurs() throws {
        try installHooks(in: codex, sender: "/tmp/agent-watch-send", withGit: false)
        XCTAssertEqual(problem(question(codex).look()), "noneListed")
    }

    func testOurWordsInAnotherFileAreNotOurs() throws {
        try installHooks(in: codex)
        try Data("elsewhere".utf8).write(to: codex.appendingPathComponent("mode"))
        XCTAssertEqual(problem(question(codex).look()), "noneListed")
    }

    func testARefusalAWriteThatDidNotTakeAndSilenceAreTold() throws {
        try installHooks(in: codex)
        let question = question(codex)
        let shown = try question.look().get()
        for (mode, kind) in [("refusing", "refused"), ("forgetful", "stillNotTrusted"), ("ending", "noAnswer")] {
            try Data(mode.utf8).write(to: codex.appendingPathComponent("mode"))
            XCTAssertEqual(problem(question.trust(shown)), kind, mode)
        }
        try Data("silent".utf8).write(to: codex.appendingPathComponent("mode"))
        var hurried = question
        hurried.timeout = 0.5
        let started = Date()
        XCTAssertEqual(problem(hurried.look()), "noAnswer")
        XCTAssertLessThan(Date().timeIntervalSince(started), 10)
    }

    func testAServerThatWillNotEndIsStopped() throws {
        try installHooks(in: codex)
        try Data("stubborn".utf8).write(to: codex.appendingPathComponent("mode"))
        var question = question(codex)
        question.grace = 0.2
        XCTAssertFalse(try question.look().get().isEmpty)
        let server = try XCTUnwrap(pid_t(read("pid")))
        for _ in 0..<200 where kill(server, 0) == 0 { usleep(10_000) }
        XCTAssertNotEqual(kill(server, 0), 0)
    }

    func testAProgramThatIsGoneIsTold() throws {
        let question = CodexTrustQuestion(
            program: home.appendingPathComponent("gone").path, home: home, folder: codex, isDefaultFolder: true,
            senderPath: sender, gitScript: "")
        XCTAssertEqual(problem(question.look()), "didNotStart")
    }

    /// The Codex of this Mac over a home of the test's own, for a run by hand after an update of
    /// Codex: `AGENT_WATCH_REAL_CODEX=1`. It is asked what it lists and told to trust nothing.
    func testTheRealCodexListsOurHooks() throws {
        guard ProcessInfo.processInfo.environment["AGENT_WATCH_REAL_CODEX"] != nil else {
            throw XCTSkip("Set AGENT_WATCH_REAL_CODEX=1 to ask the Codex of this Mac")
        }
        let program = try XCTUnwrap(CodexTrust.program(home: FileManager.default.homeDirectoryForCurrentUser))
        try installHooks(in: work)
        try FileManager.default.removeItem(at: codex)
        try FileManager.default.createSymbolicLink(at: codex, withDestinationURL: work)
        for folder in [work, codex] {
            var asked = question(folder)
            asked.program = program
            let started = Date()
            let hooks = try asked.look().get()
            print(program, folder.lastPathComponent, hooks.count, Date().timeIntervalSince(started), hooks[0].key)
            XCTAssertEqual(hooks.count, try eventsInstalled(in: folder) + 1)
            XCTAssertEqual(
                CodexTrustCore.looked(hooks, purpose: "reporting"), .ask(hooks), "a new hook waits for trust")
        }
    }

    // MARK: - What the pages say

    func testAPressShowsTheHooksAndOnlyAYesTrustsThem() async throws {
        try installHooks(in: codex)
        let trust = CodexTrust(hasProgram: { true }) { [unowned self] in question($0) }
        XCTAssertEqual(trust.offer(for: codex, .reporting), .ask)

        trust.press(codex, .reporting)
        XCTAssertEqual(trust.offer(for: work, .reporting), .asking, "one folder is asked about at a time")
        await settle(trust)
        let shown = try XCTUnwrap(trust.shown)
        XCTAssertTrue(shown.text.contains(sender))
        XCTAssertTrue(shown.text.contains(git.script))
        XCTAssertTrue(shown.text.contains(codex.appendingPathComponent("hooks.json").path))

        trust.cancel()
        XCTAssertEqual(trust.offer(for: codex, .reporting), .ask)
        XCTAssertEqual(read("trusted"), "")

        trust.confirm(shown)
        await settle(trust)
        XCTAssertNil(trust.shown)
        XCTAssertEqual(trust.offer(for: codex, .reporting), .trusted)
        XCTAssertEqual(trust.offer(for: work, .reporting), .ask)

        trust.hooksChanged(in: codex)
        XCTAssertEqual(trust.offer(for: codex, .reporting), .ask)
        trust.press(codex, .reporting)
        await settle(trust)
        XCTAssertNil(trust.shown, "nothing is left to ask about")
        XCTAssertEqual(trust.offer(for: codex, .reporting), .trusted)
    }

    func testAnAnswerFromBeforeTheHooksWereRewrittenDoesNotCount() async throws {
        try installHooks(in: codex)
        let trust = CodexTrust(hasProgram: { true }) { [unowned self] in question($0) }
        trust.press(codex, .reporting)
        trust.hooksChanged(in: codex)
        await settle(trust)
        XCTAssertNil(trust.shown)
        XCTAssertEqual(trust.offer(for: codex, .reporting), .ask)
    }

    /// Trust does not turn a hook on, so a row must not promise that it runs.
    func testHooksTurnedOffInCodexAreNamedAndNotCalledTrusted() async throws {
        try installHooks(in: codex)
        try Data("off".utf8).write(to: codex.appendingPathComponent("mode"))
        let trust = CodexTrust(hasProgram: { true }) { [unowned self] in question($0) }
        trust.press(codex, .reporting)
        await settle(trust)
        XCTAssertNil(trust.shown)
        XCTAssertEqual(trust.offer(for: codex, .reporting), .ask)
        XCTAssertTrue(try XCTUnwrap(trust.problem(in: codex)).contains("turned off"))
        XCTAssertEqual(problem(question(codex).trust([])), "turnedOff")
    }

    func testAFailureStaysWithItsFolderUntilThePageIsOpenedAgain() async throws {
        let trust = CodexTrust(hasProgram: { true }) { [unowned self] in question($0) }
        trust.press(codex, .reporting)
        await settle(trust)
        XCTAssertNotNil(trust.problem(in: codex))
        XCTAssertNil(trust.problem(in: work))
        trust.pageOpened()
        XCTAssertNil(trust.problem(in: codex))
    }

    /// A Codex inside an application bundle is never started, so nothing is offered for it. A link
    /// to it is the same program.
    func testACodexInsideAnApplicationIsNotAsked() throws {
        let bundled = home.appendingPathComponent("Codex.app/Contents/Resources/codex")
        let link = home.appendingPathComponent("bin/codex")
        let own = home.appendingPathComponent("own/codex")
        for file in [bundled, link, own] {
            try FileManager.default.createDirectory(
                at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        }
        for file in [bundled, own] { try Data("#!/bin/sh\n".utf8).write(to: file) }
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: bundled)

        XCTAssertTrue(AgentInstallationLookup.isInsideApplication(bundled.path))
        XCTAssertTrue(AgentInstallationLookup.isInsideApplication(link.path))
        XCTAssertFalse(AgentInstallationLookup.isInsideApplication(own.path))
        XCTAssertEqual(CodexTrust.unavailable().offer(for: codex, .reporting), .unavailable)
    }

    /// The sender of another copy in the file: Codex knows Git protection's hook alone as ours,
    /// and a yes to that one says nothing of the rows about sessions.
    func testARowClaimsTrustOnlyForItsOwnHooks() async throws {
        try installHooks(in: codex, sender: "/Users/someone/build/AgentWatchSend")
        let trust = CodexTrust(hasProgram: { true }) { [unowned self] in question($0) }
        trust.press(codex, .reporting)
        await settle(trust)
        XCTAssertNil(trust.shown)
        XCTAssertEqual(trust.problem(in: codex), CodexTrustCore.problem(.noneListed).text)

        trust.press(codex, .gitProtection)
        await settle(trust)
        trust.confirm(try XCTUnwrap(trust.shown))
        await settle(trust)
        XCTAssertEqual(trust.offer(for: codex, .gitProtection), .trusted)
        XCTAssertEqual(trust.offer(for: codex, .reporting), .ask)
    }

    /// The hooks about sessions are trusted already and Git protection's is new: the yes to that
    /// one also answers the row it was pressed in.
    func testAYesToTheOtherHooksAlsoAnswersThePressedRow() async throws {
        try installHooks(in: codex)
        let hooks = try question(codex).look().get().filter { $0.purpose == "reporting" }
        try Data(hooks.map { "\($0.key) \($0.hash)\n" }.joined().utf8)
            .write(to: codex.appendingPathComponent("trusted"))
        let trust = CodexTrust(hasProgram: { true }) { [unowned self] in question($0) }
        trust.press(codex, .reporting)
        await settle(trust)
        let shown = try XCTUnwrap(trust.shown)
        XCTAssertFalse(shown.text.contains(sender))
        trust.confirm(shown)
        await settle(trust)
        XCTAssertEqual(trust.offer(for: codex, .reporting), .trusted)
        XCTAssertEqual(trust.offer(for: codex, .gitProtection), .trusted)
    }

    func testAQuestionNobodyWaitsForIsNotAsked() async throws {
        try installHooks(in: codex)
        let trust = CodexTrust(hasProgram: { true }) { [unowned self] in question($0) }
        trust.press(codex, .reporting)
        trust.windowClosed()
        await settle(trust)
        XCTAssertNil(trust.shown, "it would open over whatever page comes next")

        trust.press(codex, .reporting)
        await settle(trust)
        XCTAssertNotNil(trust.shown)
        trust.press(codex, .reporting)
        await settle(trust)
        XCTAssertNotNil(trust.shown, "a question that was never presented must not block the press")
        trust.pageOpened()
        XCTAssertNil(trust.shown)
    }

    /// A look at the chats while Codex answers, and back.
    func testAPersonBackBeforeTheAnswerIsAsked() async throws {
        try installHooks(in: codex)
        let trust = CodexTrust(hasProgram: { true }) { [unowned self] in question($0) }
        trust.press(codex, .reporting)
        trust.windowClosed()
        trust.pageOpened()
        await settle(trust)
        XCTAssertNotNil(trust.shown)
    }

    /// The hooks were written again after the yes: what Codex did is told, and the row asks anew.
    func testAYesOvertakenByAChangeIsLoggedAndNotClaimed() async throws {
        try installHooks(in: codex)
        let trust = CodexTrust(hasProgram: { true }) { [unowned self] in question($0) }
        var log: [String] = []
        trust.onLog = { log.append($0) }
        trust.press(codex, .reporting)
        await settle(trust)
        trust.confirm(try XCTUnwrap(trust.shown))
        trust.hooksChanged(in: codex)
        await settle(trust)
        XCTAssertEqual(trust.offer(for: codex, .reporting), .ask)
        XCTAssertEqual(log.count, 1)
    }

    /// The page's own way through: its press, the yes, and a removal that ends the claim.
    func testTheToolingPageForgetsTheTrustWhenItsHooksAreTakenOut() async throws {
        try installHooks(in: codex)
        try FileManager.default.removeItem(at: codex.appendingPathComponent("hooks.json"))
        let build = home.appendingPathComponent("build", isDirectory: true)
        try FileManager.default.createDirectory(at: build, withIntermediateDirectories: true)
        let send = build.appendingPathComponent("AgentWatchSend")
        try Data("#!/bin/sh\n".utf8).write(to: send)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: send.path)
        let program = home.appendingPathComponent("codex").path
        let coordinator = ToolingCoordinator(
            installer: ToolingInstaller(home: home), heard: AgentHeardStore(directoryURL: home),
            sender: SenderLink(directoryURL: home), executableURL: build.appendingPathComponent("AgentWatch"),
            gitHook: git, codexProgram: { program })
        coordinator.press(.defaultHooks(.codex))
        XCTAssertEqual(coordinator.facts.codexTrust, [codex.path: .ask])

        coordinator.press(.trustCodexHooks(folder: codex.path))
        await settle(coordinator.codexTrust)
        XCTAssertNil(coordinator.facts.lastError)
        coordinator.codexTrust.confirm(try XCTUnwrap(coordinator.codexTrust.shown))
        await settle(coordinator.codexTrust)
        XCTAssertEqual(coordinator.facts.codexTrust, [codex.path: .trusted])

        coordinator.press(.defaultHooks(.codex))
        XCTAssertEqual(coordinator.facts.codexTrust, [codex.path: .ask])
    }

    /// The press stands in the rows whose hooks are all there, and an answer takes its place.
    func testTheRowsOfferItWhereTheHooksAreAllThere() throws {
        func rows(_ offer: CodexTrust.Offer, _ state: ToolingInstallationState = .unheard) -> [ToolingReportRow] {
            ToolingRules.agentSections(
                hookState: { _ in state }, hooksPath: { _ in "" },
                folders: { source in
                    guard source == .codex else { return [] }
                    return [
                        ToolingFolderReading(
                            folder: self.codex.path, isDefault: true, exists: true, state: state, hooksPath: "")
                    ]
                },
                codexTrust: [codex.path: offer]
            )[AgentSource.allCases.firstIndex(of: .codex)!].rows
        }
        let press = ToolingPress.trustCodexHooks(folder: codex.path)
        XCTAssertEqual(rows(.ask)[0].actions.first?.press, press)
        XCTAssertEqual(rows(.ask)[0].actions.first?.isEnabled, true)
        XCTAssertEqual(rows(.asking)[0].actions.first?.isEnabled, false)
        XCTAssertFalse(rows(.unavailable)[0].actions.contains { $0.press == press })
        XCTAssertFalse(rows(.ask, .absent)[0].actions.contains { $0.press == press })
        XCTAssertFalse(rows(.trusted)[0].actions.contains { $0.press == press })
        XCTAssertEqual(rows(.trusted)[0].nextStep, CodexTrustCore.words.trusted)
    }

    // MARK: -

    private func settle(_ trust: CodexTrust) async {
        for _ in 0..<2_000 where trust.offer(for: home, .reporting) == .asking {
            try? await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertNotEqual(trust.offer(for: home, .reporting), .asking)
    }

    private func question(_ folder: URL) -> CodexTrustQuestion {
        CodexTrustQuestion(
            program: home.appendingPathComponent("codex").path, home: home, folder: folder,
            isDefaultFolder: folder == codex, senderPath: sender, gitScript: git.script)
    }

    /// The real installer's file, Git protection's group as its writer spells it, and somebody
    /// else's hook before them.
    private func installHooks(in folder: URL, sender: String? = nil, withGit: Bool = true) throws {
        let program = home.appendingPathComponent("codex")
        try Data(Self.server.utf8).write(to: program)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: program.path)

        var groups: [[String: Any]] = [["hooks": [["type": "command", "command": "echo somebody else"]]]]
        if withGit {
            let command = git.hookCommand(for: .codex)
            groups.append(["matcher": "Bash", "hooks": [["type": "command", "command": command, "timeout": 10]]])
        }
        let file = folder.appendingPathComponent("hooks.json")
        try JSONSerialization.data(withJSONObject: ["hooks": ["PreToolUse": groups]]).write(to: file)
        try ToolingInstaller(home: home).installHooks(
            for: .codex, in: folder, senderPath: sender ?? self.sender)
    }

    /// How many events the installer registered in a folder.
    private func eventsInstalled(in folder: URL) throws -> Int {
        let data = try Data(contentsOf: folder.appendingPathComponent("hooks.json"))
        guard case let .found(senders)? = AgentInstallCore.senders(in: data, of: .codex) else { return 0 }
        return senders.count
    }

    private func read(_ name: String, in folder: URL? = nil) -> String {
        (try? String(contentsOf: (folder ?? codex).appendingPathComponent(name), encoding: .utf8)) ?? ""
    }

    private func problem<Value>(_ outcome: Result<Value, CodexTrustCore.Problem>) -> String? {
        guard case let .failure(problem) = outcome else { return nil }
        XCTAssertFalse(problem.text.isEmpty)
        return problem.kind
    }

    /// Perl, because every macOS has it with a JSON reader. The files it keeps lie in the folder
    /// it was asked about; `mode` there makes it refuse, forget, end, say nothing or
    /// list the hooks as turned off or as those of another file.
    private static let server = #"""
        #!/usr/bin/perl
        use strict; use warnings; use JSON::PP; use Digest::SHA qw(sha256_hex); $| = 1;
        my $root = $ENV{CODEX_HOME} // "$ENV{HOME}/.codex";
        sub slurp { my $f; open($f, '<', "$root/$_[0]") or return ''; local $/; my $t = <$f>; return $t // '' }
        sub add { my ($name, $text) = @_; open(my $f, '>>', "$root/$name") or die; print $f $text; close $f }
        my $mode = slurp('mode');
        open(my $h, '>', "$root/codex-home") or die; print $h ($ENV{CODEX_HOME} // 'none'); close $h;
        open(my $p, '>', "$root/pid") or die; print $p $$; close $p;
        $SIG{TERM} = 'IGNORE' if $mode eq 'stubborn';
        die "wrong words" unless "@ARGV" eq 'app-server';
        while (my $line = <STDIN>) {
            my $asked = decode_json($line);
            add('asked', "$asked->{method}\n");
            next unless defined $asked->{id};
            next if $mode eq 'silent';
            print encode_json({ method => 'note', params => { id => $asked->{id} } }), "\n";
            my $result = {};
            if ($asked->{method} eq 'hooks/list') {
                my $trusted = slurp('trusted'); my $salt = slurp('salt'); my @hooks;
                my $all = decode_json(slurp('hooks.json'))->{hooks};
                for my $event (sort keys %$all) {
                    my $group = 0;
                    for my $entry (@{ $all->{$event} }) {
                        my $place = 0;
                        for my $hook (@{ $entry->{hooks} }) {
                            my $key = "$root/hooks.json:$event:$group:$place";
                            my $hash = 'sha256:' . sha256_hex(JSON::PP->new->canonical->encode($hook) . $salt);
                            push @hooks, { key => $key, eventName => lcfirst($event), command => $hook->{command},
                                source => 'user', sourcePath => $mode eq 'elsewhere' ? "$root/other/hooks.json" : "$root/hooks.json",
                                enabled => $mode eq 'off' ? JSON::PP::false : JSON::PP::true,
                                currentHash => $hash,
                                trustStatus => index($trusted, "$key $hash\n") >= 0 ? 'trusted' : 'untrusted' };
                            $place++;
                        }
                        $group++;
                    }
                }
                $result = { data => [{ cwd => $asked->{params}{cwds}[0], hooks => \@hooks, warnings => [], errors => [] }] };
            } elsif ($asked->{method} eq 'config/batchWrite') {
                exit 0 if $mode eq 'ending';
                if ($mode eq 'refusing') {
                    print encode_json({ id => $asked->{id}, error => { message => 'read-only configuration' } }), "\n";
                    next;
                }
                my $value = $asked->{params}{edits}[0]{value};
                if ($mode ne 'forgetful') { add('trusted', "$_ $value->{$_}{trusted_hash}\n") for sort keys %$value }
            }
            print encode_json({ id => $asked->{id}, result => $result }), "\n";
        }
        sleep 60 if $mode eq 'stubborn';
        """#
}
