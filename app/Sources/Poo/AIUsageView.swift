import SwiftUI

/// The panel's AI limits: one row per account, a small bar per rate window, today's tokens.
struct AIUsageSection: View {
    var monitor: AIUsageMonitor

    var body: some View {
        let live = monitor.accounts.filter { !$0.windows.isEmpty || $0.error == nil }
        let offline = monitor.accounts.filter { $0.windows.isEmpty && $0.error != nil }
        VStack(alignment: .leading, spacing: 6) {
            header(live)
            switch monitor.problem {
            case .notInstalled?:
                notInstalled
            case .failed(let m)? where monitor.accounts.isEmpty:
                Label(m, systemImage: "exclamationmark.triangle")
                    .textStyle(.caption).foregroundStyle(.secondary).lineLimit(2)
                    .padding(.horizontal, 9)
            default:
                if monitor.accounts.isEmpty {
                    Text(monitor.refreshing ? "Measuring…" : "No providers enabled in CodexBar")
                        .textStyle(.caption).foregroundStyle(.secondary)
                        .padding(.horizontal, 9)
                }
                ForEach(live) { AIAccountRow(account: $0) }
                if !offline.isEmpty { offlineLine(offline) }
            }
        }
    }

    private func header(_ live: [AIAccountUsage]) -> some View {
        let today = live.compactMap(\.tokensToday).reduce(0, +)
        let month = live.compactMap(\.tokens30d).reduce(0, +)
        let cost = live.compactMap(\.cost30d).reduce(0, +)
        let costToday = live.compactMap(\.costToday).reduce(0, +)
        return HStack(spacing: 6) {
            Text("AI Limits").textStyle(.subheadline, weight: .semibold)
            if monitor.refreshing { ProgressView().controlSize(.mini) }
            Spacer()
            if month > 0 {
                Text(costToday >= 0.5
                     ? "\(Self.compact(today)) tokens · \(Self.usd(costToday)) today"
                     : "\(Self.compact(today)) tokens today")
                    .textStyle(.caption)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
                    .help(String(localized: "Last 30 days: \(Self.compact(month)) tokens, about \(cost.formatted(.currency(code: "USD").precision(.fractionLength(0)))) at API prices. From local Claude, Codex and Antigravity logs."))
            }
        }
        .padding(.horizontal, 9)
    }

    private var notInstalled: some View {
        HStack {
            Text("Install CodexBar to see your AI limits here.")
                .textStyle(.caption).foregroundStyle(.secondary)
            Spacer()
            Button("Get CodexBar") { NSWorkspace.shared.open(URL(string: "https://codexbar.app")!) }
                .buttonStyle(.link).textStyle(.caption)
        }
        .padding(.horizontal, 9)
    }

    private func offlineLine(_ rows: [AIAccountUsage]) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "bolt.horizontal.circle").foregroundStyle(.tertiary)
            Text("Not connected: \(rows.map(\.title).joined(separator: ", "))")
                .lineLimit(1).truncationMode(.tail)
            Spacer(minLength: 4)
            Button("Connect…") { AIUsageSection.openCodexBar() }
                .buttonStyle(.link)
        }
        .textStyle(.caption)
        .foregroundStyle(.secondary)
        .help(rows.map { "\($0.title): \($0.error ?? "")" }.joined(separator: "\n"))
        .padding(.horizontal, 9)
    }

    /// CodexBar keeps the sign-ins: its Settings › Providers connects accounts.
    static func openCodexBar() {
        if let url = CodexBarCLI.appURL {
            NSWorkspace.shared.openApplication(at: url, configuration: .init())
        } else {
            NSWorkspace.shared.open(URL(string: "https://codexbar.app")!)
        }
    }

    /// "$21", "$604": API-price estimates, whole dollars.
    static func usd(_ v: Double) -> String {
        v.formatted(.currency(code: "USD").precision(.fractionLength(0)))
    }

    /// "3h 20m", "6d 13h": time left at a glance.
    static func countdown(to date: Date, now: Date = Date(), units count: Int = 2) -> String {
        let s = max(date.timeIntervalSince(now), 60)
        let units: Set<Duration.UnitsFormatStyle.Unit> = s >= 86_400 ? [.days, .hours] : s >= 3600 ? [.hours, .minutes] : [.minutes]
        return Duration.seconds(s).formatted(.units(allowed: units, width: .narrow, maximumUnitCount: count))
    }

    /// 4.8M, 1.6B: token counts at a glance.
    static func compact(_ n: Double) -> String {
        n.formatted(.number.notation(.compactName).precision(.significantDigits(2)))
    }
}

struct AIAccountRow: View {
    var account: AIAccountUsage

    var body: some View {
        let cols = [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)]
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Circle().fill(account.color).frame(width: 8, height: 8)
                Text(verbatim: account.providerName).lineLimit(1).layoutPriority(1)
                if let i = account.incident {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                        .imageScale(.small).help(i)
                }
                Text(verbatim: subtitle).textStyle(.caption).foregroundStyle(.secondary).lineLimit(1)
                    .truncationMode(.middle).help(subtitle)
                Spacer(minLength: 4)
                if let c = account.costToday, c >= 0.5 {
                    Text(verbatim: AIUsageSection.usd(c))
                        .textStyle(.caption).monospacedDigit().foregroundStyle(.secondary)
                        .fixedSize()
                        .help(costHelp(c))
                }
            }
            if let e = account.error, account.windows.isEmpty {
                Text(verbatim: e).textStyle(.caption).foregroundStyle(.orange).lineLimit(2).help(e)
                    .padding(.leading, 14)
            } else {
                LazyVGrid(columns: cols, alignment: .leading, spacing: 4) {
                    ForEach(account.windows) { AIWindowBar(window: $0) }
                }
                .padding(.leading, 14)
            }
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 2)
        .modifier(HoverRow())
        .contextMenu {
            Button("Open CodexBar") { AIUsageSection.openCodexBar() }
        }
    }

    /// Plan or account, then reset credits and balance when there are any.
    private var subtitle: String {
        var parts = [account.plan, account.account].compactMap { $0 }.filter { !$0.isEmpty }
        if let n = account.resetCredits, n > 0 { parts.append(String(localized: "\(n) reset credits")) }
        if let b = account.balance { parts.append(String(localized: "\(b) balance")) }
        return parts.joined(separator: " · ")
    }

    private func costHelp(_ today: Double) -> String {
        var s = String(localized: "Today's tokens would cost about \(AIUsageSection.usd(today)) at API prices.")
        if let m = account.cost30d, let t = account.tokens30d {
            s += "\n" + String(localized: "Last 30 days: \(AIUsageSection.compact(t)) tokens, about \(AIUsageSection.usd(m)).")
        }
        return s
    }
}

/// "Session · 3h 20m   91%" over a thin bar that warms near the limit. A tick on the bar marks
/// where a steady pace would be by now; it turns orange when this pace runs out before the reset.
struct AIWindowBar: View {
    var window: AIWindowUsage

    var body: some View {
        let now = Date()
        let f = window.usedPercent / 100
        let expected = window.expectedPercent(now: now)
        let runsOut = window.runsOut(now: now)
        VStack(alignment: .leading, spacing: 2) {
            // A long name ("Claude/GPT 7d") keeps its end, which tells the two windows apart: the
            // countdown drops to one unit first. The tooltip has both in full.
            ViewThatFits(in: .horizontal) {
                title(now: now, late: runsOut != nil || f >= 1, units: 2)
                title(now: now, late: runsOut != nil || f >= 1, units: 1)
            }
            .textStyle(.caption)
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.secondary.opacity(0.16)).frame(height: 4)
                    Capsule().fill(f >= 0.9 ? Color.red : f >= 0.75 ? Color.orange : Color.accentColor)
                        .frame(width: max(2, g.size.width * f), height: 4)
                    if let e = expected, f < 1 {
                        Capsule()
                            .fill(runsOut != nil ? Color.orange : Color.primary.opacity(0.55))
                            .frame(width: 2, height: 6)
                            .offset(x: min(max(g.size.width * e / 100 - 1, 0), g.size.width - 2))
                    }
                }
            }
            .frame(height: 6)
        }
        .help(help(now: now, expected: expected, runsOut: runsOut))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(window.label)
        .accessibilityValue(help(now: now, expected: expected, runsOut: runsOut))
    }

    private func title(now: Date, late: Bool, units: Int) -> some View {
        let f = window.usedPercent / 100
        return HStack(spacing: 4) {
            Text(verbatim: shortLabel).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
            if let r = window.resetAt {
                Text(verbatim: AIUsageSection.countdown(to: r, now: now, units: units))
                    .foregroundStyle(late ? AnyShapeStyle(Color.orange) : AnyShapeStyle(.tertiary))
                    .monospacedDigit()
                    .lineLimit(1)
                    .fixedSize()
            }
            Spacer(minLength: 2)
            Text(verbatim: "\(Int(window.usedPercent.rounded()))%")
                .monospacedDigit()
                .lineLimit(1)
                .fixedSize()
                .foregroundStyle(f >= 0.9 ? Color.red : f >= 0.75 ? Color.orange : Color.primary)
        }
    }

    /// Session and weekly windows by name; anything else by CodexBar's label, shortened.
    private var shortLabel: String {
        switch window.label.lowercased() {
        case "session": return String(localized: "Session")
        case "weekly", "week": return String(localized: "Week")
        default:
            return window.label
                .replacingOccurrences(of: " 5-hour", with: " 5h")
                .replacingOccurrences(of: " weekly", with: " 7d")
        }
    }

    private func help(now: Date, expected: Double?, runsOut: Date?) -> String {
        let used = "\(Int(window.usedPercent.rounded()))%"
        var lines = [String(localized: "\(window.label): \(used) used")]
        if let r = window.resetAt {
            lines.append(String(localized: "Resets \(Fmt.ago(r)), \(r.formatted(date: .abbreviated, time: .shortened))"))
        }
        if let e = expected, window.usedPercent < 100 {
            let delta = Int((window.usedPercent - e).rounded())
            let points = "\(abs(delta))%"
            if delta >= 3 {
                lines.append(String(localized: "\(points) ahead of a steady pace"))
            } else if delta <= -3 {
                lines.append(String(localized: "\(points) behind a steady pace, with room to spare"))
            } else {
                lines.append(String(localized: "On a steady pace"))
            }
        }
        if let out = runsOut {
            lines.append(String(localized: "At this pace it runs out \(Fmt.ago(out))"))
        }
        return lines.joined(separator: "\n")
    }
}

/// The 5-hour AI limits together, for the ring next to memory and CPU, and which account to keep
/// working with, for its tooltip: the one whose tightest limit, 5 hours or week, has the most
/// room. With everything spent, the one that comes back first.
struct AIHeadroom {
    /// A 5-hour limit and the weekly limits that apply to the same models.
    struct Limit {
        var account: AIAccountUsage
        var fiveHour: AIWindowUsage
        var weeks: [AIWindowUsage]
        /// The models it covers, when the account has one limit per group ("Gemini").
        var pool: String

        var week: Double? { weeks.map(\.usedPercent).max() }
        var used: Double { max(fiveHour.usedPercent, week ?? 0) }
        var spent: Bool { used >= 100 }
        /// How much of the 5 hours can't be used now: all of it once the week is spent, though
        /// the 5-hour limit itself then reads 0%.
        var taken: Double { spent ? 100 : fiveHour.usedPercent }
        /// When every spent window has reset; nil when nothing is spent or CodexBar has no date.
        var backAt: Date? {
            let out = ([fiveHour] + weeks).filter { $0.usedPercent >= 100 }.map(\.resetAt)
            return out.contains(nil) ? nil : out.compactMap { $0 }.max()
        }
        var name: String { pool.isEmpty ? account.title : "\(account.title) · \(pool)" }
    }

    /// Most room first.
    var limits: [Limit]
    var best: Limit { limits[0] }
    var average: Double { limits.map(\.taken).reduce(0, +) / Double(limits.count) }

    init?(_ accounts: [AIAccountUsage]) {
        limits = accounts.flatMap { a in
            a.windows.filter(\.isFiveHour).map { five in
                let pool = Self.pool(five)
                let weeks = a.windows.filter { $0.isWeekly && ["", pool].contains(Self.pool($0)) }
                return Limit(account: a, fiveHour: five, weeks: weeks, pool: pool)
            }
        }
        guard !limits.isEmpty else { return nil }
        limits.sort { a, b in
            if a.spent, b.spent { return (a.backAt ?? .distantFuture) < (b.backAt ?? .distantFuture) }
            return (a.used, a.fiveHour.usedPercent) < (b.used, b.fiveHour.usedPercent)
        }
    }

    /// "Claude/GPT weekly" is the Claude/GPT group; "Session" and "Weekly" cover the whole account.
    private static func pool(_ w: AIWindowUsage) -> String {
        for suffix in [" 5-hour", " weekly"] where w.label.lowercased().hasSuffix(suffix) {
            return String(w.label.dropLast(suffix.count))
        }
        return ""
    }

    func help(now: Date = Date()) -> String {
        var lines = [String(localized: "Average use of your 5-hour AI limits. One whose week is used up counts as 100%.")]
        if !best.spent {
            lines.append(String(localized: "Most room left: \(best.name)"))
        } else if let back = best.backAt {
            lines.append(String(localized: "All these AI limits are used up. First back: \(best.name), in \(AIUsageSection.countdown(to: back, now: now))"))
        } else {
            lines.append(String(localized: "All these AI limits are used up."))
        }
        for l in limits {
            let five = Self.percent(l.fiveHour.usedPercent)
            let reset = l.fiveHour.resetAt.map { AIUsageSection.countdown(to: $0, now: now) }
            switch (l.week.map(Self.percent), reset) {
            case (let week?, let reset?):
                lines.append(String(localized: "\(l.name): 5 hours \(five), resets in \(reset); week \(week)"))
            case (let week?, nil): lines.append(String(localized: "\(l.name): 5 hours \(five); week \(week)"))
            case (nil, let reset?): lines.append(String(localized: "\(l.name): \(five), resets in \(reset)"))
            case (nil, nil): lines.append(String(localized: "\(l.name): \(five)"))
            }
        }
        return lines.joined(separator: "\n")
    }

    private static func percent(_ p: Double) -> String { "\(Int(p.rounded()))%" }
}
