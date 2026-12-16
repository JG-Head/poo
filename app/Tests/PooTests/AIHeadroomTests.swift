import SwiftUI
import XCTest
@testable import Poo

/// The panel's AI ring, and the account its tooltip points at.
final class AIHeadroomTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func window(_ label: String, _ used: Double, resetIn hours: Double? = nil) -> AIWindowUsage {
        AIWindowUsage(id: label, label: label, usedPercent: used, resetAt: hours.map { now.addingTimeInterval($0 * 3600) },
                      period: AIAlertEngine.period(kind: "", label: label))
    }

    private func account(_ name: String, _ windows: AIWindowUsage...) -> AIAccountUsage {
        AIAccountUsage(id: name, provider: name.lowercased(), providerName: name, color: .blue, windows: windows)
    }

    func testTheTightestLimitDecides() throws {
        let room = try XCTUnwrap(AIHeadroom([
            account("Claude", window("Session", 24), window("Weekly", 77)),
            account("Codex", window("Session", 40), window("Weekly", 64)),
        ]))
        XCTAssertEqual(room.best.name, "Codex")
        XCTAssertEqual(room.best.used, 64)
        XCTAssertEqual(room.limits.map(\.name), ["Codex", "Claude"])
    }

    /// A spent week leaves the 5-hour limit at 0%: that group is not free.
    func testASpentWeekIsNotRoom() throws {
        let room = try XCTUnwrap(AIHeadroom([
            account("Antigravity", window("Gemini 5-hour", 11), window("Gemini weekly", 80),
                    window("Claude/GPT 5-hour", 0), window("Claude/GPT weekly", 100)),
        ]))
        XCTAssertEqual(room.best.name, "Antigravity · Gemini")
        XCTAssertEqual(room.best.used, 80, "each group has its own week")
        XCTAssertEqual(room.limits.map(\.spent), [false, true])
    }

    /// Only a spent week takes the 5 hours away; a half-used one doesn't.
    func testTheAverageCountsASpentWeekAsFull() throws {
        let room = try XCTUnwrap(AIHeadroom([
            account("Codex", window("Session", 20), window("Weekly", 70)),
            account("Antigravity", window("Gemini 5-hour", 30), window("Gemini weekly", 80),
                    window("Claude/GPT 5-hour", 0), window("Claude/GPT weekly", 100)),
            account("Grok", window("Weekly", 5)),
        ]))
        XCTAssertEqual(room.average, 50)
    }

    func testAllSpentPointsAtTheFirstBack() throws {
        let room = try XCTUnwrap(AIHeadroom([
            account("Claude", window("Session", 100, resetIn: 1), window("Weekly", 100, resetIn: 30)),
            account("Codex", window("Session", 100, resetIn: 3), window("Weekly", 60, resetIn: 90)),
        ]))
        XCTAssertEqual(room.best.name, "Codex")
        XCTAssertEqual(room.best.backAt, now.addingTimeInterval(3 * 3600))
    }

    func testOnlyAccountsWithAFiveHourLimitCount() {
        XCTAssertNil(AIHeadroom([account("Grok", window("Weekly", 5))]))
        XCTAssertNil(AIHeadroom([]))
    }
}
