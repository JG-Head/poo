import AppKit
import Observation
import SwiftUI

/// `poo disk --json`: the rest of the disk by area, so "Other files" has names.
struct DiskMap: Decodable, Equatable {
    struct Part: Decodable, Equatable, Hashable { var path: String; var bytes: UInt64 }
    struct Area: Decodable, Equatable, Identifiable {
        var id: String
        var name: String
        var bytes: UInt64
        var shared: UInt64
        var tracked: UInt64
        var top: [Part]
        var partial: Bool?
    }
    struct Volume: Decodable, Equatable { var role: String; var name: String; var bytes: UInt64 }
    struct PendingUpdate: Decodable, Equatable {
        var version: String
        var bytes: UInt64
        var failed_at: Double?
        var newer: String?
    }
    var at: Double
    var total: UInt64
    var used: UInt64
    var free: UInt64
    var system: [Volume]
    var update: PendingUpdate?
    var data_used: UInt64
    var areas: [Area]
    var unmeasured: UInt64
    var skipped: [String]?
}

private struct DiskMapFile: Decodable { var disk: DiskMap? }

/// Loads the last measurement and measures again when it is missing or a few days old.
@MainActor
@Observable
final class DiskMapModel {
    static let shared = DiskMapModel()
    private(set) var map: DiskMap?
    private(set) var measuring = false
    private(set) var failure: String?
    @ObservationIgnored private var loading: Task<Void, Never>?
    @ObservationIgnored var visited: [DiskMapDestination: DiskMapFolder] = [:]

    /// The card and the Disk Map both wait for the same read, so neither measures too soon.
    func loadIfNeeded() async {
        if loading == nil {
            loading = Task {
                let cached = (try? await PooCLI.json(DiskMapFile.self, ["disk", "--cached"]))?.disk
                if map == nil { map = cached }
            }
        }
        await loading?.value
    }

    func measure(cancellable: Bool = false) async {
        guard !measuring else { return }
        measuring = true
        defer { measuring = false }
        do {
            let measurement = if cancellable {
                try await DiskMapRead.run(DiskMapFile.self, ["disk"])
            } else {
                try await PooCLI.json(DiskMapFile.self, ["disk"])
            }
            if cancellable { try Task.checkCancellation() }
            map = measurement.disk
            failure = nil
        } catch {
            if !cancellable || !Task.isCancelled {
                failure = error.localizedDescription
            }
        }
    }

    var isStale: Bool {
        guard let m = map else { return true }
        return Date().timeIntervalSince1970 - m.at > 3 * 86400
    }
}

/// Overview card: what the grey "Other files" part of the disk bar is made of.
struct DiskMapCard: View {
    @Environment(Navigation.self) private var nav
    private var model: DiskMapModel { .shared }
    @State private var open: Set<String> = []

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("What's in Other files").textStyle(.headline)
                    Text(subtitle).textStyle(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                if model.measuring { ProgressView().controlSize(.small) }
                Button(model.map == nil ? "Measure" : "Measure Again") { Task { await model.measure() } }
                    .disabled(model.measuring)
                    .help("Sizes apps, app data, mail, photos, documents and caches. Read-only, takes about a minute.")
            }
            if let m = model.map {
                rows(m)
            } else if let f = model.failure {
                Text(f).textStyle(.caption).foregroundStyle(.red)
            }
            Button("Open Disk Map") { nav.section = .map }
                .buttonStyle(.link)
                .textStyle(.callout)
        }
        .padding(12)
        .card()
        .task {
            await model.loadIfNeeded()
            if model.isStale { await model.measure() }
        }
    }

    private var subtitle: String {
        if model.measuring { return String(localized: "Measuring by area…") }
        guard let m = model.map else { return String(localized: "Everything outside Poo's dev folders: apps, app data, mail, photos, documents and macOS itself.") }
        return String(localized: "\(Fmt.bytes(m.used)) used, measured \(Fmt.ago(Date(timeIntervalSince1970: m.at))). Poo can clean only what it tracks.")
    }

    private func rows(_ m: DiskMap) -> some View {
        let system = m.system.reduce(0) { $0 + $1.bytes }
        let biggest = max(system, m.unmeasured, m.areas.map(\.bytes).max() ?? 0, 1)
        return VStack(alignment: .leading, spacing: 6) {
            row(id: "macos", symbol: "apple.logo", name: String(localized: "macOS"), bytes: system, biggest: biggest,
                note: String(localized: "System, updates waiting to install, swap and Recovery. macOS manages it."),
                help: m.system.map { "\($0.role): \(Fmt.bytes($0.bytes))" }.joined(separator: "\n"), parts: [])
            if let update = m.update {
                VStack(alignment: .leading, spacing: 3) {
                    Text("macOS \(update.version) is downloaded and waiting to be installed. It holds at least \(Fmt.bytes(update.bytes)), which comes back once it's installed or macOS removes it.")
                        .foregroundStyle(.secondary)
                    if update.failed_at != nil {
                        Text("The last update attempt failed.").foregroundStyle(.secondary)
                    }
                    if let newer = update.newer {
                        Text("macOS \(newer) is also available.").foregroundStyle(.secondary)
                    }
                    Button("Open Software Update…") {
                        NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.Software-Update-Settings.extension")!)
                    }
                    .buttonStyle(.link)
                }
                .textStyle(.caption)
                .padding(.leading, 26)
            }
            ForEach(m.areas) { a in
                row(id: a.id, symbol: Self.symbol(a.id), name: Self.name(a), bytes: a.bytes, biggest: biggest,
                    note: note(a), help: "", parts: a.top)
            }
            row(id: "unmeasured", symbol: "lock", name: String(localized: "Not readable by Poo"), bytes: m.unmeasured, biggest: biggest,
                note: (m.skipped ?? []).isEmpty
                    ? String(localized: "Other users, protected system data and local snapshots.")
                    : String(localized: "Includes \((m.skipped ?? []).map { URL(fileURLWithPath: $0).lastPathComponent }.joined(separator: ", ")), which need Full Disk Access."),
                help: "", parts: [])
            if !(m.skipped ?? []).isEmpty {
                Button("Allow Full Disk Access…") {
                    NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")!)
                }
                .buttonStyle(.link)
                .textStyle(.caption)
            }
        }
    }

    private func note(_ a: DiskMap.Area) -> String {
        var parts: [String] = []
        if a.tracked > 0 { parts.append(String(localized: "Poo tracks \(Fmt.bytes(a.tracked)) of it")) }
        if a.shared >= 1_000_000_000 { parts.append(String(localized: "\(Fmt.bytes(a.shared)) are copies sharing space with other files")) }
        if a.partial == true { parts.append(String(localized: "Partly unreadable without Full Disk Access")) }
        return parts.joined(separator: " · ")
    }

    private func row(id: String, symbol: String, name: String, bytes: UInt64, biggest: UInt64, note: String, help: String, parts: [DiskMap.Part]) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Button {
                guard !parts.isEmpty else { return }
                withAnimation(.smooth) { if open.contains(id) { open.remove(id) } else { open.insert(id) } }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: symbol).foregroundStyle(.secondary).frame(width: 18)
                    Text(name).lineLimit(1)
                    if !parts.isEmpty {
                        Image(systemName: "chevron.right").imageScale(.small).foregroundStyle(.tertiary)
                            .rotationEffect(.degrees(open.contains(id) ? 90 : 0))
                    }
                    Spacer(minLength: 8)
                    GeometryReader { g in
                        Capsule().fill(.quaternary)
                            .overlay(alignment: .leading) {
                                Capsule().fill(Color.secondary.opacity(0.55)).frame(width: max(2, g.size.width * CGFloat(bytes) / CGFloat(biggest)))
                            }
                    }
                    .frame(width: 120, height: 6)
                    Text(Fmt.bytes(bytes)).monospacedDigit().frame(width: 76, alignment: .trailing)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(help)
            if !note.isEmpty {
                Text(note).textStyle(.caption).foregroundStyle(.secondary).padding(.leading, 26)
            }
            if open.contains(id) {
                ForEach(parts, id: \.self) { p in
                    HStack {
                        Button(Fmt.tilde(p.path)) { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: p.path)]) }
                            .buttonStyle(.link)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .help("Reveal in Finder")
                        Spacer()
                        Text(Fmt.bytes(p.bytes)).monospacedDigit().foregroundStyle(.secondary)
                    }
                    .textStyle(.caption)
                    .padding(.leading, 26)
                }
            }
        }
        .textStyle(.callout)
    }

    static func symbol(_ id: String) -> String {
        switch id {
        case "apps": "square.grid.2x2"
        case "app_data": "shippingbox"
        case "containers": "cube"
        case "mail": "envelope"
        case "media": "photo.on.rectangle"
        case "documents": "doc"
        case "caches": "tray.full"
        case "shared": "building.columns"
        case "tools": "wrench.and.screwdriver"
        case "system_data": "gearshape.2"
        case "library": "books.vertical"
        case "home": "house"
        default: "folder"
        }
    }

    static func name(_ a: DiskMap.Area) -> String {
        switch a.id {
        case "apps": String(localized: "Apps")
        case "app_data": String(localized: "App data")
        case "containers": String(localized: "App containers")
        case "mail": String(localized: "Mail and Messages")
        case "media": String(localized: "Photos, music and video")
        case "documents": String(localized: "Documents and downloads")
        case "caches": String(localized: "Caches and temporary files")
        case "shared": String(localized: "Shared Library")
        case "tools": String(localized: "Homebrew and other tools")
        case "system_data": String(localized: "System data")
        case "library": String(localized: "Rest of your Library")
        case "home": String(localized: "Other folders in your home")
        default: a.name
        }
    }
}
