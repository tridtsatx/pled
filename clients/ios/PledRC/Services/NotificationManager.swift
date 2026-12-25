import Foundation
import UserNotifications

/// Privacy-safe local notification wrapper for permission requests and questions
/// that arrive while the app is not in the foreground.
///
/// Never includes raw command arguments, file contents, or sensitive question bodies.
@MainActor
public final class NotificationManager {
    public var isAppActive: Bool = true
    private let center: UNUserNotificationCenter

    public init(center: UNUserNotificationCenter = .current()) {
        self.center = center
    }

    public func requestAuthorizationIfNeeded() async {
        let settings = await center.notificationSettings()
        guard settings.authorizationStatus == .notDetermined else { return }
        _ = try? await center.requestAuthorization(options: [.alert, .sound, .badge])
    }

    public func notifyPermissionNeeded(requestID: String, hostName: String, toolName: String) {
        guard !isAppActive else { return }
        let safeHost = sanitizedLabel(hostName, fallback: "host")
        let safeTool = sanitizedLabel(toolName, fallback: "tool")

        let content = UNMutableNotificationContent()
        content.title = "Approval needed"
        content.body = "\(safeHost) is waiting for permission (\(safeTool))."
        content.sound = .default
        content.threadIdentifier = "pled.permissions"
        content.userInfo = ["kind": "permission", "id": requestID]

        let request = UNNotificationRequest(
            identifier: permissionIdentifier(requestID),
            content: content,
            trigger: nil
        )
        center.add(request)
    }

    public func notifyQuestionAsked(requestID: String, hostName: String, header: String) {
        guard !isAppActive else { return }
        let safeHost = sanitizedLabel(hostName, fallback: "host")
        let safeHeader = sanitizedLabel(header, fallback: "question")

        let content = UNMutableNotificationContent()
        content.title = "Input requested"
        content.body = "\(safeHost) asked: \(safeHeader)"
        content.sound = .default
        content.threadIdentifier = "pled.questions"
        content.userInfo = ["kind": "question", "id": requestID]

        let request = UNNotificationRequest(
            identifier: questionIdentifier(requestID),
            content: content,
            trigger: nil
        )
        center.add(request)
    }

    public func clearPermissionNotification(requestID: String) {
        let id = permissionIdentifier(requestID)
        center.removePendingNotificationRequests(withIdentifiers: [id])
        center.removeDeliveredNotifications(withIdentifiers: [id])
    }

    public func clearQuestionNotification(requestID: String) {
        let id = questionIdentifier(requestID)
        center.removePendingNotificationRequests(withIdentifiers: [id])
        center.removeDeliveredNotifications(withIdentifiers: [id])
    }

    private func permissionIdentifier(_ requestID: String) -> String {
        "pled-perm-\(requestID)"
    }

    private func questionIdentifier(_ requestID: String) -> String {
        "pled-question-\(requestID)"
    }

    private func sanitizedLabel(_ raw: String, fallback: String) -> String {
        let trimmed = raw
            .components(separatedBy: .newlines)
            .joined(separator: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return fallback }
        return String(trimmed.prefix(48))
    }
}
