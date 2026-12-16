import AppKit
import SwiftUI
import os

// Bruls, Huizing and van Wijk, Squarified Treemaps (2000), doi:10.2312/VisSym/VisSym00/033-042.
func squarifiedTreemap(_ values: [UInt64], in bounds: CGRect) -> [CGRect] {
    var rects = Array(repeating: CGRect.zero, count: values.count)
    let order = values.indices.filter { values[$0] > 0 }.sorted {
        values[$0] == values[$1] ? $0 < $1 : values[$0] > values[$1]
    }
    let total = order.reduce(0.0) { $0 + Double(values[$1]) }
    guard total > 0, bounds.width > 0, bounds.height > 0 else { return rects }
    let areas = order.map { CGFloat(Double(values[$0]) / total) * bounds.width * bounds.height }

    var remaining = bounds
    var first = 0
    while first < order.count {
        let vertical = remaining.width >= remaining.height
        let side = vertical ? remaining.height : remaining.width
        guard side > 0 else { break }
        let sideSquared = side * side
        let largest = areas[first]
        func worst(_ sum: CGFloat, _ smallest: CGFloat) -> CGFloat {
            let square = sum * sum
            return max(sideSquared * largest / square, square / (sideSquared * smallest))
        }
        var end = first + 1
        var sum = largest
        while end < order.count, worst(sum + areas[end], areas[end]) <= worst(sum, areas[end - 1]) {
            sum += areas[end]
            end += 1
        }

        let cross = vertical ? remaining.width : remaining.height
        let thickness = end == order.count ? cross : min(cross, sum / side)
        var start: CGFloat = 0
        for index in first..<end {
            let finish = index == end - 1 ? side : min(side, start + areas[index] / sum * side)
            rects[order[index]] = vertical
                ? CGRect(x: remaining.minX, y: remaining.minY + start, width: thickness, height: finish - start)
                : CGRect(x: remaining.minX + start, y: remaining.minY, width: finish - start, height: thickness)
            start = finish
        }
        if vertical {
            remaining = CGRect(x: remaining.minX + thickness, y: remaining.minY, width: cross - thickness, height: side)
        } else {
            remaining = CGRect(x: remaining.minX, y: remaining.minY + thickness, width: side, height: cross - thickness)
        }
        first = end
    }
    return rects
}

enum DiskMapDestination: Hashable {
    case area(String)
    case folder(String)

    var arguments: [String] {
        switch self {
        case .area(let id): ["disk", "--area", id]
        case .folder(let path): ["disk", "--path", path]
        }
    }
}

struct DiskMapFolder: Decodable {
    struct Child: Decodable {
        var name: String
        var path: String
        var bytes: UInt64
        var tracked: UInt64
        var dir: Bool
    }

    var bytes: UInt64
    var shared: UInt64
    var tracked: UInt64
    var partial: Bool
    var children: [Child]
    var other_bytes: UInt64
    var other_count: Int
}

private struct DiskMapFolderFile: Decodable { var folder: DiskMapFolder }

enum DiskMapRead {
    private struct ProcessState {
        var process: Process?
        var cancelled = false
    }

    static func run<T: Decodable>(_ type: T.Type, _ args: [String]) async throws -> T {
        let state = OSAllocatedUnfairLock(initialState: ProcessState())
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            do {
                let data = try await PooCLI.run(args, onStart: { process in
                    state.withLockUnchecked {
                        $0.process = process
                        if $0.cancelled, process.isRunning { process.terminate() }
                    }
                })
                try Task.checkCancellation()
                return try JSONDecoder().decode(type, from: data)
            } catch {
                try Task.checkCancellation()
                throw error
            }
        } onCancel: {
            state.withLockUnchecked {
                $0.cancelled = true
                if let process = $0.process, process.isRunning { process.terminate() }
            }
        }
    }
}

struct DiskMapTreeView: View {
    private struct Entry: Identifiable {
        var id: String
        var name: String
        var symbol: String
        var bytes: UInt64
        var tracked: UInt64 = 0
        var path: String? = nil
        var destination: DiskMapDestination? = nil
        var detail: String? = nil

        static func other(bytes: UInt64, tracked: UInt64, count: Int) -> Entry {
            Entry(id: "other", name: String(localized: "Other"), symbol: "ellipsis", bytes: bytes, tracked: tracked,
                  detail: count > 0 ? String(localized: "\(count) items") : nil)
        }

        var size: String { Fmt.bytes(bytes) }
        var help: String { [path ?? name, size, detail].compactMap { $0 }.joined(separator: "\n") }
    }

    private struct Crumb: Hashable {
        var name: String
        var destination: DiskMapDestination
    }

    @Environment(Navigation.self) private var nav
    private var model: DiskMapModel { .shared }
    @State private var trail: [Crumb] = []
    @State private var request = UUID()
    @State private var force = false
    @State private var reading = false
    @State private var failure: String?
    @State private var folder: DiskMapFolder?

    var body: some View {
        let current = request
        VStack(alignment: .leading, spacing: 12) {
            header
            if trail.isEmpty, let map = model.map {
                contents(rootEntries(map))
                Text("\(Fmt.bytes(map.free)) free").textStyle(.callout).foregroundStyle(.secondary)
                copies(map.areas.reduce(0) { $0 + $1.shared })
            } else if let folder {
                let entries = folderEntries(folder)
                if entries.isEmpty, !folder.partial {
                    Text("Empty folder").textStyle(.callout).foregroundStyle(.secondary)
                } else if !entries.isEmpty {
                    contents(entries)
                }
                copies(folder.shared)
                if folder.partial {
                    Text("Partly unreadable without Full Disk Access").textStyle(.caption).foregroundStyle(.secondary)
                }
            } else if reading || (trail.isEmpty && model.measuring) {
                Text("Measuring by area…").textStyle(.callout).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            if let error = trail.isEmpty ? model.failure : failure {
                Text(error).textStyle(.callout).foregroundStyle(.red)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .navigationTitle("Disk Map")
        .task(id: current) { await load(current) }
        .onChange(of: nav.mapRefreshes) { refresh() }
    }

    private var header: some View {
        HStack(spacing: 10) {
            Button {
                go(Array(trail.dropLast()))
            } label: {
                Label("Back", systemImage: "chevron.left").labelStyle(.iconOnly)
            }
            .help("Back")
            .disabled(trail.isEmpty)
            ViewThatFits(in: .horizontal) {
                crumbs
                ScrollView(.horizontal) { crumbs }.defaultScrollAnchor(.trailing)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if reading || (trail.isEmpty && model.measuring) {
                ProgressView().controlSize(.small).accessibilityLabel("Measuring…")
            }
            Button {
                refresh()
            } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .disabled(trail.isEmpty && model.measuring)
            .textStyle(.callout)
        }
    }

    private var crumbs: some View {
        HStack(spacing: 6) {
            if trail.isEmpty {
                Text("Disk Map").textStyle(.headline)
            } else {
                Button("Disk Map") { go([]) }.buttonStyle(.link)
            }
            ForEach(trail.indices, id: \.self) { i in
                Image(systemName: "chevron.right").foregroundStyle(.secondary).accessibilityHidden(true)
                if i == trail.count - 1 {
                    Text(trail[i].name).textStyle(.headline)
                } else {
                    Button(trail[i].name) { go(Array(trail.prefix(i + 1))) }.buttonStyle(.link)
                }
            }
        }
        .textStyle(.callout)
    }

    /// Why the tiles can add up to more than the disk holds.
    @ViewBuilder
    private func copies(_ shared: UInt64) -> some View {
        if shared >= 1_000_000_000 {
            Text("\(Fmt.bytes(shared)) are copies sharing space with other files").textStyle(.caption).foregroundStyle(.secondary)
        }
    }

    private func refresh() {
        guard !(trail.isEmpty && model.measuring) else { return }
        force = true
        request = UUID()
    }

    private func go(_ crumbs: [Crumb]) {
        trail = crumbs
        failure = nil
        folder = crumbs.last.flatMap { model.visited[$0.destination] }
        reading = crumbs.last != nil && folder == nil
        force = false
        request = UUID()
    }

    private func load(_ current: UUID) async {
        guard !Task.isCancelled, request == current else { return }
        let refresh = force
        force = false
        guard let destination = trail.last?.destination else {
            await model.loadIfNeeded()
            guard !Task.isCancelled, request == current else { return }
            if refresh || model.isStale { await model.measure(cancellable: true) }
            return
        }
        if let cached = model.visited[destination], !refresh {
            folder = cached
            reading = false
            return
        }
        reading = true
        failure = nil
        defer { if request == current { reading = false } }
        do {
            let level = try await DiskMapRead.run(DiskMapFolderFile.self, destination.arguments).folder
            guard !Task.isCancelled, request == current else { return }
            model.visited[destination] = level
            folder = level
        } catch {
            guard !Task.isCancelled, request == current else { return }
            failure = error.localizedDescription
        }
    }

    private func rootEntries(_ map: DiskMap) -> [Entry] {
        map.areas.map {
            Entry(id: $0.id, name: DiskMapCard.name($0), symbol: DiskMapCard.symbol($0.id),
                  bytes: $0.bytes, tracked: $0.tracked, destination: .area($0.id))
        } + [
            Entry(id: "macos", name: String(localized: "macOS"), symbol: "apple.logo",
                  bytes: map.system.reduce(0) { $0 + $1.bytes }),
            Entry(id: "unmeasured", name: String(localized: "Not readable by Poo"), symbol: "lock", bytes: map.unmeasured),
        ]
    }

    private func folderEntries(_ folder: DiskMapFolder) -> [Entry] {
        let children = folder.children.map { c in
            Entry(id: c.path, name: c.name, symbol: c.dir ? "folder" : "doc", bytes: c.bytes,
                  tracked: c.tracked, path: c.path, destination: c.dir ? .folder(c.path) : nil)
        }
        guard folder.other_bytes > 0 || folder.other_count > 0 else { return children }
        let tracked = children.reduce(0) { $0 + $1.tracked }
        return children + [.other(bytes: folder.other_bytes, tracked: min(folder.other_bytes, folder.tracked - min(tracked, folder.tracked)),
                                  count: folder.other_count)]
    }

    private func contents(_ entries: [Entry]) -> some View {
        LevelView(entries: entries.sorted { $0.bytes == $1.bytes ? $0.id < $1.id : $0.bytes > $1.bytes }) { entry in
            if let destination = entry.destination {
                go(trail + [Crumb(name: entry.name, destination: destination)])
            }
        }
        .id(trail)
    }

    private struct LevelView: View {
        let entries: [Entry]
        let open: (Entry) -> Void
        @Environment(\.textScale) private var textScale
        @State private var hoveredRow: String?
        @State private var hoveredTile: String?

        var body: some View {
            GeometryReader { proxy in
                let wide = proxy.size.width >= 780 * textScale
                let layout = wide ? AnyLayout(HStackLayout(alignment: .top, spacing: 14))
                                  : AnyLayout(VStackLayout(alignment: .leading, spacing: 12))
                let width = wide ? proxy.size.width * 0.62 : proxy.size.width
                let height = wide ? proxy.size.height - 25 : min(330, proxy.size.height * 0.55)
                let bounds = CGRect(x: 0, y: 0, width: width, height: max(0, height))
                let tiles = tileLayout(in: bounds)
                layout {
                    VStack(alignment: .leading, spacing: 6) {
                        ZStack(alignment: .topLeading) {
                            RoundedRectangle(cornerRadius: 8).fill(.quaternary)
                            ForEach(tiles.entries.indices, id: \.self) { i in
                                let entry = tiles.entries[i]
                                let highlighted = hoveredRow == entry.id
                                    || (entry.id == "other" && hoveredRow.map(tiles.merged.contains) == true)
                                tile(entry, tiles.rects[i], highlighted: highlighted)
                                    .onHover { inside in
                                        if inside || hoveredTile == entry.id { hoveredTile = inside ? entry.id : nil }
                                    }
                            }
                        }
                        .frame(width: bounds.width, height: bounds.height)
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                        Label {
                            Text("Tracked by Poo")
                        } icon: {
                            RoundedRectangle(cornerRadius: 2)
                                .fill(Color.accentColor.opacity(0.22))
                                .frame(width: 11, height: 11)
                        }
                        .textStyle(.caption)
                        .foregroundStyle(.secondary)
                    }
                    ScrollView {
                        LazyVStack(spacing: 2) {
                            ForEach(entries) { entry in
                                let highlighted = hoveredTile == entry.id || (hoveredTile == "other" && tiles.merged.contains(entry.id))
                                row(entry, highlighted: highlighted)
                            }
                        }
                    }
                }
            }
        }

        private func tileLayout(in bounds: CGRect) -> (entries: [Entry], rects: [CGRect], merged: Set<String>) {
            var visible = entries.filter { $0.bytes > 0 && $0.id != "other" }
            var otherBytes = entries.first { $0.id == "other" }?.bytes ?? 0
            var otherTracked = entries.first { $0.id == "other" }?.tracked ?? 0
            var merged: Set<String> = []
            while true {
                var tiles = visible
                if otherBytes > 0 {
                    tiles.append(.other(bytes: otherBytes, tracked: otherTracked, count: 0))
                }
                let rects = squarifiedTreemap(tiles.map(\.bytes), in: bounds)
                let tiny = Set(visible.indices.filter { min(rects[$0].width, rects[$0].height) < 7 })
                if tiny.isEmpty { return (tiles, rects, merged) }
                for i in tiny {
                    otherBytes += visible[i].bytes
                    otherTracked += visible[i].tracked
                    merged.insert(visible[i].id)
                }
                visible = visible.enumerated().filter { !tiny.contains($0.offset) }.map(\.element)
            }
        }

        private func tile(_ entry: Entry, _ rect: CGRect, highlighted: Bool) -> some View {
            let shape = RoundedRectangle(cornerRadius: 5)
            let width = max(0, rect.width - 2)
            let height = max(0, rect.height - 2)
            let tracked = width * CGFloat(min(entry.tracked, entry.bytes)) / CGFloat(entry.bytes)
            return control(entry) {
                ZStack(alignment: .bottomLeading) {
                    shape.fill(Color.secondary.opacity(highlighted ? 0.27 : 0.12))
                    Rectangle().fill(Color.accentColor.opacity(0.22)).frame(width: tracked)
                    if width > 45 * textScale, height > 23 * textScale {
                        VStack(alignment: .leading, spacing: 2) {
                            Label(entry.name, systemImage: entry.symbol)
                                .textStyle(.callout, weight: .medium)
                                .lineLimit(1)
                            if height > 43 * textScale {
                                Text(entry.size).textStyle(.caption).foregroundStyle(.secondary).lineLimit(1)
                            }
                        }
                        .padding(6)
                    }
                }
                .frame(width: width, height: height)
                .clipShape(shape)
                .overlay { shape.strokeBorder(highlighted ? Color.accentColor : .clear) }
            }
            .offset(x: rect.minX + 1, y: rect.minY + 1)
        }

        private func row(_ entry: Entry, highlighted: Bool) -> some View {
            control(entry) {
                HStack(spacing: 8) {
                    Image(systemName: entry.symbol).foregroundStyle(.secondary).frame(width: 18)
                    Text(entry.name).lineLimit(1).truncationMode(.middle)
                    if let detail = entry.detail {
                        Text(detail).textStyle(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer(minLength: 4)
                    Text(entry.size).monospacedDigit().foregroundStyle(.secondary).lineLimit(1)
                    if entry.destination != nil {
                        Image(systemName: "chevron.right").imageScale(.small).foregroundStyle(.tertiary)
                    }
                }
                .textStyle(.callout)
                .padding(6)
                .background(Color.secondary.opacity(highlighted ? 0.16 : 0), in: RoundedRectangle(cornerRadius: 5))
            }
            .onHover { inside in
                if inside || hoveredRow == entry.id { hoveredRow = inside ? entry.id : nil }
            }
        }

        private func control<Content: View>(_ entry: Entry, @ViewBuilder label: () -> Content) -> some View {
            Group {
                if entry.destination != nil {
                    Button { open(entry) } label: { label().contentShape(Rectangle()) }
                        .buttonStyle(.plain)
                } else {
                    label().contentShape(Rectangle())
                        .accessibilityElement(children: .ignore)
                }
            }
            .help(entry.help)
            .accessibilityLabel(entry.name)
            .accessibilityValue(entry.size)
            .contextMenu {
                if let path = entry.path {
                    Button("Reveal in Finder") {
                        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
                    }
                }
            }
        }
    }
}
