import SwiftUI

// The parts of the menu bar panel: system load, the disk, what can go, and what is busy.

// MARK: - System load

/// Four rings: memory, CPU, GPU and battery.
struct SystemGauges: View {
    var monitor: SystemMonitor
    /// AI accounts, for a fifth ring with their 5-hour limits; nil leaves it out.
    var ai: [AIAccountUsage]? = nil

    var body: some View {
        HStack(spacing: 0) {
            RingGauge(label: SystemMonitor.Metric.memory.label, fraction: monitor.memoryFraction,
                      value: Self.percent(monitor.memoryFraction),
                      help: String(localized: "\(Fmt.bytes(monitor.memoryUsed)) of \(Fmt.bytes(monitor.memoryTotal)) memory used"))
            RingGauge(label: SystemMonitor.Metric.cpu.label, fraction: monitor.cpu,
                      value: monitor.cpu.map(Self.percent) ?? "–",
                      help: String(localized: "Share of all CPU cores in use"))
            RingGauge(label: SystemMonitor.Metric.gpu.label, fraction: monitor.gpu,
                      value: monitor.gpu.map(Self.percent) ?? "–",
                      help: String(localized: "GPU utilization"))
            if let b = monitor.battery {
                RingGauge(label: SystemMonitor.Metric.energy.label, fraction: Double(b.percent) / 100,
                          value: Self.percent(Double(b.percent) / 100), symbol: b.charging ? "bolt.fill" : b.onAC ? "powerplug.fill" : nil,
                          tint: b.percent <= 15 && !b.onAC ? .red : b.percent <= 30 && !b.onAC ? .orange : .green,
                          help: Self.batteryHelp(b))
            } else {
                RingGauge(label: SystemMonitor.Metric.energy.label, fraction: nil, value: "", symbol: "powerplug.fill",
                          help: String(localized: "On power adapter"))
            }
            if let ai, let room = AIHeadroom(ai) {
                RingGauge(label: String(localized: "AI 5h"), fraction: room.average / 100,
                          value: Self.percent(room.average / 100), help: room.help())
            }
        }
        .frame(maxWidth: .infinity)
    }

    static func percent(_ f: Double) -> String { "\(Int((f * 100).rounded()))%" }

    private static func batteryHelp(_ b: SystemMonitor.Battery) -> String {
        let level = percent(Double(b.percent) / 100)
        if b.charging { return String(localized: "Battery \(level), charging") }
        if b.onAC { return String(localized: "Battery \(level), on power adapter") }
        if let m = b.minutesLeft {
            let left = Duration.seconds(m * 60).formatted(.units(allowed: [.hours, .minutes], width: .abbreviated))
            return String(localized: "Battery \(level), about \(left) left")
        }
        return String(localized: "Battery \(level)")
    }
}

/// A ring that fills with load; it warms from the accent color to orange and red near full.
/// Values change every couple of seconds without animating: each animation frame lays out
/// the whole panel again, which cost a quarter of a core while the panel was open.
struct RingGauge: View {
    var label: String
    /// nil draws an empty ring (not measured yet, or nothing to measure).
    var fraction: Double?
    var value: String
    var symbol: String? = nil
    var tint: Color? = nil
    var help: String

    var body: some View {
        VStack(spacing: 5) {
            ZStack {
                Circle().stroke(Color.secondary.opacity(0.16), lineWidth: 5)
                Circle()
                    .trim(from: 0, to: fraction ?? 0)
                    .stroke(color, style: StrokeStyle(lineWidth: 5, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                VStack(spacing: 0) {
                    if let symbol {
                        Image(systemName: symbol)
                            .font(.system(size: value.isEmpty ? 14 : 8, weight: .semibold))
                            .foregroundStyle(.secondary)
                    }
                    if !value.isEmpty {
                        Text(verbatim: value)
                            .font(.system(size: 11, weight: .semibold).monospacedDigit())
                    }
                }
            }
            .frame(width: 46, height: 46)
            Text(label)
                .textStyle(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity)
        .help(help)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
        .accessibilityValue(help)
    }

    private var color: Color {
        if let tint { return tint }
        let f = fraction ?? 0
        return f >= 0.9 ? .red : f >= 0.75 ? .orange : .accentColor
    }
}

// MARK: - Disk

/// Free space in large type, what Poo can add to it, and the disk in one segmented bar.
struct DiskSummary: View {
    @Environment(Store.self) private var store
    var report: Report
    var onReview: () -> Void

    var body: some View {
        let disk = store.disk ?? report.disk
        let freeFormatted = Fmt.bytes(disk.free)
        let ready = store.menuAreas.reduce(0) { $0 + $1.reclaim }
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Available")
                        .textStyle(.caption, weight: .medium)
                        .foregroundStyle(.secondary)
                    HStack(alignment: .firstTextBaseline, spacing: 5) {
                        Text(freeFormatted)
                            .textStyle(.largeTitle, weight: .semibold)
                            .monospacedDigit()
                            .contentTransition(.numericText())
                            .foregroundStyle(store.menubarWarns ? Color.orange : Color.primary)
                            .animation(.default, value: freeFormatted)
                        Text("of \(Fmt.bytes(disk.total))")
                            .textStyle(.callout)
                            .foregroundStyle(.secondary)
                            .monospacedDigit()
                    }
                }
                Spacer(minLength: 8)
                switch store.spaceLevel {
                case .critical: Text("Very low").textStyle(.caption, weight: .medium).foregroundStyle(.red)
                case .low: Text("Low").textStyle(.caption, weight: .medium).foregroundStyle(.orange)
                case .ok: EmptyView()
                }
            }
            Label {
                Text(ready > 0 ? "\(Fmt.bytes(ready)) ready to free" : "Nothing to free right now")
                    .monospacedDigit()
                    .contentTransition(.numericText())
            } icon: {
                Image(systemName: ready > 0 ? "sparkles" : "checkmark.circle")
            }
            .textStyle(.callout, weight: .medium)
            .foregroundStyle(ready > 0 ? Palette.reclaim : Color.secondary)
            DiskBreakdownBar(breakdown: DiskBreakdown(report: report, disk: disk), height: 8, onReview: onReview)
                .zIndex(2)
        }
        .contextMenu {
            Button("Copy Free Space") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(String(localized: "\(Fmt.bytes(disk.free)) free of \(Fmt.bytes(disk.total))"), forType: .string)
            }
        }
    }
}

// MARK: - Ready to free

/// The areas behind the panel's Free button, each with a checkbox and a way into its detail.
/// Ticks live in `store.menuExcludedAreas`, so the button and the list agree.
struct ReclaimList: View {
    @Environment(Store.self) private var store
    var areas: [AreaSummary]
    var limit = 6
    var disabled: Bool
    var onReview: (Set<String>?) -> Void
    var onOpen: (AreaSummary) -> Void
    var onOpenAll: () -> Void

    /// Rows past the limit share one checkbox.
    static let restKey = "__rest__"

    /// The ticked areas, with the folded rest counted as one.
    static func selected(_ areas: [AreaSummary], limit: Int, excluded: Set<String>) -> [AreaSummary] {
        let restIDs = Set(areas.dropFirst(limit).map(\.id))
        return areas.filter { restIDs.contains($0.id) ? !excluded.contains(restKey) : !excluded.contains($0.id) }
    }

    var body: some View {
        @Bindable var store = store
        let shown = Array(areas.prefix(limit))
        let rest = Array(areas.dropFirst(limit))
        let restBytes = rest.reduce(0) { $0 + $1.reclaim }
        VStack(alignment: .leading, spacing: 2) {
            HStack {
                Text("Ready to Free")
                    .textStyle(.subheadline, weight: .semibold)
                Spacer()
                if !areas.isEmpty {
                    Button(store.menuExcludedAreas.isEmpty ? "Select None" : "Select All") {
                        store.menuExcludedAreas = store.menuExcludedAreas.isEmpty
                            ? Set(shown.map(\.id) + (rest.isEmpty ? [] : [Self.restKey])) : []
                    }
                    .buttonStyle(.link)
                    .textStyle(.caption)
                }
            }
            .padding(.horizontal, 9)
            .padding(.bottom, 2)
            Picker("How far", selection: $store.menuLevel) {
                ForEach(CleanLevel.allCases) { l in
                    Text(l.label).tag(l).help(l.help)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .scaledControlSize(.small)
            .padding(.horizontal, 9)
            .padding(.bottom, 4)
            .help(store.menuLevel.help)
            if areas.isEmpty {
                Label("Nothing to clean", systemImage: "checkmark.circle")
                    .textStyle(.callout)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 6)
            }
            ForEach(shown) { a in
                row(id: a.id, symbol: a.bucket.symbol, color: a.bucket.swiftColor, title: a.title,
                    detail: a.shortNote, bytes: a.reclaim, open: { onOpen(a) })
                    .help(a.note)
                    .contextMenu { menu(ids: [a.id], items: a.items, open: { onOpen(a) }) }
            }
            if !rest.isEmpty {
                row(id: Self.restKey, symbol: "ellipsis.circle", color: .secondary,
                    title: String(localized: "\(rest.count) more"),
                    detail: rest.prefix(3).map(\.group).joined(separator: ", "), bytes: restBytes, open: onOpenAll)
                    .contextMenu { menu(ids: Set(rest.map(\.id)), items: rest.flatMap(\.items), open: onOpenAll) }
            }
        }
    }

    @ViewBuilder
    private func menu(ids: Set<String>, items: [Item], open: @escaping () -> Void) -> some View {
        Button("Clean Only This…") { onReview(ids) }
            .disabled(disabled)
        Button("Show in Poo", action: open)
        let paths = items.filter { !$0.isVirtual }.map { URL(fileURLWithPath: $0.path) }
        Button("Reveal in Finder") { NSWorkspace.shared.activateFileViewerSelecting(paths) }
            .disabled(paths.isEmpty)
        Divider()
        Button("Copy Paths") {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(paths.map(\.path).joined(separator: "\n"), forType: .string)
        }
        .disabled(paths.isEmpty)
    }

    private func row(id: String, symbol: String, color: Color, title: String, detail: String, bytes: UInt64,
                     open: @escaping () -> Void) -> some View {
        let on = !store.menuExcludedAreas.contains(id)
        return HStack(spacing: 4) {
            Button {
                if on { store.menuExcludedAreas.insert(id) } else { store.menuExcludedAreas.remove(id) }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: on ? "checkmark.square.fill" : "square")
                        .foregroundStyle(on ? Color.accentColor : Color.secondary)
                        .textStyle(.body)
                    Image(systemName: symbol)
                        .foregroundStyle(color)
                        .frame(width: 18)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(title).lineLimit(1)
                        Text(detail).textStyle(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer(minLength: 6)
                    Text(Fmt.bytes(bytes))
                        .monospacedDigit()
                        .foregroundStyle(on ? .primary : .secondary)
                        .contentTransition(.numericText())
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(on ? .isSelected : [])
            .accessibilityLabel("\(title), \(Fmt.bytes(bytes))")
            Button(action: open) {
                Image(systemName: "chevron.right")
                    .textStyle(.caption, weight: .semibold)
                    .foregroundStyle(.tertiary)
                    .frame(width: 16, height: 24)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Show in Poo")
            .accessibilityLabel("Show \(title) in Poo")
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 4)
        .modifier(HoverRow())
    }
}

/// The hover highlight of the panel's rows.
struct HoverRow: ViewModifier {
    @State private var hovering = false

    func body(content: Content) -> some View {
        content
            .background(RoundedRectangle(cornerRadius: 6).fill(Color.primary.opacity(hovering ? 0.07 : 0)))
            .onHover { hovering = $0 }
    }
}

// MARK: - Usage

/// The apps using the most memory, CPU, GPU or energy right now.
struct UsageList: View {
    var monitor: SystemMonitor
    /// How many apps to list; fewer when the AI limits also need room.
    var limit = 5
    @AppStorage("menuUsageMetric") private var metricRaw = SystemMonitor.Metric.memory.rawValue

    var body: some View {
        let metric = SystemMonitor.Metric(rawValue: metricRaw) ?? .memory
        let top = monitor.top(metric, limit: limit)
        let peak = max(top.first?.value(metric) ?? 0, 0.0001)
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Usage").textStyle(.subheadline, weight: .semibold)
                Spacer()
                Picker("Usage", selection: $metricRaw) {
                    ForEach(SystemMonitor.Metric.allCases) { m in
                        Text(m.label).tag(m.rawValue)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .scaledControlSize(.small)
                .fixedSize()
            }
            .padding(.horizontal, 9)
            ClosingSuggestions(advisor: ProcessAdvisor.shared, monitor: monitor)
            VStack(spacing: 1) {
                if top.isEmpty {
                    Text(monitor.apps.isEmpty ? "Measuring…" : "Nothing busy right now")
                        .textStyle(.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, minHeight: 30)
                }
                ForEach(top) { a in
                    HStack(spacing: 8) {
                        Image(nsImage: AppIcons.icon(a))
                            .resizable()
                            .frame(width: 18, height: 18)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(verbatim: a.name).lineLimit(1).truncationMode(.middle)
                            GeometryReader { g in
                                Capsule().fill(Color.accentColor.opacity(0.55))
                                    .frame(width: max(2, g.size.width * a.value(metric) / peak))
                            }
                            .frame(height: 3)
                        }
                        Spacer(minLength: 6)
                        Text(verbatim: Self.format(a, metric))
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                    }
                    .padding(.horizontal, 9)
                    .padding(.vertical, 3)
                    .help(a.bundlePath ?? a.name)
                }
            }
        }
    }

    static func format(_ a: SystemMonitor.AppUsage, _ m: SystemMonitor.Metric) -> String {
        switch m {
        case .memory: return Fmt.bytes(a.memory)
        case .cpu: return String(format: "%.1f%%", a.cpu)
        case .gpu: return String(format: "%.1f%%", a.gpu)
        case .energy: return a.watts >= 1 ? String(format: "%.1f W", a.watts) : String(format: "%.0f mW", a.watts * 1000)
        }
    }
}
