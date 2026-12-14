import XCTest
@testable import Poo

/// The rules behind the AI limit notifications: what fires, when, and only once.
final class AIAlertTests: XCTestCase {
    private let t0 = Date(timeIntervalSince1970: 1_800_000_000)
    private let settings = AIAlertSettings()
    private var r1: Date { t0.addingTimeInterval(3 * 86_400) }

    private func window(_ used: Double, reset: Date?, kind: String = "weekly", key: String = "claude/default/weekly") -> AIWindowReading {
        AIWindowReading(key: key, provider: "claude", title: "Claude", label: kind == "weekly" ? "Weekly" : "Session",
                        usedPercent: used, resetAt: reset, period: AIAlertEngine.period(kind: kind, label: ""))
    }

    private func run(_ state: AIAlertState, windows: [AIWindowReading] = [], accounts: [AIAccountReading] = [],
                     credits: [AICreditsReading] = [], settings: AIAlertSettings? = nil, at now: Date) -> (AIAlertState, [AIAlert]) {
        AIAlertEngine.evaluate(state: state, windows: windows, accounts: accounts, credits: credits,
                               settings: settings ?? self.settings, now: now)
    }

    func testFirstSightIsQuietAndThresholdsFireOnce() {
        var (st, a) = run(.init(), windows: [window(80, reset: r1)], at: t0)
        XCTAssertEqual(a, [])
        XCTAssertEqual(st.windows["claude/default/weekly"]?.fired, [50, 75])
        (st, a) = run(st, windows: [window(91, reset: r1)], at: t0.addingTimeInterval(300))
        XCTAssertEqual(a, [.threshold(window(91, reset: r1), percent: 90)])
        (st, a) = run(st, windows: [window(95, reset: r1)], at: t0.addingTimeInterval(600))
        XCTAssertEqual(a, [])
    }

    func testAJumpFiresOnlyTheHighestThreshold() {
        var (st, _) = run(.init(), windows: [window(10, reset: r1)], at: t0)
        let a: [AIAlert]
        (st, a) = run(st, windows: [window(80, reset: r1)], at: t0)
        XCTAssertEqual(a, [.threshold(window(80, reset: r1), percent: 75)])
    }

    func testAResetTellsHowMuchWasUsedAndRearms() {
        let r2 = r1.addingTimeInterval(7 * 86_400)
        var (st, a) = run(.init(), windows: [window(95, reset: r1)], at: t0)
        (st, a) = run(st, windows: [window(2, reset: r2)], at: r1.addingTimeInterval(60))
        XCTAssertEqual(a, [.reset(window(2, reset: r2), previousUsed: 95, early: false)])
        XCTAssertEqual(st.windows["claude/default/weekly"]?.fired, [])
        (st, a) = run(st, windows: [window(55, reset: r2)], at: r1.addingTimeInterval(3600))
        XCTAssertEqual(a, [.threshold(window(55, reset: r2), percent: 50)])
    }

    func testAnEarlyResetIsMarkedEarly() {
        var (st, a) = run(.init(), windows: [window(60, reset: r1)], at: t0)
        (st, a) = run(st, windows: [window(0, reset: r1.addingTimeInterval(5 * 86_400))], at: t0.addingTimeInterval(86_400))
        XCTAssertEqual(a.count, 1)
        guard case .reset(_, 60, true) = a.first else { return XCTFail("expected an early reset, got \(a)") }
    }

    func testASessionResetIsOnlyAnnouncedNearTheLimit() {
        let rs = t0.addingTimeInterval(3600)
        var (st, a) = run(.init(), windows: [window(40, reset: rs, kind: "session", key: "s")], at: t0)
        (st, a) = run(st, windows: [window(0, reset: rs.addingTimeInterval(5 * 3600), kind: "session", key: "s")],
                      at: rs.addingTimeInterval(60))
        XCTAssertEqual(a, [])

        (st, a) = run(.init(), windows: [window(100, reset: rs, kind: "session", key: "s")], at: t0)
        (st, a) = run(st, windows: [window(0, reset: nil, kind: "session", key: "s")], at: rs.addingTimeInterval(60))
        XCTAssertEqual(a.count, 1)
        guard case .reset(_, 100, false) = a.first else { return XCTFail("expected a reset from 100%, got \(a)") }
    }

    func testResetSoonWithQuotaUnusedFiresOncePerWeeklyReset() {
        var (st, a) = run(.init(), windows: [window(20, reset: r1)], at: t0)
        (st, a) = run(st, windows: [window(20, reset: r1)], at: r1.addingTimeInterval(-6 * 3600))
        XCTAssertEqual(a, [.resetSoon(window(20, reset: r1))])
        (st, a) = run(st, windows: [window(21, reset: r1)], at: r1.addingTimeInterval(-3 * 3600))
        XCTAssertEqual(a, [])

        let rs = t0.addingTimeInterval(3600)
        let session = window(20, reset: rs, kind: "session", key: "s")
        (st, a) = run(.init(), windows: [session], at: t0)
        (st, a) = run(st, windows: [session], at: rs.addingTimeInterval(-600))
        XCTAssertEqual(a, [])
    }

    func testSignedOutOnlyAfterTheAccountWorkedAndOnce() {
        let ok = AIAccountReading(key: "codex/default", title: "Codex", error: nil, hasData: true)
        let bad = AIAccountReading(key: "codex/default", title: "Codex", error: "Token expired", hasData: false)
        let never = AIAccountReading(key: "gemini/default", title: "Gemini", error: "Not logged in", hasData: false)
        var (st, a) = run(.init(), accounts: [ok, never], at: t0)
        XCTAssertEqual(a, [])
        (st, a) = run(st, accounts: [bad, never], at: t0)
        XCTAssertEqual(a, [.signedOut(bad)])
        (st, a) = run(st, accounts: [bad], at: t0)
        XCTAssertEqual(a, [])
        (st, a) = run(st, accounts: [ok], at: t0)
        (st, a) = run(st, accounts: [bad], at: t0)
        XCTAssertEqual(a, [.signedOut(bad)])
    }

    func testCreditsWarnAtThreeDaysAndAgainInsideADay() {
        let exp = t0.addingTimeInterval(2.5 * 86_400)
        let c = AICreditsReading(key: "codex", title: "Codex", available: 1, nextExpiresAt: exp)
        var (st, a) = run(.init(), credits: [c], at: t0)
        XCTAssertEqual(a, [.creditsExpiring(c)])
        (st, a) = run(st, credits: [c], at: t0.addingTimeInterval(3600))
        XCTAssertEqual(a, [])
        (st, a) = run(st, credits: [c], at: exp.addingTimeInterval(-3600))
        XCTAssertEqual(a, [.creditsExpiring(c)])
        (st, a) = run(st, credits: [c], at: exp.addingTimeInterval(-60))
        XCTAssertEqual(a, [])
        (st, a) = run(st, credits: [c], at: exp.addingTimeInterval(60))
        XCTAssertTrue(st.creditsWarned.isEmpty)

        (_, a) = run(.init(), credits: [c], at: exp.addingTimeInterval(-3600))
        XCTAssertEqual(a.count, 1)
    }

    func testSwitchedOffAlertsStayQuiet() {
        var off = settings
        off.resets = false
        var (st, a) = run(.init(), windows: [window(60, reset: r1)], settings: off, at: t0)
        (st, a) = run(st, windows: [window(0, reset: r1.addingTimeInterval(7 * 86_400))], settings: off, at: r1.addingTimeInterval(60))
        XCTAssertEqual(a, [])
    }

    func testPeriodsFromCodexBarWindowNames() {
        XCTAssertEqual(AIAlertEngine.period(kind: "antigravity-quota-summary-gemini-5h", label: "Gemini 5-hour"), 5 * 3600)
        XCTAssertEqual(AIAlertEngine.period(kind: "antigravity-quota-summary-3p-weekly", label: "Claude/GPT weekly"), 7 * 86_400)
        XCTAssertEqual(AIAlertEngine.period(kind: "session", label: "Session"), 5 * 3600)
        // Grok's weekly limit comes as kind "session", label "Weekly": the label wins.
        XCTAssertEqual(AIAlertEngine.period(kind: "session", label: "Weekly"), 7 * 86_400)
    }
}
