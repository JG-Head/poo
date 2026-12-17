import AppKit
import SwiftUI

/// `poo apps --json`.
struct InstalledApp: Decodable, Identifiable, Hashable {
    struct Leftover: Decodable, Hashable {
        var path: String
        var bytes: UInt64
        var data: Bool
    }

    var name: String
    var path: String
    var bundle_id: String?
    var version: String?
    var last_used: Double?
    var added: Double?
    var unused_days: Int?
    var bytes: UInt64
    var leftovers: [Leftover]
    var leftovers_bytes: UInt64
    var app_store: Bool
    var running: Bool

    var id: String { path }
    var dataBytes: UInt64 { leftovers.filter(\.data).reduce(0) { $0 + $1.bytes } }
    var settingsBytes: UInt64 { leftovers.filter { !$0.data }.reduce(0) { $0 + $1.bytes } }
}

private struct AppList: Decodable { var apps: [InstalledApp] }
private struct Uninstalled: Decodable { var app: String; var bytes: UInt64 }

private struct StartupList: Decodable {
    struct Item: Decodable, Identifiable {
        var name: String
        var label: String
        var plist: String
        var program: String
        var scope: String

        var id: String { plist }
    }

    var items: [Item]
}

private struct StartupRemoval: Decodable {
    struct Skipped: Decodable {
        var path: String
        var error: String
    }

    var trashed: [String]
    var skipped: [Skipped]
    var dry_run: Bool
}

/// Unused Apps: what you have not opened in months, how much it takes with what it keeps in
/// ~/Library, and an uninstall that moves all of it to the Trash. Its data (Application
/// Support, its container) stays unless you tick it too.
struct UnusedAppsView: View {
    @Environment(Store.self) private var store
    @AppStorage("unusedAppsDays") private var days = 90
    @State private var apps: [InstalledApp]?
    @State private var startupItems: [StartupList.Item] = []
    @State private var startupRefresh = 0
    @State private var confirmingStartup = false
    @State private var pickedStartup: Set<String> = []
    @State private var loading = false
    @State private var failure: String?
    @State private var picked: Set<String> = []
    @State private var expanded: Set<String> = []
    @State private var confirming = false
    @State private var withData = false
    @State private var working = false

    private var selected: [InstalledApp] { (apps ?? []).filter { picked.contains($0.id) } }

    var body: some View {
        List {
            Section {
                HStack(alignment: .firstTextBaseline) {
                    Text("Apps you haven't opened in a while. Uninstalling moves the app and what it keeps in your Library to the Trash, so you can put it back until you empty it.")
                        .textStyle(.callout)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 12)
                    Picker("Unused for", selection: $days) {
                        ForEach([30, 90, 180, 365], id: \.self) { d in Text("\(d) days").tag(d) }
                    }
                    .fixedSize()
                }
            }
            ForEach(apps ?? []) { a in row(a) }
            if !startupItems.isEmpty {
                appsStatus
                startupSection
            }
        }
        .listStyle(.inset)
        .overlay {
            if startupItems.isEmpty { appsStatus }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if !selected.isEmpty { bar }
        }
        .navigationTitle("Unused Apps")
        .task(id: days) { await load() }
        .task(id: [days, startupRefresh]) {
            let list = try? await PooCLI.json(StartupList.self, ["startup"])
            if !Task.isCancelled { startupItems = list?.items ?? [] }
        }
        .sheet(isPresented: $confirming) { confirmSheet }
        .sheet(isPresented: $confirmingStartup) { startupSheet }
    }

    @ViewBuilder
    private var appsStatus: some View {
        if apps == nil || loading, failure == nil {
            ProgressView()
        } else if let failure {
            ContentUnavailableView("Couldn't list apps", systemImage: "exclamationmark.triangle", description: Text(failure))
        } else if apps?.isEmpty == true {
            ContentUnavailableView("No unused apps", systemImage: "checkmark.circle",
                                   description: Text("Every app was opened in the last \(days) days."))
        }
    }

    private var startupSection: some View {
        Section {
            VStack(alignment: .leading, spacing: 3) {
                Text("macOS keeps trying to start programs that are no longer there, usually because the app was uninstalled. They take almost no space. Removing them moves them to the Trash.")
                    .foregroundStyle(.secondary)
                Button {
                    NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.LoginItems-Settings.extension")!)
                } label: {
                    Text("Open Login Items…")
                }
                .buttonStyle(.link)
            }
            .textStyle(.callout)
            ForEach(startupItems) { item in
                HStack(spacing: 8) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(verbatim: item.name).textStyle(.body).lineLimit(1)
                        if item.label != item.name {
                            Text(verbatim: item.label)
                                .textStyle(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                        Text(verbatim: item.program)
                            .textStyle(.caption).foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .help(Text(verbatim: item.program))
                    }
                    Spacer(minLength: 8)
                    if item.scope != "user" {
                        Text("For all users").textStyle(.caption).foregroundStyle(.secondary)
                    }
                    Button {
                        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: item.plist)])
                    } label: {
                        Text("Reveal in Finder")
                    }
                    .buttonStyle(.borderless)
                }
                .padding(.vertical, 2)
            }
            Button("Remove Startup Items…") {
                pickedStartup = Set(startupItems.map(\.id))
                confirmingStartup = true
            }
            .disabled(working)
        } header: {
            Text("Startup items with nothing to start")
        }
    }

    private var startupSheet: some View {
        let items = startupItems.filter { pickedStartup.contains($0.id) }
        return VStack(alignment: .leading, spacing: 14) {
            Text("Remove these startup items?").textStyle(.title3, weight: .semibold)
            ScrollView {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(startupItems) { item in
                        Toggle(isOn: Binding(get: { pickedStartup.contains(item.id) }, set: { on in
                            if on { pickedStartup.insert(item.id) } else { pickedStartup.remove(item.id) }
                        })) {
                            HStack {
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(verbatim: item.name)
                                    Text(verbatim: item.label).textStyle(.caption).foregroundStyle(.secondary)
                                }
                                Spacer()
                                if item.scope != "user" {
                                    Text("For all users").textStyle(.caption).foregroundStyle(.secondary)
                                }
                            }
                        }
                        .toggleStyle(.checkbox)
                    }
                }
            }
            .frame(maxHeight: 180)
            .disabled(working)
            if items.contains(where: { $0.scope != "user" }) {
                Text("macOS will ask for your password to remove the ones for all users.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { confirmingStartup = false }
                    .keyboardShortcut(.cancelAction)
                    .disabled(working)
                Button("Move to Trash") {
                    working = true
                    Task { await removeStartup(items) }
                }
                .buttonStyle(.borderedProminent)
                .disabled(items.isEmpty || working)
            }
        }
        .padding(20)
        .frame(width: 440)
        .interactiveDismissDisabled(working)
    }

    private func removeStartup(_ items: [StartupList.Item]) async {
        defer {
            startupRefresh += 1
            confirmingStartup = false
            working = false
        }
        var args = ["startup", "remove", "--yes"]
        if items.contains(where: { $0.scope != "user" }) {
            args += ["--admin", "--prompt", String(localized: "Poo wants to remove startup items for all users whose program is gone.")]
        }
        args += items.map(\.plist)
        do {
            let result = try await PooCLI.json(StartupRemoval.self, args)
            let n = result.trashed.count
            if n > 0 && !result.dry_run {
                store.flash(String(localized: "Moved \(n) startup items to the Trash"))
            }
            let errors = result.skipped.filter { $0.error != "cancelled" }.map { skipped in
                let name = items.first { $0.plist == skipped.path }?.name ?? skipped.path
                return "\(name): \(skipped.error)"
            }
            if !errors.isEmpty { store.error = errors.joined(separator: "\n") }
        } catch {
            store.error = (error as? PooCLI.Failure)?.message ?? error.localizedDescription
        }
    }

    // MARK: Rows

    @MainActor private static var iconCache: [String: NSImage] = [:]

    @MainActor private static func icon(for path: String) -> NSImage {
        if let cached = iconCache[path] { return cached }
        let img = NSWorkspace.shared.icon(forFile: path)
        if iconCache.count >= 256 { iconCache.removeAll(keepingCapacity: true) }
        iconCache[path] = img
        return img
    }

    private func row(_ a: InstalledApp) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Toggle("", isOn: Binding(get: { picked.contains(a.id) }, set: { on in
                    if on { picked.insert(a.id) } else { picked.remove(a.id) }
                }))
                .toggleStyle(.checkbox)
                .labelsHidden()
                Image(nsImage: Self.icon(for: a.path)).resizable().frame(width: 28, height: 28)
                VStack(alignment: .leading, spacing: 1) {
                    Text(verbatim: a.name).textStyle(.body).lineLimit(1)
                    Text(verbatim: summary(a)).textStyle(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 8)
                Text(Fmt.bytes(a.bytes + a.leftovers_bytes)).monospacedDigit()
                Button {
                    withAnimation(.smooth) {
                        if expanded.contains(a.id) { expanded.remove(a.id) } else { expanded.insert(a.id) }
                    }
                } label: {
                    Image(systemName: "info.circle").symbolVariant(expanded.contains(a.id) ? .fill : .none)
                }
                .buttonStyle(.borderless)
                .help("Details")
            }
            if expanded.contains(a.id) { detail(a).padding(.leading, 62) }
        }
        .padding(.vertical, 2)
        .contextMenu {
            Button("Reveal in Finder") { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: a.path)]) }
            Button("Copy Path") { Pasteboard.copy(a.path) }
        }
    }

    private func summary(_ a: InstalledApp) -> String {
        var parts: [String] = []
        if let d = a.unused_days {
            parts.append(a.last_used == nil ? String(localized: "No record of use, installed \(d) days ago") : String(localized: "Not opened in \(d) days"))
        }
        if a.leftovers_bytes > 0 { parts.append(String(localized: "\(Fmt.bytes(a.leftovers_bytes)) in your Library")) }
        if a.app_store { parts.append(String(localized: "App Store")) }
        return parts.joined(separator: " · ")
    }

    private func detail(_ a: InstalledApp) -> some View {
        Grid(alignment: .leading, horizontalSpacing: 10, verticalSpacing: 4) {
            line(String(localized: "App"), "\(Fmt.tilde(a.path)) · \(Fmt.bytes(a.bytes))")
            if let v = a.version { line(String(localized: "Version"), v) }
            ForEach(a.leftovers, id: \.path) { l in
                line(l.data ? String(localized: "Its data") : String(localized: "Caches and settings"), "\(l.path) · \(Fmt.bytes(l.bytes))")
            }
        }
        .textStyle(.caption)
        .textSelection(.enabled)
    }

    private func line(_ k: String, _ v: String) -> some View {
        GridRow {
            Text(k).foregroundStyle(.secondary).gridColumnAlignment(.trailing)
            Text(verbatim: v).fixedSize(horizontal: false, vertical: true)
        }
    }

    private var bar: some View {
        let items = selected
        return HStack(spacing: 12) {
            Text("\(items.count) selected").foregroundStyle(.secondary).monospacedDigit()
            Button("Deselect All") { picked.removeAll() }.buttonStyle(.link)
            Spacer()
            Button("Uninstall \(items.count) apps…") {
                withData = false
                confirming = true
            }
            .buttonStyle(.borderedProminent)
            .disabled(working)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .floatingBar()
    }

    // MARK: Uninstall

    private var confirmSheet: some View {
        let items = selected
        let base = items.reduce(0) { $0 + $1.bytes + $1.settingsBytes }
        let data = items.reduce(0) { $0 + $1.dataBytes }
        return VStack(alignment: .leading, spacing: 14) {
            Text("Uninstall \(items.count) apps?").textStyle(.title3, weight: .semibold)
            Text("The apps, their caches and their settings go to the Trash: \(Fmt.bytes(base)). You can put them back from the Trash until you empty it.")
                .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(items) { a in
                        HStack {
                            Image(nsImage: Self.icon(for: a.path)).resizable().frame(width: 16, height: 16)
                            Text(verbatim: a.name)
                            Spacer()
                            Text(Fmt.bytes(a.bytes + a.settingsBytes + (withData ? a.dataBytes : 0))).monospacedDigit().foregroundStyle(.secondary)
                        }
                    }
                }
            }
            .frame(maxHeight: 180)
            if data > 0 {
                Toggle(isOn: $withData) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Also move their data to the Trash (\(Fmt.bytes(data)))")
                        Text("Application Support and app containers: documents, saved games, libraries. Leave it off to keep them for a reinstall.")
                            .textStyle(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }
                .toggleStyle(.checkbox)
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { confirming = false }
                    .keyboardShortcut(.cancelAction)
                Button("Move to Trash") {
                    confirming = false
                    Task { await uninstall(items, keepData: !withData) }
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding(20)
        .frame(width: 440)
    }

    private func uninstall(_ items: [InstalledApp], keepData: Bool) async {
        working = true
        defer { working = false }
        var freed: UInt64 = 0
        var failed: [String] = []
        for a in items {
            var args = ["apps", "uninstall", a.path, "--yes"]
            if keepData { args.append("--keep-data") }
            do {
                let r = try await PooCLI.json(Uninstalled.self, args)
                freed += r.bytes
                picked.remove(a.id)
            } catch {
                failed.append("\(a.name): \((error as? PooCLI.Failure)?.message ?? error.localizedDescription)")
            }
        }
        if failed.isEmpty {
            store.flash(String(localized: "Moved \(Fmt.bytes(freed)) to the Trash"))
        } else {
            store.error = failed.joined(separator: "\n")
        }
        startupRefresh += 1
        await load()
    }

    private func load() async {
        loading = true
        defer { loading = false }
        do {
            let list = try await PooCLI.json(AppList.self, ["apps", "--days", String(days)])
            apps = list.apps
            failure = nil
            picked.formIntersection(list.apps.map(\.id))
        } catch {
            failure = (error as? PooCLI.Failure)?.message ?? error.localizedDescription
        }
    }
}
