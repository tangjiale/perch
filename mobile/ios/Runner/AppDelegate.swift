import ActivityKit
import Flutter
import UIKit

@main
@objc class AppDelegate: FlutterAppDelegate {
  private var recorder: FlutterMethodChannel?
  private var renewal: Timer?

  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    GeneratedPluginRegistrant.register(with: self)
    if let controller = window?.rootViewController as? FlutterViewController {
      let updates = FlutterMethodChannel(name: "perch/update", binaryMessenger: controller.binaryMessenger)
      updates.setMethodCallHandler { [weak controller] call, result in
        switch call.method {
        case "version":
          let info = Bundle.main.infoDictionary
          result(["version": info?["CFBundleShortVersionString"] as? String ?? "",
                  "build": info?["CFBundleVersion"] as? String ?? ""])
        case "install":
          guard let controller, controller.presentedViewController == nil,
                let cache = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else {
            result(FlutterError(code: "share", message: "暂时无法分享，请重试", details: nil))
            return
          }
          let file = cache.appendingPathComponent("updates/Perch.ipa")
          let sheet = UIActivityViewController(activityItems: [file], applicationActivities: nil)
          sheet.popoverPresentationController?.sourceView = controller.view
          sheet.popoverPresentationController?.sourceRect = CGRect(
            x: controller.view.bounds.midX, y: controller.view.bounds.midY, width: 1, height: 1)
          controller.present(sheet, animated: true)
          result("opened")
        default: result(FlutterMethodNotImplemented)
        }
      }
      let bridge = FlutterMethodChannel(name: "perch/recorder", binaryMessenger: controller.binaryMessenger)
      recorder = bridge
      if #available(iOS 17.0, *) {
        RecordingCommand.send = { [weak bridge] id, action in
          guard let bridge else { return }
          await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
            bridge.invokeMethod(action, arguments: id) { _ in done.resume() }
          }
        }
      }
      bridge.setMethodCallHandler { [weak self] call, result in
        guard #available(iOS 17.0, *), let self else { result(nil); return }
        let args = call.arguments as? [String: Any]
        let id = args?["id"] as? String ?? ""
        let seconds = args?["seconds"] as? Int ?? 0
        let paused = args?["paused"] as? Bool ?? false
        Task { @MainActor in
          switch call.method {
          case "stop", "reset":
            self.renewal?.invalidate()
            for activity in Activity<RecordingAttributes>.activities
            where call.method == "reset" || activity.attributes.session == id {
              await activity.end(nil, dismissalPolicy: .immediate)
            }
          case "start", "update":
            let now = Date()
            let state = RecordingAttributes.ContentState(
              start: now.addingTimeInterval(-Double(seconds)), pausedAt: paused ? now : nil)
            if let activity = Activity<RecordingAttributes>.activities.first(where: { $0.attributes.session == id }) {
              await activity.update(ActivityContent(state: state, staleDate: nil))
            } else if !self.present(id, state) {
              result(FlutterError(code: "unavailable", message: "实时活动不可用", details: nil))
              return
            }
          default: break
          }
          result(nil)
        }
      }
    }
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  @available(iOS 17.0, *)
  private func present(_ id: String, _ state: RecordingAttributes.ContentState) -> Bool {
    guard ActivityAuthorizationInfo().areActivitiesEnabled,
          let current = try? Activity.request(attributes: RecordingAttributes(session: id),
            content: ActivityContent(state: state, staleDate: nil), pushType: nil) else { return false }
    // 实时活动寿命与录音独立。系统拒绝后台重建时保留原活动，绝不结束录音。
    renewal?.invalidate()
    renewal = Timer.scheduledTimer(withTimeInterval: 7.75 * 3600, repeats: false) { [weak self] _ in
      Task { @MainActor in
        if current.activityState == .active, self?.present(id, current.content.state) == true {
          await current.end(nil, dismissalPolicy: .immediate)
        }
      }
    }
    return true
  }
}
