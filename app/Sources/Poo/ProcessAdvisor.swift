import AppKit
import SwiftUI

/// `poo procs --json`: processes worth closing.
struct ProcSuggestion: Decodable, Identifiable, Equatable {
    var pid: Int32
    var started: UInt64
    var name: String
    var tool: String
    var label: String
    var kind: String
    var app: String?
    var cwd: String?
    var age_secs: UInt64
    var cpu: Double
    var cpu_avg: Double
    var memory: UInt64

    var id: String { "\(pid)-\(started)" }
}

private struct ProcList: Decodable { var suggestions: [ProcSuggestion] }

/// What the panel suggests closing: the CLI's idle daemons, idle dev servers and runaway loops,
/// plus the app using the most memory when macOS runs short of it. Asks only while the panel
/// is open, about once a minute (the CLI measures for a second).
@MainActor
@Observable
final class ProcessAdvisor {
    static let shared = ProcessAdvisor()

    private(set) var suggestions: [ProcSuggestion] = []
    /// macOS's memory pressure: 1 normal, 2 warning, 4 critical.
    private(set) var pressure = 1
    private var loop: Task<Void, Never>?
    private var lastRun: Date?

    func start() {
        guard loop == nil else { return }
        loop = Task { [weak self] in
            while !Task.isCancelled {
                if let self, self.lastRun.map({ Date().timeIntervalSince($0) > 30 }) ?? true {
                    await self.refresh()
                }
                try? await Task.sleep(for: .seconds(60))
            }
        }
    }

    func stop() {
        loop?.cancel()
        loop = nil
    }

    func refresh() async {
        lastRun = Date()
        pressure = Self.memoryPressure()
        // `--preview-menu-suggestions`: sample rows for screenshots (quitting them does nothing).
        if CommandLine.arguments.contains("--preview-menu-suggestions") {
            suggestions = Self.samples
            return
        }
        if let list = try? await PooCLI.json(ProcList.self, ["procs"]) {
            suggestions = list.suggestions
        }
    }

    /// Quits politely: an app through macOS (it may ask to save), anything else through the CLI,
    /// which checks it is still the same process first.
    func quit(_ s: ProcSuggestion) async {
        guard s.pid > 0 else { suggestions.removeAll { $0.id == s.id }; return }
        if let app = s.app, let running = Self.running(app) {
            running.terminate()
        } else {
            _ = try? await PooCLI.run(["procs", "quit", String(s.pid), "--started", String(s.started)])
        }
        suggestions.removeAll { $0.id == s.id }
        try? await Task.sleep(for: .seconds(2))
        await refresh()
    }

    private static let samples = [
        ProcSuggestion(pid: -1, started: 0, name: "java", tool: "gradle", label: "Gradle", kind: "daemon", app: nil,
                       cwd: "~/dev/android-app", age_secs: 5 * 3600, cpu: 0, cpu_avg: 0.4, memory: 1_400_000_000),
        ProcSuggestion(pid: -2, started: 0, name: "node", tool: "vite", label: "Vite", kind: "server", app: nil,
                       cwd: "~/dev/site", age_secs: 26 * 3600, cpu: 0.1, cpu_avg: 0.3, memory: 210_000_000),
        ProcSuggestion(pid: -3, started: 0, name: "node", tool: "node", label: "node", kind: "runaway", app: nil,
                       cwd: "~/dev/api", age_secs: 40 * 60, cpu: 99.6, cpu_avg: 92, memory: 95_000_000),
    ]

    static func running(_ bundlePath: String) -> NSRunningApplication? {
        NSWorkspace.shared.runningApplications.first { $0.bundleURL?.path == bundlePath }
    }

    static func memoryPressure() -> Int {
        var level: Int32 = 1
        var size = MemoryLayout<Int32>.size
        guard sysctlbyname("kern.memorystatus_vm_pressure_level", &level, &size, nil, 0) == 0 else { return 1 }
        return Int(level)
    }
}

/// "Worth closing": one row per suggestion, each with a Quit button that asks once more.
struct ClosingSuggestions: View {
    var advisor: ProcessAdvisor
    var monitor: SystemMonitor

    var body: some View {
        let memoryHog = advisor.pressure >= 2 ? Self.memoryHog(monitor) : nil
        if !advisor.suggestions.isEmpty || memoryHog != nil {
            VStack(alignment: .leading, spacing: 1) {
                Text("Worth Closing")
                    .textStyle(.caption, weight: .semibold)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 9)
                    .padding(.bottom, 2)
                if let a = memoryHog, let bundle = a.bundlePath {
                    SuggestionRow(icon: AppIcons.icon(a), title: a.name,
                                  detail: String(localized: "Memory is running low. Quitting it frees \(Fmt.bytes(a.memory))."),
                                  help: String(localized: "macOS is squeezing memory and may slow down."),
                                  trailing: Fmt.bytes(a.memory), warn: advisor.pressure >= 4) {
                        Self.running(bundle)?.terminate()
                    }
                }
                ForEach(advisor.suggestions) { s in
                    SuggestionRow(icon: Self.icon(s), title: s.label, detail: Self.detail(s), help: Self.help(s),
                                  trailing: s.kind == "runaway" ? String(format: "%.0f%%", s.cpu) : Fmt.bytes(s.memory),
                                  warn: s.kind == "runaway") {
                        Task { await advisor.quit(s) }
                    }
                }
            }
            .padding(.bottom, 4)
        }
    }

    private static func running(_ bundle: String) -> NSRunningApplication? { ProcessAdvisor.running(bundle) }

    /// The app using the most memory, macOS and Poo aside.
    static func memoryHog(_ m: SystemMonitor) -> SystemMonitor.AppUsage? {
        m.top(.memory).first { a in
            a.id != SystemMonitor.AppUsage.macOS && a.bundlePath != nil && a.bundlePath != Bundle.main.bundlePath
                && a.bundlePath != "/System/Library/CoreServices/Finder.app"
        }
    }

    static func icon(_ s: ProcSuggestion) -> NSImage {
        if let app = s.app { return NSWorkspace.shared.icon(forFile: app) }
        let symbol = s.kind == "server" ? "network" : s.kind == "daemon" ? "hammer" : "terminal"
        return NSImage(systemSymbolName: symbol, accessibilityDescription: nil) ?? NSImage()
    }

    static func uptime(_ secs: UInt64) -> String {
        Duration.seconds(Int64(secs)).formatted(.units(allowed: [.days, .hours, .minutes], width: .abbreviated, maximumUnitCount: 1))
    }

    static func detail(_ s: ProcSuggestion) -> String {
        let up = uptime(s.age_secs)
        switch s.kind {
        case "daemon": return String(localized: "Idle build daemon · \(up)")
        case "server": return String(localized: "Idle dev server · \(up)")
        default: return String(localized: "Busy loop · \(up)")
        }
    }

    static func help(_ s: ProcSuggestion) -> String {
        let why: String
        switch s.kind {
        case "daemon": why = String(localized: "Quitting it loses nothing: the next build starts it again, a little slower.")
        case "server": why = String(localized: "Nothing has asked it for anything in hours. Start it again from its project when you need it.")
        default: why = String(localized: "It has used a full core for most of its life: it may be stuck in a loop.")
        }
        return [why, s.cwd].compactMap { $0 }.joined(separator: "\n")
    }
}

/// A suggestion with its Quit button. The first click arms it ("Quit?"), the second quits;
/// it disarms after a few seconds.
private struct SuggestionRow: View {
    var icon: NSImage
    var title: String
    var detail: String
    var help: String
    var trailing: String
    var warn: Bool
    var quit: () -> Void
    @State private var armed = false

    var body: some View {
        HStack(spacing: 8) {
            Image(nsImage: icon).resizable().frame(width: 18, height: 18)
            VStack(alignment: .leading, spacing: 0) {
                Text(verbatim: title).lineLimit(1)
                Text(verbatim: detail).textStyle(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 6)
            Text(verbatim: trailing).monospacedDigit().foregroundStyle(warn ? Color.orange : Color.secondary)
            Button {
                if armed { armed = false; quit() } else {
                    armed = true
                    Task { try? await Task.sleep(for: .seconds(4)); armed = false }
                }
            } label: {
                Text(armed ? "Quit?" : "Quit").frame(minWidth: 36)
            }
            .buttonStyle(.bordered)
            .tint(armed ? .red : nil)
            .scaledControlSize(.small)
            .help(armed ? String(localized: "Click again to quit it") : String(localized: "Quit it"))
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 3)
        .help(help)
        .modifier(HoverRow())
    }
}
