import AppKit
import SwiftUI
import UserNotifications

// AI coding limits, read from CodexBar's CLI (https://github.com/steipete/CodexBar, MIT).
// CodexBar owns the providers and their sign-ins; Poo only reads `codexbar dashboard`,
// `codexbar cost` and `codexbar usage`, shows them in the panel and sends its own alerts.

// MARK: - CodexBar's JSON

/// `codexbar dashboard` (schema 1), only the fields Poo shows.
struct AIDashboard: Decodable {
    var providers: [Provider]

    struct Provider: Decodable {
        var id: String
        var name: String?
        var enabled: Bool?
        var status: Status?
        var identity: Identity?
        var windows: [Window]?
        var display: Display?
        var error: AIError?
        var updatedAt: Date?
        var accounts: [Account]?
    }

    struct Status: Decodable { var level: String?; var label: String? }
    struct Identity: Decodable { var accountEmail: String?; var plan: String? }
    struct Display: Decodable { var accentColor: String?; var sortKey: Int? }

    struct Window: Decodable {
        var kind: String
        var label: String?
        var usedPercent: Double?
        var resetAt: Date?
        var idle: Bool?
    }

    struct Account: Decodable {
        var id: String
        var label: String?
        var active: Bool?
        var identity: Identity?
        var windows: [Window]?
        var error: AIError?
    }
}

/// CodexBar errors are an object with a message, or a plain string on accounts.
struct AIError: Decodable, Equatable {
    var message: String

    init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if let s = try? c.decode(String.self) { message = s; return }
        struct Obj: Decodable { var message: String? }
        message = (try? c.decode(Obj.self))?.message ?? "Error"
    }
}

/// `codexbar cost --format json`: local token history per provider.
struct AICostReport: Decodable {
    var provider: String
    var totals: Totals?
    var daily: [Day]?

    struct Totals: Decodable { var totalTokens: Double?; var totalCost: Double? }
    struct Day: Decodable { var date: String; var totalTokens: Double?; var totalCost: Double? }
}

/// `codexbar usage --format json`: only what the dashboard leaves out (reset credits, and the
/// prepaid balance some providers have, like Grok's).
struct AIUsageReport: Decodable {
    var provider: String
    var resetCredits: ResetCredits?
    var usage: Usage?
    struct ResetCredits: Decodable { var available: Int?; var nextExpiresAt: Date? }
    struct Usage: Decodable { var providerCost: ProviderCost? }
    struct ProviderCost: Decodable { var balance: Double?; var currencyCode: String? }

    /// "$30.48": a money balance only (Codex reports "Credits" with nothing in them).
    var balance: String? {
        guard let c = usage?.providerCost, let b = c.balance, b > 0, let code = c.currencyCode, code.count == 3,
              code == code.uppercased() else { return nil }
        return b.formatted(.currency(code: code))
    }
}

/// `codexbar usage --provider X --all-accounts --format json`: one entry per signed-in account.
/// The dashboard only reports the account CodexBar has active, so this is how every Codex
/// (or Claude token) account gets its own row.
struct AIAccountReport: Decodable {
    var account: String?
    var usage: Usage?
    var rateWindowLabels: [String: String]?
    var resetCredits: AIUsageReport.ResetCredits?
    var error: AIError?

    struct Usage: Decodable {
        var accountEmail: String?
        var loginMethod: String?
        var primary: Window?
        var secondary: Window?
        var tertiary: Window?
    }
    struct Window: Decodable { var usedPercent: Double?; var windowMinutes: Int?; var resetsAt: Date? }

    var name: String? { account ?? usage?.accountEmail }

    var windows: [AIWindowUsage] {
        [("primary", usage?.primary), ("secondary", usage?.secondary), ("tertiary", usage?.tertiary)].compactMap { slot, w in
            guard let w, let used = w.usedPercent else { return nil }
            let minutes = w.windowMinutes ?? 0
            let kind = minutes == 300 ? "session" : minutes == 10_080 ? "weekly" : slot
            let label = rateWindowLabels?[slot] ?? (kind == "session" ? "Session" : kind == "weekly" ? "Weekly" : slot)
            return AIWindowUsage(id: kind, label: label, usedPercent: min(max(used, 0), 100), resetAt: w.resetsAt,
                                 period: minutes > 0 ? TimeInterval(minutes * 60) : AIAlertEngine.period(kind: kind, label: label))
        }
    }
}

// MARK: - What the panel shows

struct AIWindowUsage: Identifiable, Equatable {
    var id: String
    var label: String
    var usedPercent: Double
    var resetAt: Date?
    var period: TimeInterval?

    /// How much a steady pace would have used by now: where the bar "should" be.
    func expectedPercent(now: Date) -> Double? {
        guard let resetAt, let period, period > 0, resetAt > now else { return nil }
        let elapsed = period - resetAt.timeIntervalSince(now)
        return min(max(elapsed / period * 100, 0), 100)
    }

    var isFiveHour: Bool { period == 5 * 3600 }
    var isWeekly: Bool { period == 7 * 86_400 }

    /// At this pace, when the window runs out before its reset; nil when it lasts.
    func runsOut(now: Date) -> Date? {
        guard let resetAt, let period, usedPercent > 0, usedPercent < 100, resetAt > now else { return nil }
        let start = resetAt.addingTimeInterval(-period)
        let elapsed = now.timeIntervalSince(start)
        guard elapsed > 60 else { return nil }
        let left = elapsed * (100 - usedPercent) / usedPercent
        let out = now.addingTimeInterval(left)
        return out < resetAt ? out : nil
    }
}

struct AIAccountUsage: Identifiable, Equatable {
    var id: String
    var provider: String
    var providerName: String
    /// The account's label when the provider lists several.
    var account: String?
    var plan: String?
    var color: Color
    var windows: [AIWindowUsage]
    var error: String?
    /// Status page incident ("warning", "critical").
    var incident: String?
    var tokensToday: Double?
    var tokens30d: Double?
    var cost30d: Double?
    /// What today's tokens would cost at API prices (local logs, the active account only).
    var costToday: Double?
    /// Prepaid balance left, already formatted ("$30.48").
    var balance: String?
    var resetCredits: Int?
    var creditsExpire: Date?

    var title: String { account.map { "\(providerName) · \($0)" } ?? providerName }
    /// The fullest window, for sorting and the summary.
    var peak: Double { windows.map(\.usedPercent).max() ?? 0 }
}

// MARK: - The monitor

/// Polls CodexBar in the background (alerts need it even with the panel closed) and keeps
/// the latest snapshot for the panel.
@MainActor
@Observable
final class AIUsageMonitor {
    static let shared = AIUsageMonitor()

    private(set) var accounts: [AIAccountUsage] = []
    private(set) var updatedAt: Date?
    private(set) var refreshing = false
    /// Why there is nothing to show: CodexBar missing, or its last run failed.
    private(set) var problem: Problem?

    enum Problem: Equatable {
        case notInstalled
        case failed(String)
    }

    static let enabledKey = "aiUsageEnabled"
    private var enabled: Bool { UserDefaults.standard.object(forKey: Self.enabledKey) as? Bool ?? true }

    private var loop: Task<Void, Never>?
    private var lastExtras: Date?
    private var costs: [String: AICostReport] = [:]
    private var credits: [String: AIUsageReport.ResetCredits] = [:]
    private var balances: [String: String] = [:]
    private var dashboard: AIDashboard?
    private var perAccount: [String: [AIAccountReport]] = [:]
    /// Providers whose extra accounts CodexBar only reports through `usage --all-accounts`.
    private static let multiAccountProviders = ["codex", "claude"]

    /// Quotas every 5 minutes; tokens and reset credits, which cost more to read, every 30.
    private static let interval: Duration = .seconds(300)
    private static let extrasInterval: TimeInterval = 1800

    func start() {
        guard loop == nil else { return }
        loop = Task { [weak self] in
            while !Task.isCancelled {
                await self?.refresh()
                try? await Task.sleep(for: Self.interval)
            }
        }
    }

    /// The panel opened: refresh when the numbers are more than a minute old.
    func panelOpened() {
        guard enabled, !refreshing else { return }
        if (updatedAt.map { Date().timeIntervalSince($0) > 60 }) ?? true {
            Task { await refresh() }
        }
    }

    func refresh(force: Bool = false) async {
        guard enabled, !refreshing else { return }
        guard let bin = CodexBarCLI.binary else {
            problem = .notInstalled
            accounts = []
            return
        }
        refreshing = true
        defer { refreshing = false }
        do {
            let data = try await CodexBarCLI.run(bin, ["dashboard", "--no-cost", "--timeout", "90"])
            dashboard = try CodexBarCLI.decoder.decode(AIDashboard.self, from: data)
            problem = nil
        } catch {
            problem = .failed(error.localizedDescription)
        }
        guard let dashboard else { return }
        // The dashboard alone answers in seconds: show it while the rest loads.
        publish(dashboard)
        let enabledIDs = Set(dashboard.providers.filter { $0.enabled ?? true }.map(\.id))
        for id in Self.multiAccountProviders {
            guard enabledIDs.contains(id),
                  let d = try? await CodexBarCLI.run(bin, ["usage", "--provider", id, "--all-accounts", "--format", "json"]),
                  let reports = try? CodexBarCLI.decoder.decode([AIAccountReport].self, from: d)
            else { perAccount[id] = nil; continue }
            let named = reports.filter { $0.name != nil }
            perAccount[id] = named.count > 1 ? named : nil
        }
        publish(dashboard)
        if force || lastExtras.map({ Date().timeIntervalSince($0) > Self.extrasInterval }) ?? true {
            lastExtras = Date()
            if let d = try? await CodexBarCLI.run(bin, ["cost", "--format", "json", "--days", "30"]),
               let reports = try? CodexBarCLI.decoder.decode([AICostReport].self, from: d) {
                costs = Dictionary(reports.map { ($0.provider, $0) }, uniquingKeysWith: { a, _ in a })
            }
            if let d = try? await CodexBarCLI.run(bin, ["usage", "--format", "json"]),
               let reports = try? CodexBarCLI.decoder.decode([AIUsageReport].self, from: d) {
                credits = Dictionary(reports.compactMap { r in r.resetCredits.map { (r.provider, $0) } }, uniquingKeysWith: { a, _ in a })
                balances = Dictionary(reports.compactMap { r in r.balance.map { (r.provider, $0) } }, uniquingKeysWith: { a, _ in a })
            }
            publish(dashboard)
        }
        // Alerts only on the full picture, so an account never looks new for one step.
        AIUsageAlerter.shared.observe(accounts)
    }

    private func publish(_ dashboard: AIDashboard) {
        accounts = Self.accounts(dashboard, costs: costs, credits: credits, balances: balances, perAccount: perAccount)
        updatedAt = Date()
    }

    /// Providers become rows: one per account when CodexBar lists several, else one.
    static func accounts(_ d: AIDashboard, costs: [String: AICostReport], credits: [String: AIUsageReport.ResetCredits],
                         balances: [String: String] = [:], perAccount: [String: [AIAccountReport]] = [:],
                         now: Date = Date()) -> [AIAccountUsage] {
        let today = Self.dayFormatter.string(from: Date())
        var out: [AIAccountUsage] = []
        let providers = d.providers.filter { $0.enabled ?? true }
            .sorted { ($0.display?.sortKey ?? .max, $0.id) < ($1.display?.sortKey ?? .max, $1.id) }
        for p in providers {
            let name = p.name ?? p.id
            let color = p.display?.accentColor.map { Color(hex: $0) } ?? .accentColor
            let incident = p.status?.level.flatMap { $0 == "warning" || $0 == "critical" ? (p.status?.label ?? $0) : nil }
            let cost = costs[p.id]
            let rc = credits[p.id]
            func windows(_ ws: [AIDashboard.Window]?) -> [AIWindowUsage] {
                (ws ?? []).filter { $0.idle != true && $0.usedPercent != nil }.map { w in
                    AIWindowUsage(id: w.kind, label: w.label ?? w.kind, usedPercent: min(max(w.usedPercent ?? 0, 0), 100),
                                  resetAt: w.resetAt, period: AIAlertEngine.period(kind: w.kind, label: w.label ?? ""))
                }
                .map { fresh($0, now: now) }
            }
            let base = AIAccountUsage(
                id: "\(p.id)/default", provider: p.id, providerName: name, account: nil, plan: p.identity?.plan, color: color,
                windows: windows(p.windows), error: p.error?.message, incident: incident,
                tokensToday: cost?.totals == nil ? nil : cost?.daily?.first { $0.date == today }?.totalTokens ?? 0,
                tokens30d: cost?.totals?.totalTokens, cost30d: cost?.totals?.totalCost,
                costToday: cost?.totals == nil ? nil : cost?.daily?.first { $0.date == today }?.totalCost ?? 0,
                balance: balances[p.id],
                resetCredits: rc?.available, creditsExpire: rc?.nextExpiresAt)
            if let reports = perAccount[p.id] {
                let active = p.identity?.accountEmail
                for r in reports {
                    var row = base
                    let name = r.name ?? "?"
                    row.id = "\(p.id)/\(name)"
                    row.account = name
                    row.plan = r.usage?.loginMethod.map { $0.prefix(1).uppercased() + $0.dropFirst() } ?? base.plan
                    row.windows = r.windows.map { fresh($0, now: now) }
                    row.error = r.error?.message
                    row.resetCredits = r.resetCredits?.available
                    row.creditsExpire = r.resetCredits?.nextExpiresAt
                    // Local token history belongs to the account CodexBar has active.
                    if name != active { row.tokensToday = nil; row.tokens30d = nil; row.cost30d = nil; row.costToday = nil }
                    out.append(row)
                }
            } else if let accts = p.accounts, accts.count > 1 {
                for a in accts {
                    var row = base
                    row.id = "\(p.id)/\(a.id)"
                    row.account = a.label ?? a.identity?.accountEmail ?? a.id
                    row.plan = a.identity?.plan ?? base.plan
                    row.windows = windows(a.windows)
                    row.error = a.error?.message
                    // Local token history and credits belong to the machine's active account.
                    if a.active != true {
                        row.tokensToday = nil; row.tokens30d = nil; row.cost30d = nil; row.costToday = nil; row.resetCredits = nil
                    }
                    out.append(row)
                }
            } else {
                out.append(base)
            }
        }
        return out
    }

    /// A window whose reset time has passed has reset, whatever CodexBar last read: it is
    /// empty until the next read says otherwise.
    static func fresh(_ w: AIWindowUsage, now: Date) -> AIWindowUsage {
        guard let r = w.resetAt, r <= now else { return w }
        var w = w
        w.usedPercent = 0
        w.resetAt = nil
        return w
    }

    private static let dayFormatter: DateFormatter = {
        let f = DateFormatter()
        f.calendar = Calendar(identifier: .gregorian)
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyy-MM-dd"
        return f
    }()
}

// MARK: - Alerts

/// Turns snapshots into notifications through `AIAlertEngine`, remembering what it said.
@MainActor
final class AIUsageAlerter {
    static let shared = AIUsageAlerter()
    private static let stateKey = "aiAlertState"

    private var state: AIAlertState = {
        guard let d = UserDefaults.standard.data(forKey: stateKey),
              let s = try? JSONDecoder().decode(AIAlertState.self, from: d) else { return AIAlertState() }
        return s
    }()

    static var settings: AIAlertSettings {
        let d = UserDefaults.standard
        var s = AIAlertSettings()
        s.thresholds = [50, 75, 90].filter { d.object(forKey: "aiAlert\($0)") as? Bool ?? true }
        s.resets = d.object(forKey: "aiAlertResets") as? Bool ?? true
        s.resetSoon = d.object(forKey: "aiAlertResetSoon") as? Bool ?? true
        s.credits = d.object(forKey: "aiAlertCredits") as? Bool ?? true
        s.signedOut = d.object(forKey: "aiAlertSignedOut") as? Bool ?? true
        return s
    }

    func observe(_ accounts: [AIAccountUsage]) {
        let windows = accounts.flatMap { a in
            a.windows.map { w in
                AIWindowReading(key: "\(a.id)/\(w.id)", provider: a.provider, title: a.title, label: w.label,
                                usedPercent: w.usedPercent, resetAt: w.resetAt, period: w.period)
            }
        }
        let readings = accounts.map { AIAccountReading(key: $0.id, title: $0.title, error: $0.error, hasData: !$0.windows.isEmpty) }
        let credits = accounts.compactMap { a in
            a.resetCredits.map { AICreditsReading(key: a.id, title: a.title, available: $0, nextExpiresAt: a.creditsExpire) }
        }
        let (next, alerts) = AIAlertEngine.evaluate(state: state, windows: windows, accounts: readings, credits: credits,
                                                    settings: Self.settings, now: Date())
        state = next
        if let d = try? JSONEncoder().encode(state) { UserDefaults.standard.set(d, forKey: Self.stateKey) }
        for a in alerts { Self.post(a) }
    }

    static func text(_ a: AIAlert, now: Date = Date()) -> (title: String, body: String) {
        func pct(_ v: Double) -> String { "\(Int(v.rounded()))%" }
        switch a {
        case .threshold(let w, let p):
            let used = String(localized: "\(pct(w.usedPercent)) used.")
            return (String(localized: "\(w.title): \(pct(Double(p))) of \(w.label) used"),
                    w.resetAt.map { used + " " + String(localized: "Resets \(Fmt.ago($0)).") } ?? used)
        case .reset(let w, let prev, let early):
            return early
                ? (String(localized: "\(w.title): \(w.label) reset early"),
                   String(localized: "The limit was reset ahead of schedule. You were at \(pct(prev)) before it."))
                : (String(localized: "\(w.title): \(w.label) reset"),
                   String(localized: "You were at \(pct(prev)) before the reset."))
        case .resetSoon(let w):
            return (String(localized: "\(w.title): \(w.label) resets \(Fmt.ago(w.resetAt ?? now))"),
                    String(localized: "\(pct(w.remainingPercent)) is still unused and goes with the reset."))
        case .creditsExpiring(let c):
            return (String(localized: "\(c.title): reset credits expire \(Fmt.ago(c.nextExpiresAt ?? now))"),
                    String(localized: "\(c.available) reset credits available. Use them before they expire."))
        case .signedOut(let acc):
            return (String(localized: "\(acc.title) stopped reporting usage"),
                    acc.error ?? String(localized: "Sign in again in CodexBar."))
        }
    }

    private static func post(_ a: AIAlert) {
        guard Bundle.main.bundleIdentifier != nil else { return }
        let (title, body) = text(a)
        let id = a.id
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { granted, _ in
            guard granted else { return }
            let content = UNMutableNotificationContent()
            content.title = title
            content.body = body
            content.threadIdentifier = "ai-usage"
            UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
        }
    }
}

// MARK: - CodexBar's CLI

enum CodexBarCLI {
    static var binary: URL? {
        [
            ProcessInfo.processInfo.environment["CODEXBAR_BIN"],
            "/opt/homebrew/bin/codexbar",
            "/usr/local/bin/codexbar",
            "\(NSHomeDirectory())/.local/bin/codexbar",
            "/Applications/CodexBar.app/Contents/Helpers/CodexBarCLI",
        ]
        .compactMap { $0 }
        .map { URL(fileURLWithPath: $0) }
        .first { FileManager.default.isExecutableFile(atPath: $0.path) }
    }

    static var appURL: URL? {
        NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.steipete.codexbar")
            ?? (FileManager.default.fileExists(atPath: "/Applications/CodexBar.app") ? URL(fileURLWithPath: "/Applications/CodexBar.app") : nil)
    }

    static let decoder: JSONDecoder = {
        let d = JSONDecoder()
        let plain = ISO8601DateFormatter()
        let frac = ISO8601DateFormatter()
        frac.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        d.dateDecodingStrategy = .custom { dec in
            let s = try dec.singleValueContainer().decode(String.self)
            if let t = plain.date(from: s) ?? frac.date(from: s) { return t }
            throw DecodingError.dataCorruptedError(in: try dec.singleValueContainer(), debugDescription: "date \(s)")
        }
        return d
    }()

    struct Failure: LocalizedError {
        var message: String
        var errorDescription: String? { message }
    }

    /// Runs codexbar with the PATH a terminal has: it starts provider CLIs (claude, codex, agy).
    static func run(_ bin: URL, _ args: [String], timeout: TimeInterval = 150) async throws -> Data {
        try await withCheckedThrowingContinuation { cont in
            let p = Process()
            p.executableURL = bin
            p.arguments = args
            var env = ProcessInfo.processInfo.environment
            let home = NSHomeDirectory()
            let extra = ["\(home)/.local/bin", "/opt/homebrew/bin", "/usr/local/bin", "\(home)/.cargo/bin",
                         "\(home)/.bun/bin", "\(home)/.npm-global/bin", "\(home)/.volta/bin"]
            env["PATH"] = (extra + (env["PATH"] ?? "/usr/bin:/bin:/usr/sbin:/sbin").split(separator: ":").map(String.init))
                .reduce(into: [String]()) { if !$0.contains($1) { $0.append($1) } }
                .joined(separator: ":")
            p.environment = env
            let out = Pipe(), err = Pipe()
            p.standardOutput = out
            p.standardError = err
            p.standardInput = FileHandle.nullDevice
            let stdout = DataBox(), stderr = DataBox()
            out.fileHandleForReading.readabilityHandler = { stdout.append($0.availableData) }
            err.fileHandleForReading.readabilityHandler = { stderr.append($0.availableData) }
            let killer = DispatchWorkItem { if p.isRunning { p.terminate() } }
            p.terminationHandler = { proc in
                killer.cancel()
                out.fileHandleForReading.readabilityHandler = nil
                err.fileHandleForReading.readabilityHandler = nil
                stdout.append(out.fileHandleForReading.readDataToEndOfFile())
                stderr.append(err.fileHandleForReading.readDataToEndOfFile())
                // Usage commands exit non-zero when one provider fails but still print every row.
                if !stdout.data.isEmpty || proc.terminationStatus == 0 {
                    cont.resume(returning: stdout.data)
                } else {
                    let msg = String(decoding: stderr.data, as: UTF8.self)
                        .split(separator: "\n").last.map(String.init) ?? "codexbar exited with status \(proc.terminationStatus)"
                    cont.resume(throwing: Failure(message: msg))
                }
            }
            do {
                try p.run()
                DispatchQueue.global().asyncAfter(deadline: .now() + timeout, execute: killer)
            } catch { cont.resume(throwing: error) }
        }
    }
}
