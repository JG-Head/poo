import AppKit
import SwiftUI

@main
struct PooApp: App {
    @State private var store: Store
    @State private var updater: Updater
    @State private var nav = Navigation()
    @AppStorage("showInMenuBar") private var showInMenuBar = true
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    init() {
        NotifyCommand.runIfAsked()
        let store = Store()
        let updater = Updater()
        // A downloaded update relaunches Poo only while nothing scans or cleans, the
        // low-disk guard included, whether or not the panel was ever opened.
        updater.isIdle = { [weak store] in store?.isIdle ?? true }
        _store = State(initialValue: store)
        _updater = State(initialValue: updater)
    }

    var body: some Scene {
        MenuBarExtra(isInserted: $showInMenuBar) {
            MenuBarView()
                .environment(store)
                .environment(updater)
                .environment(nav)
                .appTextSize()
        } label: {
            MenuBarLabel(store: store)
        }
        .menuBarExtraStyle(.window)

        Window(Text(verbatim: "Poo"), id: "main") {
            MainWindow()
                .environment(store)
                .environment(updater)
                .environment(nav)
                .appTextSize()
                .frame(minWidth: 900, minHeight: 560)
                .onAppear { NSApp.setActivationPolicy(.regular) }
                .onDisappear { AppDelegate.updateActivationPolicy(windowOpen: false) }
        }
        .defaultSize(width: 1120, height: 740)
        .commands {
            PooCommands(store: store, updater: updater, nav: nav, delegate: delegate)
        }

        Window("Set Up Poo", id: "onboarding") {
            OnboardingView()
                .environment(store)
                .environment(nav)
                .environment(updater)
                .appTextSize()
        }
        .windowResizability(.contentSize)
        .windowStyle(.hiddenTitleBar)

        // `Poo --preview-menu` shows the menu bar panel in a window (screenshots, debugging).
        Window(Text(verbatim: "Poo Menu"), id: "menu-preview") {
            MenuBarView()
                .environment(store)
                .environment(updater)
                .environment(nav)
                .appTextSize()
        }
        .windowResizability(.contentSize)
        .commandsRemoved()

        // `Poo --preview-confirm` shows the review sheet for the `stale` plan in a window (screenshots).
        Window(Text(verbatim: "Poo Review"), id: "confirm-preview") {
            CleanConfirmView(planID: "stale", free: nil)
                .environment(store)
                .appTextSize()
        }
        .windowResizability(.contentSize)
        .commandsRemoved()

        // `Poo --preview-cleaning` runs the stale plan as a dry run (nothing is deleted) to show
        // the progress UI; `--preview-cleaning=fake` simulates it without calling the CLI.
        Window(Text(verbatim: "Poo Cleaning"), id: "cleaning-preview") {
            CleaningPreview()
                .environment(store)
                .appTextSize()
        }
        .windowResizability(.contentSize)
        .commandsRemoved()

        Settings {
            SettingsView()
                .environment(store)
                .environment(updater)
                .scaledFrame(width: 720, height: 520)
                .appTextSize()
        }
    }
}

/// Menu bar commands isolated in their own `Commands` struct so changes to `store` or `nav`
/// never invalidate `PooApp.body` (which would rebuild the scene graph and re-instantiate
/// closed window views such as `OnboardingView`).
private struct PooCommands: Commands {
    var store: Store
    var updater: Updater
    var nav: Navigation
    var delegate: AppDelegate
    @AppStorage(TextSize.key) private var textSize = TextSize.standard.rawValue

    var body: some Commands {
        CommandGroup(replacing: .appInfo) {
            Button("About Poo") { AboutPanel.show() }
        }
        CommandGroup(after: .appInfo) {
            Button("Check for Updates…") { updater.checkForUpdates() }
                .disabled(!updater.enabled || !updater.canCheck)
            Button("Set Up Poo…") { delegate.show("onboarding", title: String(localized: "Set Up Poo")) }
            Button("Install Command-Line Tool…") { CommandLineTool.install() }
        }
        CommandGroup(before: .toolbar) {
            Button("Refresh") {
                if nav.section == .map { nav.mapRefreshes += 1 } else { Task { await store.scan() } }
            }
                .keyboardShortcut("r")
                .disabled(store.scanning && nav.section != .map)
            Button("Rescan Everything") { Task { await store.scan(full: true) } }
                .keyboardShortcut("r", modifiers: [.command, .shift])
                .disabled(store.scanning)
            Divider()
            let size = TextSize(rawValue: textSize) ?? .standard
            Button("Make Text Bigger") { size.step(1).map(TextSize.set) }
                .keyboardShortcut("+")
                .disabled(size.step(1) == nil)
            Button("Make Text Smaller") { size.step(-1).map(TextSize.set) }
                .keyboardShortcut("-")
                .disabled(size.step(-1) == nil)
            Button("Actual Size") { TextSize.set(.standard) }
                .keyboardShortcut("0")
                .disabled(size == .standard)
            Divider()
        }
        CommandGroup(replacing: .help) {
            Button("Poo on GitHub") { NSWorkspace.shared.open(AboutPanel.github) }
            Button("Report a Problem…") { ProblemReport.start() }
                .disabled(ProblemReport.state.open)
        }
        CommandGroup(after: .textEditing) {
            Button("Find") { AppDelegate.focusToolbarSearch() }
                .keyboardShortcut("f")
        }
        CommandGroup(before: .sidebar) {
            ForEach(Array(Navigation.menuSections.enumerated()), id: \.offset) { idx, s in
                Button(s.title) { go(s.section) }
                    .keyboardShortcut(Navigation.shortcut(idx))
            }
            Divider()
            Button(nav.inspector ? "Hide Inspector" : "Show Inspector") {
                go(.browse)
                nav.inspector.toggle()
            }
            .keyboardShortcut("i", modifiers: [.command, .option])
            Divider()
        }
        CommandMenu("Clean") {
            let notInUse = store.notInUse
            Button("Clean Not in Use…") { nav.review(plan: "stale"); delegate.show("main", title: "Poo") }
                .keyboardShortcut("k", modifiers: [.command, .shift])
                .disabled(notInUse.isEmpty || store.busy)
            Button("Clean Selection…") { nav.review(items: store.selectedItems); delegate.show("main", title: "Poo") }
                .keyboardShortcut(.delete, modifiers: .command)
                .disabled(store.selection.isEmpty || store.busy)
            Divider()
            Button("Select All Not in Use") { store.select(notInUse, true) }
                .keyboardShortcut("a", modifiers: [.command, .option])
                .disabled(notInUse.isEmpty)
            Button("Deselect All") { store.select(store.selectedItems, false) }
                .keyboardShortcut("a", modifiers: [.command, .shift])
                .disabled(store.selection.isEmpty)
            Divider()
            Menu("Bigger Cleanups") {
                ForEach(store.biggerPlans) { p in
                    Button("\(p.displayName) · \(Fmt.bytes(p.bytes))…") { nav.review(plan: p.id); delegate.show("main", title: "Poo") }
                        .disabled(p.count == 0)
                }
                Divider()
                ForEach([10, 20, 50, 100], id: \.self) { gb in
                    Button("Free up to \(gb) GB…") {
                        nav.review(plan: "emergency", free: UInt64(gb) * 1_000_000_000)
                        delegate.show("main", title: "Poo")
                    }
                }
            }
            .disabled(!store.hasReport || store.busy)
        }
    }

    private func go(_ section: Navigation.Section) {
        nav.section = section
        delegate.show("main", title: "Poo")
    }
}

/// Which section the main window shows; the menu bar can deep-link into it.
@Observable
final class Navigation {
    var section: Section? = .overview
    /// Browse filters live here so other views can deep-link into Browse.
    var browse = BrowseFilter()
    /// The review sheet the main window shows (a plan or a hand-picked selection).
    var review: Review?

    struct Review: Identifiable {
        let id = UUID()
        var planID: String?
        var free: UInt64?
        var items: [Item]?
        /// Preselected clean mode, for selections the user already reviewed item by item.
        var mode: CleanMode?
    }

    func review(items: [Item], mode: CleanMode? = nil) {
        guard !items.isEmpty else { return }
        review = Review(items: items, mode: mode)
    }

    func review(plan: String, free: UInt64? = nil) {
        review = Review(planID: plan, free: free)
    }

    /// Browse's inspector, so the View menu can toggle it.
    var inspector = false

    enum Section: Hashable {
        case overview
        case map
        case browse
        case projects
        case worktrees
        case elsewhere
        case backups
        case downloads
        case apps
        case files
        case bucket(String)
    }

    /// Counts ⌘R on the Disk Map, which measures the level on screen instead of scanning.
    var mapRefreshes = 0

    /// ⌘1… for the fixed sections. The Disk Map has none: there are more sections than digits,
    /// and ⌘0 is the text's actual size.
    static func shortcut(_ index: Int) -> KeyboardShortcut? {
        let numbered = menuSections.filter { $0.section != .map }.map(\.section)
        return numbered.firstIndex(of: menuSections[index].section).map { KeyboardShortcut(KeyEquivalent(Character("\($0 + 1)"))) }
    }

    /// The fixed sidebar sections, in order.
    static let menuSections: [(title: String, symbol: String, section: Section)] = [
        (String(localized: "Overview"), "gauge.with.dots.needle.33percent", .overview),
        (String(localized: "Disk Map"), "rectangle.split.2x2", .map),
        (String(localized: "Browse"), "list.bullet.indent", .browse),
        (String(localized: "Projects"), "folder", .projects),
        (String(localized: "Worktrees"), "arrow.triangle.branch", .worktrees),
        (String(localized: "Big Downloads"), "arrow.down.circle", .downloads),
        (String(localized: "Unused Apps"), "square.grid.2x2", .apps),
        (String(localized: "Large Files"), "doc.on.doc", .files),
        (String(localized: "Elsewhere"), "macbook", .elsewhere),
        (String(localized: "Backups"), "archivebox", .backups),
    ]

    /// Opens Browse narrowed to a bucket, group or status.
    func browse(bucket: String? = nil, group: String? = nil, statuses: Set<ItemStatus> = []) {
        browse.bucket = bucket
        browse.group = group
        browse.statuses = statuses
        browse.query = ""
        section = .browse
    }
}

struct BrowseFilter: Equatable {
    enum Grouping: String, CaseIterable, Identifiable {
        case type, project, status, none
        var id: String { rawValue }
        var label: String {
            switch self {
            case .type: return String(localized: "Type")
            case .project: return String(localized: "Project")
            case .status: return String(localized: "Status")
            case .none: return String(localized: "None")
            }
        }
    }

    enum Sorting: String, CaseIterable, Identifiable {
        case size, lastUsed, name
        var id: String { rawValue }
        var label: String {
            switch self {
            case .size: return String(localized: "Size")
            case .lastUsed: return String(localized: "Last used")
            case .name: return String(localized: "Name")
            }
        }
    }

    var grouping: Grouping = .type
    var sorting: Sorting = .size
    var query = ""
    var statuses: Set<ItemStatus> = []
    var bucket: String?
    var group: String?
}

/// Launch flow and Dock/menu bar behavior. Works whether or not the menu bar icon exists.
final class AppDelegate: NSObject, NSApplicationDelegate {
    /// Set by the first SwiftUI view that appears; opens a window scene by id.
    var open: ((String) -> Void)?
    /// `--preview-section=…`, applied by the main window when it appears.
    var previewSection: String?
    static weak var shared: AppDelegate?

    override init() {
        super.init()
        Self.shared = self
    }

    func show(_ id: String, title: String) {
        if let open { open(id) } else { Self.openFromWindowMenu(title) }
    }

    static var showInMenuBar: Bool {
        let d = UserDefaults.standard
        return d.object(forKey: "showInMenuBar") == nil ? true : d.bool(forKey: "showInMenuBar")
    }

    static func updateActivationPolicy(windowOpen: Bool) {
        NSApp.setActivationPolicy(showInMenuBar && !windowOpen ? .accessory : .regular)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        Self.updateActivationPolicy(windowOpen: false)
        // Screenshots: put each window once on the sharpest screen (2x on any desk setup),
        // at POO_SHOTS_SIZE for the main window.
        if ProcessInfo.processInfo.environment["POO_SHOTS_RETINA"] != nil {
            var placed = Set<ObjectIdentifier>()
            NotificationCenter.default.addObserver(forName: NSWindow.didUpdateNotification, object: nil, queue: .main) { n in
                guard let w = n.object as? NSWindow, w.isVisible, w.styleMask.contains(.titled), !placed.contains(ObjectIdentifier(w)),
                      let s = NSScreen.screens.max(by: { $0.backingScaleFactor < $1.backingScaleFactor }) else { return }
                placed.insert(ObjectIdentifier(w))
                let v = s.visibleFrame
                var size = w.frame.size
                if w.title != "Poo Menu", w.title != "Poo Cleaning", w.title != "Poo Review",
                   let wh = ProcessInfo.processInfo.environment["POO_SHOTS_SIZE"]?.split(separator: " ").compactMap({ Double($0) }), wh.count == 2 {
                    size = NSSize(width: wh[0], height: wh[1])
                }
                w.setFrame(NSRect(x: v.midX - size.width / 2, y: v.midY - size.height / 2, width: size.width, height: size.height), display: true)
                NSApp.activate()
                w.makeKeyAndOrderFront(nil)
            }
        }
        // Without the menu bar icon nothing else triggers the launch flow, so open the main
        // window through the Window menu item SwiftUI made for it.
        if !Self.showInMenuBar {
            DispatchQueue.main.async { [weak self] in
                if self?.open == nil { Self.openFromWindowMenu(Onboarding.isDone ? "Poo" : String(localized: "Set Up Poo")) }
            }
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        if !hasVisibleWindows {
            if let open { open("main") } else { Self.openFromWindowMenu("Poo") }
        }
        return true
    }

    /// ⌘F: focus the toolbar search field of the key window (Browse).
    static func focusToolbarSearch() {
        guard let window = NSApp.keyWindow ?? NSApp.mainWindow else { return }
        if let item = window.toolbar?.items.compactMap({ $0 as? NSSearchToolbarItem }).first {
            item.beginSearchInteraction()
        } else if let field = findSearchField(in: window.contentView?.superview) {
            window.makeFirstResponder(field)
        }
    }

    private static func findSearchField(in view: NSView?) -> NSSearchField? {
        guard let view else { return nil }
        if let f = view as? NSSearchField { return f }
        for v in view.subviews { if let f = findSearchField(in: v) { return f } }
        return nil
    }

    static func openFromWindowMenu(_ title: String) {
        guard let items = NSApp.mainMenu?.items.flatMap({ $0.submenu?.items ?? [] }),
              let item = items.first(where: { $0.title == title }), let action = item.action else { return }
        NSApp.sendAction(action, to: item.target, from: item)
        NSApp.activate(ignoringOtherApps: true)
    }
}

/// Runs the launch flow once, from whichever view appears first.
enum LaunchFlow {
    @MainActor private static var ran = false

    @MainActor static func run(_ openWindow: OpenWindowAction) {
        AppDelegate.shared?.open = { id in openWindow(id: id); NSApp.activate(ignoringOtherApps: true) }
        guard !ran else { return }
        ran = true
        let args = CommandLine.arguments
        // Screenshot helpers: --dark, --preview-section=browse, --preview-settings=menubar.
        if args.contains("--dark") { NSApp.appearance = NSAppearance(named: .darkAqua) }
        if let tab = args.first(where: { $0.hasPrefix("--preview-settings=") })?.split(separator: "=").last {
            UserDefaults.standard.set(String(tab), forKey: "settingsTab")
        }
        if let sec = args.first(where: { $0.hasPrefix("--preview-section=") })?.split(separator: "=").last {
            AppDelegate.shared?.previewSection = String(sec)
        }
        if args.contains("--preview-menu") { openWindow(id: "menu-preview") }
        if args.contains("--preview-confirm") { openWindow(id: "confirm-preview") }
        if args.contains(where: { $0.hasPrefix("--preview-cleaning") }) { openWindow(id: "cleaning-preview") }
        if !Onboarding.isDone {
            openWindow(id: "onboarding")
        }
        // Relaunched by a background update: come back as it was, without taking focus
        // from whatever you are doing.
        let afterUpdate = UserDefaults.standard.string(forKey: Updater.relaunchKey)
        UserDefaults.standard.removeObject(forKey: Updater.relaunchKey)
        if Onboarding.isDone, args.contains("--window") || !AppDelegate.showInMenuBar || afterUpdate == "window" {
            openWindow(id: "main")
        }
        if afterUpdate == nil { NSApp.activate(ignoringOtherApps: true) }
    }
}

struct MenuBarLabel: View {
    var store: Store
    /// In Settings: draw only, don't run the launch flow.
    var preview = false
    @Environment(\.openWindow) private var openWindow
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        let cfg = store.menubar
        let warn = store.menubarWarns
        let disk = store.disk
        let text: String = {
            guard let disk else { return "" }
            let notInUse = cfg.shows(.not_in_use) ? store.notInUseBytes : 0
            return cfg.text(disk: disk, notInUseBytes: notInUse)
        }()
        let symbol = store.busy ? "wind" : warn ? "exclamationmark.triangle.fill" : "internaldrive"
        Group {
            // The status item lays out a separate image and title with its own wide gap, so icon
            // and text are drawn as one image: a template that follows the menu bar's colour, or
            // all orange when low on space.
            if !text.isEmpty, let image = Self.render(symbol: cfg.shows(.icon) ? symbol : nil, text: text, warn: warn) {
                Image(nsImage: image).renderingMode(warn ? .original : .template)
            } else {
                Image(systemName: symbol)
            }
        }
        .accessibilityLabel(disk.map { "Poo, \(Fmt.bytes($0.free)) free" } ?? "Poo")
        .help(warn ? "Low on space" : "")
        .task {
            guard !preview else { return }
            LaunchFlow.run(openWindow)
            if CommandLine.arguments.contains(where: { $0.hasPrefix("--preview-settings=") }) {
                try? await Task.sleep(for: .milliseconds(300))
                openSettings()
            }
        }
    }

    private struct RenderKey: Hashable {
        var symbol: String?
        var text: String
        var warn: Bool
        var scale: CGFloat
    }

    @MainActor
    private static var renderCache: [RenderKey: NSImage] = [:]

    @MainActor
    static func render(symbol: String?, text: String, warn: Bool) -> NSImage? {
        let scale = NSScreen.main?.backingScaleFactor ?? 2
        let key = RenderKey(symbol: symbol, text: text, warn: warn, scale: scale)
        if let cached = renderCache[key] { return cached }
        let font = NSFont.menuBarFont(ofSize: 0)
        let label = HStack(spacing: 4) {
            if let symbol { Image(systemName: symbol) }
            Text(verbatim: text).monospacedDigit()
        }
        .font(Font(font))
        .foregroundStyle(warn ? Color.orange : Color.black)
        .fixedSize()
        let renderer = ImageRenderer(content: label)
        renderer.scale = scale
        guard let image = renderer.nsImage else { return nil }
        image.isTemplate = !warn
        if renderCache.count >= 8 { renderCache.removeAll(keepingCapacity: true) }
        renderCache[key] = image
        return image
    }
}
