import Foundation
import UserNotifications

/// `Poo --notify <title> <body>`: the CLI runs the app's binary this way to post a note from
/// a hook or a scheduled clean, so macOS shows it with Poo's icon (osascript shows Script
/// Editor's). It posts and exits before any scene starts, whether or not Poo is open.
///
/// Exit status: 0 posted, 2 notifications for Poo are off, 3 no answer in time, 1 bad use.
enum NotifyCommand {
    static func runIfAsked() {
        let args = CommandLine.arguments
        guard let i = args.firstIndex(of: "--notify") else { return }
        guard args.count > i + 2, Bundle.main.bundleIdentifier != nil else { exit(1) }
        exit(post(title: args[i + 1], body: args[i + 2]))
    }

    private static func post(title: String, body: String) -> Int32 {
        let center = UNUserNotificationCenter.current()
        let done = DispatchSemaphore(value: 0)
        var status: Int32 = 3
        center.requestAuthorization(options: [.alert, .sound]) { granted, _ in
            guard granted else {
                status = 2
                done.signal()
                return
            }
            let content = UNMutableNotificationContent()
            content.title = title
            content.body = body
            center.add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)) { error in
                status = error == nil ? 0 : 1
                done.signal()
            }
        }
        _ = done.wait(timeout: .now() + 10)
        return status
    }
}
