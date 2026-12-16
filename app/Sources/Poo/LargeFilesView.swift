import AppKit
import QuickLook
import SwiftUI

private struct PersonalFile: Decodable, Identifiable {
    var path: String
    var bytes: UInt64
    var unused_days: Int
    var kind: String
    var frees: UInt64
    var shares_space: Bool

    var id: String { path }
    var url: URL { URL(fileURLWithPath: path) }
    var name: String { url.lastPathComponent }
    var folder: String { Fmt.tilde(url.deletingLastPathComponent().path) }
}

private struct DuplicateGroup: Decodable, Identifiable {
    var files: [PersonalFile]
    var id: String { files[0].id }
}

private struct PersonalFileList: Decodable {
    var files: [PersonalFile]?
    var groups: [DuplicateGroup]?
    var skipped: [String]
}

private struct FileTrashResult: Decodable {
    struct Skipped: Decodable {
        var path: String
        var error: String
    }
    var trashed: [String]
    var skipped: [Skipped]
    var dry_run: Bool
}

/// Large Files: big personal files with how long they have gone untouched, and exact
/// duplicates. Nothing is ticked until the user does it, and everything goes to the Trash.
struct LargeFilesView: View {
    private struct Query: Hashable {
        var duplicates = false
        var min = "100M"
        var days = 0

        var arguments: [String] {
            if duplicates { return ["files", "--duplicates"] }
            return ["files", "--min", min, "--unused", String(days)]
        }
    }

    private struct TrashBatch {
        var files: [PersonalFile]
        var keep: String?

        var arguments: [String] {
            var args = ["files", "trash", "--yes"]
            if let keep { args += ["--keep", keep] }
            return args + files.map(\.path)
        }
    }

    @Environment(Store.self) private var store
    @State private var query = Query()
    @State private var loadedQuery: Query?
    @State private var results: PersonalFileList?
    @State private var failure: String?
    @State private var picked: Set<String> = []
    @State private var kept: [String: String] = [:]
    @State private var confirming = false
    @State private var working = false
    @State private var preview: URL?

    private var batches: [TrashBatch] {
        guard loadedQuery == query, let results else { return [] }
        if let groups = results.groups {
            return groups.compactMap { group in
                let keep = kept[group.id] ?? group.id
                let files = group.files.filter { $0.id != keep && picked.contains($0.id) }
                return files.isEmpty ? nil : TrashBatch(files: files, keep: keep)
            }
        }
        let files = (results.files ?? []).filter { picked.contains($0.id) }
        return files.isEmpty ? [] : [TrashBatch(files: files, keep: nil)]
    }

    var body: some View {
        VStack(spacing: 0) {
            filters.disabled(working)
            if let failure, loadedQuery == query {
                ContentUnavailableView("Couldn't list files", systemImage: "exclamationmark.triangle",
                                       description: Text(verbatim: failure))
            } else if let results, loadedQuery == query {
                List {
                    if !results.skipped.isEmpty { skipped(results.skipped) }
                    ForEach(results.files ?? []) { file in row(file) }
                    ForEach(results.groups ?? []) { group in duplicateSection(group) }
                    if (results.files ?? []).isEmpty, (results.groups ?? []).isEmpty {
                        if !results.skipped.isEmpty {
                            Text("No matches in the folders Poo could read.").foregroundStyle(.secondary)
                        } else if query.duplicates {
                            Text("No matching duplicates.").foregroundStyle(.secondary)
                        } else {
                            Text("No matching large files.").foregroundStyle(.secondary)
                        }
                    }
                }
                .listStyle(.inset)
                .disabled(working)
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if working {
                HStack { ProgressView().controlSize(.small); Text("Moving files to the Trash…") }
                    .frame(maxWidth: .infinity).padding(8).floatingBar()
            } else if !batches.isEmpty {
                bar
            }
        }
        .navigationTitle("Large Files")
        .task(id: query) { await load(query) }
        // Refresh scans the disk, and this list is not part of that report.
        .onChange(of: store.scansFinished) {
            guard !confirming, !working else { return }
            Task { await load(query) }
        }
        .sheet(isPresented: $confirming) { confirmSheet }
        .quickLookPreview($preview)
    }

    private var filters: some View {
        VStack(alignment: .leading, spacing: 10) {
            Picker("File view", selection: $query.duplicates) {
                Text("Large and old").tag(false)
                Text("Duplicates").tag(true)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .fixedSize()
            if !query.duplicates {
                HStack(spacing: 12) {
                    Picker("Minimum size", selection: $query.min) {
                        Text("100 MB").tag("100M")
                        Text("500 MB").tag("500M")
                        Text("1 GB").tag("1G")
                    }
                    Picker("Untouched for", selection: $query.days) {
                        Text("Any time").tag(0)
                        ForEach([30, 90, 180, 365], id: \.self) { days in
                            Text("\(days) days").tag(days)
                        }
                    }
                }
                .fixedSize()
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
    }

    private func skipped(_ paths: [String]) -> some View {
        Section("Skipped locations") {
            ForEach(paths, id: \.self) { path in
                Text(verbatim: Fmt.tilde(path)).textSelection(.enabled)
            }
            Button("Allow Full Disk Access…") {
                NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")!)
            }
            .buttonStyle(.link)
        }
    }

    private func duplicateSection(_ group: DuplicateGroup) -> some View {
        let keep = kept[group.id] ?? group.id
        let others = group.files.filter { $0.id != keep }
        let recoverable = others.reduce(UInt64(0)) { $0 + $1.frees }
        return Section {
            ForEach(group.files) { file in
                row(file, group: group, isKept: file.id == keep)
            }
            Button("Select the other copies") { picked.formUnion(others.map(\.id)) }
                .buttonStyle(.link)
        } header: {
            HStack {
                Text("\(group.files.count) files")
                Spacer()
                Text("\(Fmt.bytes(recoverable)) recoverable after emptying the Trash")
            }
        }
    }

    private func row(_ file: PersonalFile, group: DuplicateGroup? = nil, isKept: Bool = false) -> some View {
        HStack(spacing: 8) {
            Toggle(isOn: Binding(get: { !isKept && picked.contains(file.id) }, set: { on in
                if on, !isKept { picked.insert(file.id) } else { picked.remove(file.id) }
            })) { Text(verbatim: file.name) }
            .toggleStyle(.checkbox)
            .labelsHidden()
            .disabled(isKept)
            if let group {
                Button {
                    kept[group.id] = file.id
                    picked.remove(file.id)
                } label: {
                    Image(systemName: isKept ? "largecircle.fill.circle" : "circle")
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("Keep this copy")
                .accessibilityAddTraits(isKept ? .isSelected : [])
                .help("Keep this copy")
            }
            Image(nsImage: NSWorkspace.shared.icon(forFile: file.path)).resizable().frame(width: 28, height: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: file.name).textStyle(.body).lineLimit(1).truncationMode(.middle)
                Text(verbatim: summary(file)).textStyle(.caption).foregroundStyle(.secondary)
                    .lineLimit(1).truncationMode(.middle).help(file.path)
            }
            Spacer(minLength: 8)
            Text(verbatim: Fmt.bytes(file.bytes)).monospacedDigit()
        }
        .padding(.vertical, 2)
        .contextMenu {
            Button("Reveal in Finder") { NSWorkspace.shared.activateFileViewerSelecting([file.url]) }
            if ["image", "document", "audio", "video"].contains(file.kind) {
                Button("Quick Look") { preview = file.url }
            }
            Button("Copy Path") { Pasteboard.copy(file.path) }
        }
    }

    private func summary(_ file: PersonalFile) -> String {
        var parts = [file.folder]
        parts.append(file.unused_days == 0 ? String(localized: "Used today") : String(localized: "Untouched for \(file.unused_days) days"))
        if file.shares_space { parts.append(String(localized: "Shares space with other copies")) }
        return parts.joined(separator: " · ")
    }

    private var bar: some View {
        let files = batches.flatMap(\.files)
        let recoverable = files.reduce(UInt64(0)) { $0 + $1.frees }
        return HStack(spacing: 12) {
            Text("\(files.count) files")
            Text("\(Fmt.bytes(recoverable)) recoverable after emptying the Trash").foregroundStyle(.secondary)
            Spacer()
            Button("Deselect All") { picked.removeAll() }.buttonStyle(.link)
            Button("Move to Trash…") { confirming = true }.buttonStyle(.borderedProminent)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .floatingBar()
    }

    private var confirmSheet: some View {
        let batches = batches
        return VStack(alignment: .leading, spacing: 14) {
            Text("Move files to the Trash?").textStyle(.title3, weight: .semibold)
            Text("You can put these files back from the Trash until you empty it. Space comes back after you empty the Trash.")
                .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(batches.flatMap(\.files)) { file in
                        Text(verbatim: Fmt.tilde(file.path)).textSelection(.enabled)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 180)
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { confirming = false }.keyboardShortcut(.cancelAction)
                Button("Move to Trash") {
                    confirming = false
                    working = true
                    Task { await trash(batches) }
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding(20)
        .frame(width: 460)
    }

    private func trash(_ batches: [TrashBatch]) async {
        defer { working = false }
        var failed: [String] = []
        var moved = 0
        var readOnly = false
        for batch in batches {
            do {
                let result = try await PooCLI.json(FileTrashResult.self, batch.arguments)
                readOnly = readOnly || result.dry_run
                if !result.dry_run { moved += result.trashed.count }
                failed += result.skipped.map { "\($0.path): \($0.error)" }
            } catch {
                failed.append(error.localizedDescription)
            }
        }
        if readOnly { failed.append(String(localized: "Read-only mode is on. No files moved.")) }
        if moved > 0 { store.flash(String(localized: "Moved files to the Trash")) }
        if !failed.isEmpty { store.error = failed.joined(separator: "\n") }
        loadedQuery = nil
        await load(query)
    }

    private func load(_ requested: Query) async {
        // Another list starts with nothing ticked; the same one read again keeps what is still in it.
        if loadedQuery != requested {
            loadedQuery = nil
            picked.removeAll()
            kept.removeAll()
        }
        do {
            let list = try await PooCLI.json(PersonalFileList.self, requested.arguments)
            // The confirmation shows the files it will move: nothing changes under it.
            guard !Task.isCancelled, query == requested, !confirming else { return }
            let paths = Set((list.files ?? []).map(\.path) + (list.groups ?? []).flatMap(\.files).map(\.path))
            picked.formIntersection(paths)
            kept = kept.filter { paths.contains($0.key) && paths.contains($0.value) }
            results = list
            failure = nil
        } catch {
            guard !Task.isCancelled, query == requested, !confirming else { return }
            results = nil
            failure = error.localizedDescription
        }
        loadedQuery = requested
    }
}
