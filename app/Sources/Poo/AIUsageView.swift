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
        return HStack(spacing: 6) {
            Text("AI Limits").textStyle(.subheadline, weight: .semibold)
            if monitor.refreshing { ProgressView().controlSize(.mini) }
            Spacer()
            if month > 0 {
                Text("\(Self.compact(today)) tokens today")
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
                Spacer(minLength: 0)
            }
            if let e = account.error, account.windows.isEmpty {
                Text(verbatim: e).textStyle(.caption).foregroundStyle(.orange).lineLimit(2).help(e)
                    .padding(.leading, 14)
            } else {
                LazyVGrid(columns: cols, alignment: .leading, spacing: 5) {
                    ForEach(account.windows) { AIWindowBar(window: $0) }
                }
                .padding(.leading, 14)
            }
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 3)
        .modifier(HoverRow())
        .contextMenu {
            Button("Open CodexBar") { AIUsageSection.openCodexBar() }
        }
    }

    /// Plan or account, then reset credits when there are any.
    private var subtitle: String {
        var parts = [account.plan, account.account].compactMap { $0 }.filter { !$0.isEmpty }
        if let n = account.resetCredits, n > 0 { parts.append(String(localized: "\(n) reset credits")) }
        return parts.joined(separator: " · ")
    }
}

/// "Session 91%" over a thin bar that warms near the limit; reset and pace in the tooltip.
struct AIWindowBar: View {
    var window: AIWindowUsage

    var body: some View {
        let f = window.usedPercent / 100
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 4) {
                Text(verbatim: shortLabel).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 2)
                Text(verbatim: "\(Int(window.usedPercent.rounded()))%")
                    .monospacedDigit()
                    .lineLimit(1)
                    .fixedSize()
                    .foregroundStyle(f >= 0.9 ? Color.red : f >= 0.75 ? Color.orange : Color.primary)
            }
            .textStyle(.caption)
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.secondary.opacity(0.16))
                    Capsule().fill(f >= 0.9 ? Color.red : f >= 0.75 ? Color.orange : Color.accentColor)
                        .frame(width: max(2, g.size.width * f))
                }
            }
            .frame(height: 4)
        }
        .help(help)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(window.label)
        .accessibilityValue(help)
    }

    /// Session and weekly windows by their length; anything else by CodexBar's label.
    private var shortLabel: String {
        switch window.id {
        case "session": return String(localized: "Session")
        case "weekly": return String(localized: "Week")
        default:
            return window.label
                .replacingOccurrences(of: " 5-hour", with: " 5h")
                .replacingOccurrences(of: " weekly", with: " 7d")
        }
    }

    private var help: String {
        let now = Date()
        let used = "\(Int(window.usedPercent.rounded()))%"
        var lines = [String(localized: "\(window.label): \(used) used")]
        if let r = window.resetAt {
            lines.append(String(localized: "Resets \(Fmt.ago(r)), \(r.formatted(date: .abbreviated, time: .shortened))"))
        }
        if let out = window.runsOut(now: now) {
            lines.append(String(localized: "At this pace it runs out \(Fmt.ago(out))"))
        }
        return lines.joined(separator: "\n")
    }
}
