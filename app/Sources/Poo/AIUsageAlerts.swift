import Foundation

/// One rate window of one account, as the alert engine sees it.
struct AIWindowReading: Equatable, Sendable {
    /// provider/account/kind, stable across refreshes.
    var key: String
    var provider: String
    /// "Claude", or "Claude · work@example.com" when the provider has several accounts.
    var title: String
    /// "Session", "Weekly", "Gemini 5-hour".
    var label: String
    var usedPercent: Double
    var resetAt: Date?
    /// How long the window is, when it can be told from its kind (5 h, 7 d...).
    var period: TimeInterval?

    var remainingPercent: Double { max(0, 100 - usedPercent) }
    /// Weekly, monthly and daily windows: worth a heads-up before they reset unused.
    var isLong: Bool { (period ?? 0) >= 86_400 }
}

/// An account that answered before and now fails (signed out, token expired), or answers again.
struct AIAccountReading: Equatable, Sendable {
    var key: String
    var title: String
    /// The latest error, nil when it returned usage.
    var error: String?
    /// It returned at least one window this time.
    var hasData: Bool
}

/// Reset credits a provider hands out (Codex), with the next expiry.
struct AICreditsReading: Equatable, Sendable {
    var key: String
    var title: String
    var available: Int
    var nextExpiresAt: Date?
}

struct AIAlertSettings: Equatable, Sendable {
    /// Used-percent thresholds, each announced once per window cycle.
    var thresholds: [Int] = [50, 75, 90]
    /// A long window resets within this much time with at least `soonMinUnused` percent unused.
    var soonLead: TimeInterval = 12 * 3600
    var soonMinUnused: Double = 30
    var resetSoon = true
    var resets = true
    var credits = true
    var signedOut = true
    /// Reset credits: warn this long before they expire, and once more inside a day.
    var creditsLead: TimeInterval = 3 * 86_400
}

enum AIAlert: Equatable, Sendable {
    case threshold(AIWindowReading, percent: Int)
    /// The window started over. `early` when it happened well before its announced reset:
    /// a reset the provider applied to everyone, not the scheduled one.
    case reset(AIWindowReading, previousUsed: Double, early: Bool)
    case resetSoon(AIWindowReading)
    case creditsExpiring(AICreditsReading)
    case signedOut(AIAccountReading)

    /// Stable id, so a notification replaces an older one about the same thing.
    var id: String {
        switch self {
        case .threshold(let w, let p): return "ai.threshold.\(w.key).\(p)"
        case .reset(let w, _, _): return "ai.reset.\(w.key)"
        case .resetSoon(let w): return "ai.soon.\(w.key)"
        case .creditsExpiring(let c): return "ai.credits.\(c.key)"
        case .signedOut(let a): return "ai.auth.\(a.key)"
        }
    }
}

/// What the engine remembers between refreshes; saved so a relaunch doesn't repeat alerts.
struct AIAlertState: Codable, Equatable, Sendable {
    struct Window: Codable, Equatable, Sendable {
        var used: Double
        var resetAt: Date?
        /// Thresholds already announced in this cycle.
        var fired: [Int] = []
        /// The reset a "resets soon with quota unused" alert was sent for.
        var soonFor: Date?
    }

    var windows: [String: Window] = [:]
    /// Accounts that have returned usage at least once: only those can be "signed out".
    var healthy: Set<String> = []
    /// Accounts whose failure was announced; cleared when they answer again.
    var failing: Set<String> = []
    /// Credit expiries already announced, with the lead (in hours) they were announced at.
    var creditsWarned: [String: [Int]] = [:]
}

enum AIAlertEngine {
    /// A reset counts when the announced reset moved later by more than this.
    static let boundaryTolerance: TimeInterval = 10 * 60
    /// Without reset times, a drop this large means the window started over.
    static let dropForReset: Double = 15
    /// A reset this long before the announced one was not the scheduled reset.
    static let earlyMargin: TimeInterval = 15 * 60

    static func evaluate(state old: AIAlertState, windows: [AIWindowReading], accounts: [AIAccountReading],
                         credits: [AICreditsReading], settings: AIAlertSettings, now: Date) -> (AIAlertState, [AIAlert]) {
        var state = old
        var alerts: [AIAlert] = []
        let thresholds = settings.thresholds.filter { $0 > 0 && $0 <= 100 }.sorted()

        for w in windows {
            guard let prev = old.windows[w.key] else {
                // First sight: what is already crossed counts as announced, so a first launch is quiet.
                state.windows[w.key] = .init(used: w.usedPercent, resetAt: w.resetAt,
                                             fired: thresholds.filter { Double($0) <= w.usedPercent })
                continue
            }
            var mem = prev
            if isReset(prev: prev, now: w) {
                let early = prev.resetAt.map { now < $0.addingTimeInterval(-earlyMargin) } ?? false
                if settings.resets, shouldAnnounceReset(previousUsed: prev.used, window: w, early: early) {
                    alerts.append(.reset(w, previousUsed: prev.used, early: early))
                }
                mem.fired = []
                mem.soonFor = nil
            }
            mem.used = w.usedPercent
            mem.resetAt = w.resetAt
            if let top = thresholds.last(where: { Double($0) <= w.usedPercent && !mem.fired.contains($0) }) {
                alerts.append(.threshold(w, percent: top))
                mem.fired = Array(Set(mem.fired + thresholds.filter { $0 <= top })).sorted()
            }
            if settings.resetSoon, w.isLong, let r = w.resetAt, mem.soonFor != r,
               r > now, r.timeIntervalSince(now) <= settings.soonLead, w.remainingPercent >= settings.soonMinUnused {
                alerts.append(.resetSoon(w))
                mem.soonFor = r
            }
            state.windows[w.key] = mem
        }

        for a in accounts {
            if a.error == nil, a.hasData {
                state.healthy.insert(a.key)
                state.failing.remove(a.key)
            } else if a.error != nil, old.healthy.contains(a.key), !old.failing.contains(a.key) {
                state.failing.insert(a.key)
                if settings.signedOut { alerts.append(.signedOut(a)) }
            }
        }

        for c in credits {
            guard c.available > 0, let exp = c.nextExpiresAt, exp > now else { continue }
            let left = exp.timeIntervalSince(now)
            let id = "\(c.key)@\(Int(exp.timeIntervalSince1970))"
            let done = state.creditsWarned[id] ?? []
            let stage = left <= 86_400 ? 24 : left <= settings.creditsLead ? Int(settings.creditsLead / 3600) : nil
            if let stage, !done.contains(stage), !(stage != 24 && done.contains(24)) {
                if settings.credits { alerts.append(.creditsExpiring(c)) }
                state.creditsWarned[id] = done + [stage]
            }
        }
        // Forget expiries that have passed.
        state.creditsWarned = state.creditsWarned.filter { k, _ in
            Double(k.split(separator: "@").last ?? "").map { Date(timeIntervalSince1970: $0) > now } ?? false
        }
        return (state, alerts)
    }

    /// The window started over: its announced reset moved on, or (without one) usage fell sharply.
    static func isReset(prev: AIAlertState.Window, now w: AIWindowReading) -> Bool {
        if let a = prev.resetAt, let b = w.resetAt {
            return b.timeIntervalSince(a) > boundaryTolerance && w.usedPercent < prev.used
        }
        // An idle window often drops its reset time once it starts over.
        return prev.used - w.usedPercent >= dropForReset
    }

    /// Every early reset worth a word; scheduled ones for long windows, or when you were near the limit.
    static func shouldAnnounceReset(previousUsed: Double, window: AIWindowReading, early: Bool) -> Bool {
        if early { return previousUsed >= 1 }
        return window.isLong ? previousUsed >= 5 : previousUsed >= 90
    }

    /// The window length a kind or label names.
    /// The label wins over the kind: CodexBar reports Grok's weekly limit as kind "session",
    /// label "Weekly".
    static func period(kind: String, label: String) -> TimeInterval? {
        period(label) ?? period(kind)
    }

    private static func period(_ text: String) -> TimeInterval? {
        let s = text.lowercased()
        if s.contains("session") || s.contains("5h") || s.contains("5-hour") || s.contains("five") { return 5 * 3600 }
        if s.contains("week") { return 7 * 86_400 }
        if s.contains("month") { return 30 * 86_400 }
        if s.contains("daily") || s.contains("day") { return 86_400 }
        if s.contains("hour") { return 3600 }
        return nil
    }
}
