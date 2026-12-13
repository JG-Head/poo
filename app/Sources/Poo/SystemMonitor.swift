import AppKit
import Darwin
import IOKit
import IOKit.ps
import SwiftUI

/// Live system load for the menu bar panel: memory, CPU, GPU and battery, plus the apps that
/// use the most of each. It samples only while the panel is open, a few times a second at most,
/// with plain kernel and IOKit reads (no helper, no root): processes of other users are skipped.
@MainActor
@Observable
final class SystemMonitor {
    enum Metric: String, CaseIterable, Identifiable {
        case memory, cpu, gpu, energy
        var id: String { rawValue }
        var label: String {
            switch self {
            case .memory: return String(localized: "Memory")
            case .cpu: return String(localized: "CPU")
            case .gpu: return String(localized: "GPU")
            case .energy: return String(localized: "Energy")
            }
        }
        var symbol: String {
            switch self {
            case .memory: return "memorychip"
            case .cpu: return "cpu"
            case .gpu: return "cube.transparent"
            case .energy: return "bolt"
            }
        }
    }

    struct Battery: Equatable {
        var percent: Int
        var charging: Bool
        var onAC: Bool
        /// Minutes left on battery, when macOS has an estimate.
        var minutesLeft: Int?
    }

    /// One app (or command-line tool), its helpers added in.
    struct AppUsage: Identifiable, Equatable {
        var id: String
        var name: String
        /// The .app bundle, for its icon; nil for a command-line tool.
        var bundlePath: String?
        var memory: UInt64 = 0
        /// Percent of one core, like Activity Monitor (can pass 100).
        var cpu: Double = 0
        /// Percent of the GPU's time.
        var gpu: Double = 0
        /// Watts, from the energy macOS bills to the process.
        var watts: Double = 0

        /// The id of the row that adds up macOS's own processes.
        static let macOS = "macOS"

        func value(_ m: Metric) -> Double {
            switch m {
            case .memory: return Double(memory)
            case .cpu: return cpu
            case .gpu: return gpu
            case .energy: return watts
            }
        }
    }

    private(set) var memoryUsed: UInt64 = 0
    let memoryTotal = ProcessInfo.processInfo.physicalMemory
    /// 0...1 across all cores; nil until two samples exist.
    private(set) var cpu: Double?
    /// 0...1; nil when the GPU reports nothing.
    private(set) var gpu: Double?
    private(set) var battery: Battery?
    private(set) var apps: [AppUsage] = []

    var memoryFraction: Double { memoryTotal > 0 ? min(Double(memoryUsed) / Double(memoryTotal), 1) : 0 }

    /// The apps using the most of a metric, biggest first.
    func top(_ m: Metric, limit: Int = 5) -> [AppUsage] {
        Array(apps.filter { $0.value(m) > Self.floor(m) }.sorted { $0.value(m) > $1.value(m) }.prefix(limit))
    }

    /// Below this an app is idle for that metric and not listed.
    private static func floor(_ m: Metric) -> Double {
        switch m {
        case .memory: return 1_000_000
        case .cpu: return 0.1
        case .gpu: return 0.1
        case .energy: return 0.01
        }
    }

    private var sampler = Sampler()
    private var loop: Task<Void, Never>?
    private var users = 0

    /// Starts sampling while a panel shows; each `start` needs a `stop`.
    func start() {
        users += 1
        guard loop == nil else { return }
        loop = Task { [weak self] in
            while !Task.isCancelled {
                await self?.tick()
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    func stop() {
        users = max(users - 1, 0)
        guard users == 0 else { return }
        loop?.cancel()
        loop = nil
    }

    private func tick() async {
        let s = sampler
        let snap = await Task.detached(priority: .utility) { s.sample() }.value
        // Assign only what changed: every assignment redraws the views that read it.
        if memoryUsed != snap.memoryUsed { memoryUsed = snap.memoryUsed }
        if cpu != snap.cpu { cpu = snap.cpu }
        if gpu != snap.gpu { gpu = snap.gpu }
        if battery != snap.battery { battery = snap.battery }
        if let a = snap.apps, a != apps { apps = a }
    }
}

// MARK: - Sampling

/// Reads the counters and keeps the previous ones to turn totals into rates.
/// Only the monitor's loop calls it, one sample at a time.
private final class Sampler: @unchecked Sendable {
    struct Snapshot: Sendable {
        var memoryUsed: UInt64
        var cpu: Double?
        var gpu: Double?
        var battery: SystemMonitor.Battery?
        var apps: [SystemMonitor.AppUsage]?
    }

    private struct Proc { var cpuTicks: UInt64; var energy: UInt64; var gpuNs: UInt64 }

    private var lastCPU: (busy: UInt64, total: UInt64)?
    private var lastProcs: [pid_t: Proc] = [:]
    private var lastTime: UInt64 = 0
    private let timebase: (numer: UInt64, denom: UInt64) = {
        var tb = mach_timebase_info()
        mach_timebase_info(&tb)
        return (UInt64(tb.numer), UInt64(max(tb.denom, 1)))
    }()

    func sample() -> Snapshot {
        Snapshot(memoryUsed: Self.memoryUsed(), cpu: cpuLoad(), gpu: Self.gpuUtilization(),
                 battery: Self.battery(), apps: processes())
    }

    /// What Activity Monitor calls Memory Used: app memory, wired and compressed.
    static func memoryUsed() -> UInt64 {
        var page: vm_size_t = 0
        host_page_size(mach_host_self(), &page)
        var vm = vm_statistics64()
        var count = mach_msg_type_number_t(MemoryLayout<vm_statistics64_data_t>.size / MemoryLayout<integer_t>.size)
        let r = withUnsafeMutablePointer(to: &vm) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                host_statistics64(mach_host_self(), HOST_VM_INFO64, $0, &count)
            }
        }
        guard r == KERN_SUCCESS else { return 0 }
        let app = UInt64(vm.internal_page_count) &- min(UInt64(vm.purgeable_count), UInt64(vm.internal_page_count))
        return (app + UInt64(vm.wire_count) + UInt64(vm.compressor_page_count)) * UInt64(page)
    }

    private func cpuLoad() -> Double? {
        var info = host_cpu_load_info()
        var count = mach_msg_type_number_t(MemoryLayout<host_cpu_load_info_data_t>.size / MemoryLayout<integer_t>.size)
        let r = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                host_statistics(mach_host_self(), HOST_CPU_LOAD_INFO, $0, &count)
            }
        }
        guard r == KERN_SUCCESS else { return nil }
        let t = info.cpu_ticks
        let user = UInt64(t.0), system = UInt64(t.1), idle = UInt64(t.2), nice = UInt64(t.3)
        let busy = user + system + nice, total = busy + idle
        defer { lastCPU = (busy, total) }
        guard let last = lastCPU, total > last.total else { return nil }
        return min(Double(busy &- last.busy) / Double(total - last.total), 1)
    }

    /// The busiest GPU's utilization, as the driver reports it.
    static func gpuUtilization() -> Double? {
        var best: Double?
        forEachAccelerator { gpu in
            guard let stats = IORegistryEntryCreateCFProperty(gpu, "PerformanceStatistics" as CFString, kCFAllocatorDefault, 0)?
                .takeRetainedValue() as? [String: Any],
                  let pct = (stats["Device Utilization %"] ?? stats["GPU Activity(%)"]) as? NSNumber else { return }
            best = max(best ?? 0, min(pct.doubleValue / 100, 1))
        }
        return best
    }

    static func battery() -> SystemMonitor.Battery? {
        guard let info = IOPSCopyPowerSourcesInfo()?.takeRetainedValue(),
              let list = IOPSCopyPowerSourcesList(info)?.takeRetainedValue() as? [CFTypeRef] else { return nil }
        for src in list {
            guard let d = IOPSGetPowerSourceDescription(info, src)?.takeUnretainedValue() as? [String: Any],
                  (d[kIOPSTypeKey] as? String) == kIOPSInternalBatteryType,
                  let cur = d[kIOPSCurrentCapacityKey] as? Int else { continue }
            let max = (d[kIOPSMaxCapacityKey] as? Int).flatMap { $0 > 0 ? $0 : nil } ?? 100
            let left = d[kIOPSTimeToEmptyKey] as? Int
            return SystemMonitor.Battery(
                percent: Int((Double(cur) / Double(max) * 100).rounded()),
                charging: d[kIOPSIsChargingKey] as? Bool ?? false,
                onAC: (d[kIOPSPowerSourceStateKey] as? String) == kIOPSACPowerValue,
                minutesLeft: left.flatMap { $0 > 0 ? $0 : nil })
        }
        return nil
    }

    /// Per-process memory, CPU, energy and GPU time, added up per app bundle.
    private func processes() -> [SystemMonitor.AppUsage]? {
        let now = mach_absolute_time()
        let elapsedNs = Double((now &- lastTime) * timebase.numer / timebase.denom)
        let first = lastTime == 0
        lastTime = now

        let gpuTimes = Self.gpuTimeByPid()
        let n = proc_listallpids(nil, 0)
        guard n > 0 else { return nil }
        var pids = [pid_t](repeating: 0, count: Int(n) + 32)
        let got = Int(proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.size)))
        var path = [CChar](repeating: 0, count: Int(MAXPATHLEN) * 4)
        var procs: [pid_t: Proc] = [:]
        var apps: [String: SystemMonitor.AppUsage] = [:]

        for pid in pids.prefix(max(got, 0)) where pid > 0 {
            guard proc_pidpath(pid, &path, UInt32(path.count)) > 0 else { continue }
            var ri = rusage_info_v4()
            // Other users' processes (root daemons, WindowServer) can't be read; their GPU time still counts.
            let readable = withUnsafeMutablePointer(to: &ri) {
                $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V4, $0) }
            } == 0
            let gpuNs = gpuTimes[pid] ?? 0
            guard readable || gpuNs > 0 else { continue }
            let p = Proc(cpuTicks: ri.ri_user_time + ri.ri_system_time, energy: ri.ri_billed_energy, gpuNs: gpuNs)
            procs[pid] = p
            let (key, name, bundle) = Self.owner(String(cString: path))
            var a = apps[key] ?? SystemMonitor.AppUsage(id: key, name: name, bundlePath: bundle)
            a.memory += ri.ri_phys_footprint
            if !first, elapsedNs > 0, let old = lastProcs[pid] {
                let cpuNs = Double((p.cpuTicks &- min(old.cpuTicks, p.cpuTicks)) * timebase.numer / timebase.denom)
                a.cpu += cpuNs / elapsedNs * 100
                a.watts += Double(p.energy &- min(old.energy, p.energy)) / elapsedNs // nJ per ns = W
                a.gpu += min(Double(p.gpuNs &- min(old.gpuNs, p.gpuNs)) / elapsedNs * 100, 100)
            }
            apps[key] = a
        }
        lastProcs = procs
        return Array(apps.values)
    }

    /// macOS's own daemons and services, shown together as one "macOS" row.
    private static let systemPrefixes = ["/System/", "/usr/libexec/", "/usr/sbin/", "/sbin/", "/Library/Apple/"]

    /// Groups a process under the outermost app bundle in its path, so helpers count for
    /// their app; macOS's own processes count as one; anything else is its own command-line tool.
    static func owner(_ path: String) -> (key: String, name: String, bundle: String?) {
        if let r = path.range(of: ".app/") {
            let bundle = String(path[..<r.lowerBound]) + ".app"
            let name = (bundle as NSString).lastPathComponent.replacingOccurrences(of: ".app", with: "")
            return (bundle, name, bundle)
        }
        if systemPrefixes.contains(where: path.hasPrefix) { return (SystemMonitor.AppUsage.macOS, "macOS", nil) }
        let name = (path as NSString).lastPathComponent
        return (name, name, nil)
    }

    /// GPU time each process has used so far, from the accelerator's user clients.
    static func gpuTimeByPid() -> [pid_t: UInt64] {
        var out: [pid_t: UInt64] = [:]
        forEachAccelerator { gpu in
            var it: io_iterator_t = 0
            guard IORegistryEntryGetChildIterator(gpu, kIOServicePlane, &it) == KERN_SUCCESS else { return }
            defer { IOObjectRelease(it) }
            var child = IOIteratorNext(it)
            while child != 0 {
                defer { IOObjectRelease(child); child = IOIteratorNext(it) }
                guard let creator = IORegistryEntryCreateCFProperty(child, "IOUserClientCreator" as CFString, kCFAllocatorDefault, 0)?
                    .takeRetainedValue() as? String,
                      let usage = IORegistryEntryCreateCFProperty(child, "AppUsage" as CFString, kCFAllocatorDefault, 0)?
                    .takeRetainedValue() as? [[String: Any]],
                      let pid = creator.split(separator: ",").first.flatMap({ pid_t($0.replacingOccurrences(of: "pid ", with: "")) })
                else { continue }
                let ns = usage.reduce(UInt64(0)) { $0 + ((($1["accumulatedGPUTime"]) as? NSNumber)?.uint64Value ?? 0) }
                out[pid, default: 0] += ns
            }
        }
        return out
    }

    private static func forEachAccelerator(_ body: (io_registry_entry_t) -> Void) {
        var it: io_iterator_t = 0
        guard IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching("IOAccelerator"), &it) == KERN_SUCCESS else { return }
        defer { IOObjectRelease(it) }
        var e = IOIteratorNext(it)
        while e != 0 {
            body(e)
            IOObjectRelease(e)
            e = IOIteratorNext(it)
        }
    }
}

/// App icons, cached: the usage list redraws every couple of seconds.
@MainActor
enum AppIcons {
    private static var cache: [String: NSImage] = [:]

    static func icon(_ app: SystemMonitor.AppUsage) -> NSImage {
        let key = app.id == SystemMonitor.AppUsage.macOS ? app.id : app.bundlePath ?? ""
        if let i = cache[key] { return i }
        let i = app.id == SystemMonitor.AppUsage.macOS ? NSImage(named: NSImage.computerName) ?? NSImage()
            : app.bundlePath.map { NSWorkspace.shared.icon(forFile: $0) } ?? NSWorkspace.shared.icon(for: .unixExecutable)
        cache[key] = i
        return i
    }
}
