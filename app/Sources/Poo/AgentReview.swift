import Foundation
import Observation
import SwiftUI

/// `poo advice --json`: a coding agent's read-only verdicts on items Poo can't judge.
struct AgentAdvice: Decodable, Equatable {
    struct Opinion: Decodable, Equatable, Identifiable {
        var id: String
        var path: String
        var bytes: UInt64
        var verdict: String
        var reason: String
    }
    var at: Double?
    var attempted_at: Double?
    var agent: String?
    var opinions: [Opinion]
    var error: String?
}

private struct AdviceFile: Decodable { var advice: AgentAdvice? }

private struct AdviceOutcome: Decodable {
    var status: String
    var agent: String?
    var asked: Int?
    var safe: Int?
    var safe_bytes: UInt64?
    var reason: String?
}

private struct AgentPrefs: Decodable {
    struct Agents: Decodable { var review_when_low: Bool?; var review_with: String? }
    var agents: Agents?
}

/// A second opinion from your coding agent. When free space gets close to the low-disk
/// threshold (and you turned it on), Poo runs `poo advice run --auto`: Claude Code or Codex,
/// headless with read-only tools, looks at check-first and unclassified items and says
/// whether each is safe to clean. The verdicts show beside the items. Nothing is cleaned.
@MainActor
@Observable
final class AgentReview {
    static let shared = AgentReview()

    private(set) var advice: AgentAdvice?
    private(set) var byId: [String: AgentAdvice.Opinion] = [:]
    private(set) var running = false
    var enabled = false
    var agent = ""
    /// Background attempts are spaced out here too; the CLI keeps them to once a day.
    @ObservationIgnored private var lastAuto: Date?

    func load() async {
        if let p = try? await PooCLI.json(AgentPrefs.self, ["config", "show"]) {
            enabled = p.agents?.review_when_low ?? false
            agent = p.agents?.review_with ?? ""
        }
        if let f = try? await PooCLI.json(AdviceFile.self, ["advice"]) { set(f.advice) }
    }

    private func set(_ a: AgentAdvice?) {
        guard a != advice else { return }
        advice = a
        byId = Dictionary((a?.opinions ?? []).map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
    }

    /// The opinion for an item, while it is still the same path.
    func opinion(for item: Item) -> AgentAdvice.Opinion? {
        guard let o = byId[item.id], o.path == item.path else { return nil }
        return o
    }

    func opinion(path: String) -> AgentAdvice.Opinion? {
        advice?.opinions.first { $0.path == path }
    }

    func setEnabled(_ on: Bool, store: Store) async {
        enabled = on
        if let e = await store.writeConfig(["config", "set", "agents.review_when_low", on ? "true" : "false"]) {
            store.error = Store.saveFailure(e)
            await load()
        }
    }

    func setAgent(_ a: String, store: Store) async {
        agent = a
        let args = a.isEmpty ? ["config", "unset", "agents.review_with"] : ["config", "set", "agents.review_with", a]
        if let e = await store.writeConfig(args) {
            store.error = Store.saveFailure(e)
            await load()
        }
    }

    func forget() async {
        _ = try? await PooCLI.run(["advice", "clear"])
        set(nil)
    }

    /// Called by the low-disk guard each minute. Starts a background review when free space
    /// is within 1.5× of the threshold (the guard's, else the menu bar warning, else 10%).
    func consider(free: UInt64, total: UInt64, store: Store) {
        guard enabled, !running, total > 0 else { return }
        if let lastAuto, Date().timeIntervalSince(lastAuto) < 30 * 60 { return }
        let guardBelow = store.schedules.first { $0.id == "guard" && $0.schedule.enabled }?.schedule.when_free_below
        let threshold = guardBelow.flatMap { LowDiskGuard.parseThreshold($0, total: total) }
            ?? store.menubar.threshold(total: total)
            ?? total / 10
        guard Double(free) < Double(threshold) * 1.5 else { return }
        lastAuto = Date()
        Task { await run(auto: true) }
    }

    /// Runs a review. Manual runs ignore the once-a-day and battery limits.
    func run(auto: Bool, store: Store? = nil) async {
        guard !running else { return }
        running = true
        defer { running = false }
        var args = ["advice", "run"]
        if auto { args.append("--auto") }
        if let lang = Bundle.main.preferredLocalizations.first, !lang.hasPrefix("en") { args += ["--lang", lang] }
        do {
            let o = try await PooCLI.json(AdviceOutcome.self, args)
            await load()
            if o.status == "reviewed", let safe = o.safe, safe > 0, auto {
                LowDiskGuard.notify(
                    title: String(localized: "Your agent reviewed \(o.asked ?? safe) unclear items"),
                    body: String(localized: "\(safe) look safe to clean (\(Fmt.bytes(o.safe_bytes ?? 0))). Nothing was cleaned: check them in Poo."))
            } else if o.status == "skipped", !auto, o.reason == "nothing" {
                store?.flash(String(localized: "Nothing unclear to ask about"))
            }
        } catch {
            await load()
            if !auto { store?.error = String(localized: "The agent review failed: \(error.localizedDescription)") }
        }
    }
}

extension AgentAdvice.Opinion {
    var symbol: String {
        switch verdict {
        case "safe": "checkmark.seal.fill"
        case "keep": "lock.fill"
        default: "questionmark.circle"
        }
    }

    var color: Color {
        switch verdict {
        case "safe": .green
        case "keep": .orange
        default: .secondary
        }
    }

    var label: String {
        switch verdict {
        case "safe": String(localized: "Agent: safe to clean")
        case "keep": String(localized: "Agent: keep")
        default: String(localized: "Agent: unsure")
        }
    }
}

/// A small mark beside an item the agent gave a verdict on; the reason is in its tooltip.
struct AgentVerdictMark: View {
    private let item: Item?
    private let path: String?

    init(item: Item) { self.item = item; path = nil }
    init(path: String) { item = nil; self.path = path }

    var body: some View {
        if let o = item.flatMap({ AgentReview.shared.opinion(for: $0) }) ?? path.flatMap({ AgentReview.shared.opinion(path: $0) }) {
            Image(systemName: o.symbol)
                .imageScale(.small)
                .foregroundStyle(o.color)
                .help(o.label + ". " + o.reason)
                .accessibilityLabel(o.label)
        }
    }
}

/// Settings › Agents: turn the background review on, pick the agent, run it, see verdicts.
struct AgentReviewSection: View {
    @Environment(Store.self) private var store
    private var review: AgentReview { .shared }

    var body: some View {
        Section {
            Toggle(isOn: Binding(get: { review.enabled }, set: { on in Task { await review.setEnabled(on, store: store) } })) {
                Text("Ask an agent about unclear items when space runs low")
                Text("Once a day, when free space gets close to the low-disk threshold, a coding agent looks at check-first and unclassified items with read-only tools and says whether each is safe to clean. Poo never cleans because of it. Skipped on battery below 30%.")
            }
            Picker("Agent", selection: Binding(get: { review.agent }, set: { a in Task { await review.setAgent(a, store: store) } })) {
                Text("First installed").tag("")
                Text(verbatim: "Claude Code").tag("claude")
                Text(verbatim: "Codex").tag("codex")
            }
            HStack {
                status
                Spacer()
                if review.running { ProgressView().controlSize(.small) }
                Button(review.running ? "Reviewing…" : "Review Now") {
                    Task { await review.run(auto: false, store: store) }
                }
                .disabled(review.running)
            }
            if let a = review.advice, !a.opinions.isEmpty {
                ForEach(a.opinions.prefix(12)) { o in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Image(systemName: o.symbol).foregroundStyle(o.color).help(o.label)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(verbatim: Fmt.tilde(o.path)).lineLimit(1).truncationMode(.middle)
                            Text(verbatim: o.reason).textStyle(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer()
                        Text(Fmt.bytes(o.bytes)).monospacedDigit().foregroundStyle(.secondary)
                    }
                    .textStyle(.callout)
                }
                Button("Forget Verdicts") { Task { await review.forget() } }
            }
        } header: {
            Text("Second opinion")
        }
        .task { await review.load() }
    }

    @ViewBuilder private var status: some View {
        if let a = review.advice, let e = a.error {
            Text("Last review failed: \(e)").textStyle(.caption).foregroundStyle(.red).lineLimit(2)
        } else if let a = review.advice, let at = a.at {
            let safe = a.opinions.filter { $0.verdict == "safe" }
            Text("Reviewed \(Fmt.ago(Date(timeIntervalSince1970: at))): \(safe.count) safe to clean (\(Fmt.bytes(safe.reduce(0) { $0 + $1.bytes })))")
                .textStyle(.caption).foregroundStyle(.secondary)
        } else {
            Text("No review yet").textStyle(.caption).foregroundStyle(.secondary)
        }
    }
}
