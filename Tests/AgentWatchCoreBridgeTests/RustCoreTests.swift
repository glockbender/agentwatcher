import AgentWatchCore
import AgentWatchCoreBridge
import Foundation
import XCTest

final class RustCoreTests: XCTestCase {
    /// Every request the Rust core writes reads back, through the call into Rust, as the request
    /// Swift reads from the same line.
    func testEveryWireRequestReadsTheSameThroughRust() throws {
        let url =
            URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("Fixtures/Wire/requests.jsonl")
        let lines = try String(contentsOf: url, encoding: .utf8)
            .split(separator: "\n", omittingEmptySubsequences: true)
        XCTAssertFalse(lines.isEmpty)
        for line in lines {
            let message = Data(line.utf8)
            let normalized = try RustCore.normalizedRequest(message)
            XCTAssertEqual(normalized.last, 0x0A)
            XCTAssertEqual(
                try JSONDecoder().decode(HookIngressRequest.self, from: normalized),
                try JSONDecoder().decode(HookIngressRequest.self, from: message))
        }
    }

    func testWhatIsNotARequestSaysSo() {
        XCTAssertThrowsError(try RustCore.normalizedRequest(Data("{".utf8))) {
            XCTAssertEqual($0 as? RustCore.Failure, .notARequest)
        }
        XCTAssertThrowsError(try RustCore.normalizedRequest(Data())) {
            XCTAssertEqual($0 as? RustCore.Failure, .notARequest)
        }
    }
}
