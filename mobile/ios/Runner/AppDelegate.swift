import ActivityKit
import Flutter
import UIKit

// 每场录音单独持有收尾凭证，过期回调不能释放下一场的后台时间。
@MainActor
private final class RecordingRun {
  let id: String
  var renewal: Timer?
  private(set) var finalizing = false
  private var task: UIBackgroundTaskIdentifier = .invalid

  init(_ id: String) { self.id = id }

  func beginFinalizing() {
    guard !finalizing else { return }
    finalizing = true
    renewal?.invalidate()
    task = UIApplication.shared.beginBackgroundTask(withName: "Perch.Recording.Finalize") { [weak self] in
      self?.releaseTask()
    }
    // 即使 Flutter 未回传 stop，前台也不能一直持有后台凭证。
    if task != .invalid {
      DispatchQueue.main.asyncAfter(deadline: .now() + 25) { [weak self] in
        self?.releaseTask()
      }
    }
  }

  func releaseTask() {
    guard task != .invalid else { return }
    let finished = task
    task = .invalid
    UIApplication.shared.endBackgroundTask(finished)
  }
}

@main
@objc class AppDelegate: FlutterAppDelegate {
  private var recorder: FlutterMethodChannel?
  private var recording: RecordingRun?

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
    }
    if let messenger = (window?.rootViewController as? FlutterViewController)?.binaryMessenger
        ?? registrar(forPlugin: "PerchRecorderBridge")?.messenger() {
      let bridge = FlutterMethodChannel(name: "perch/recorder", binaryMessenger: messenger)
      recorder = bridge
      if #available(iOS 17.0, *) {
        RecordingCommand.send = { [weak self] id, action in
          guard let run = self?.recording, run.id == id, !run.finalizing,
                let bridge = self?.recorder else { return }
          await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
            bridge.invokeMethod(action, arguments: id) { _ in done.resume() }
          }
        }
      }
      bridge.setMethodCallHandler { [weak self] call, result in
        guard let self else { result(false); return }
        self.handleRecorder(call, result: result)
      }
    }
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  // 默认 Flutter 平台通道在主线程分发。先同步登记会话和后台任务，再回执给 Dart。
  private func handleRecorder(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
    let args = call.arguments as? [String: Any]
    let id = args?["id"] as? String ?? call.arguments as? String ?? ""
    switch call.method {
    case "prepare", "start", "update":
      guard !id.isEmpty else { result(false); return }
      if call.method != "update", recording?.id != id {
        recording?.renewal?.invalidate()
        recording?.releaseTask()
        recording = RecordingRun(id)
      }
      if call.method == "prepare" { result(nil); return }
      guard #available(iOS 17.0, *), let run = recording, run.id == id, !run.finalizing,
            ActivityAuthorizationInfo().areActivitiesEnabled else { result(false); return }
      let now = Date()
      let seconds = max(0, args?["seconds"] as? Int ?? 0)
      let state = RecordingAttributes.ContentState(
        start: now.addingTimeInterval(-Double(seconds)),
        pausedAt: args?["paused"] as? Bool == true ? now : nil)
      if let activity = Activity<RecordingAttributes>.activities.first(where: {
        $0.attributes.session == id && ($0.activityState == .active || $0.activityState == .stale)
      }) {
        Task { @MainActor in
          guard self.recording === run, !run.finalizing else { result(false); return }
          await activity.update(ActivityContent(state: state, staleDate: nil))
          result(self.recording === run && !run.finalizing && activity.activityState == .active
                 && ActivityAuthorizationInfo().areActivitiesEnabled)
        }
      } else {
        result(present(run, state))
      }
    case "finalizing":
      // 麦克风启动异常也会触发落盘，此时 Dart 可能尚未发出 start。
      if recording == nil, !id.isEmpty { recording = RecordingRun(id) }
      if recording?.id == id { recording?.beginFinalizing() }
      result(nil)
    case "stop", "reset":
      let all = call.method == "reset" && id.isEmpty
      let finished = all || recording?.id == id ? recording : nil
      if let finished {
        recording = nil
        finished.renewal?.invalidate()
      }
      if #available(iOS 17.0, *) {
        // 异步结束前固定活动快照，避免旧 reset 在挂起后误关下一场。
        let activities = Activity<RecordingAttributes>.activities.filter {
          all || $0.attributes.session == id
        }
        Task { @MainActor in
          for activity in activities { await activity.end(nil, dismissalPolicy: .immediate) }
          finished?.releaseTask()
          result(nil)
        }
      } else {
        finished?.releaseTask()
        result(nil)
      }
    default:
      result(FlutterMethodNotImplemented)
    }
  }

  @available(iOS 17.0, *)
  private func present(_ run: RecordingRun, _ state: RecordingAttributes.ContentState) -> Bool {
    guard recording === run, !run.finalizing, ActivityAuthorizationInfo().areActivitiesEnabled,
          let current = try? Activity.request(attributes: RecordingAttributes(session: run.id),
            content: ActivityContent(state: state, staleDate: nil), pushType: nil),
          current.activityState == .active else { return false }
    // 实时活动寿命与录音独立。系统拒绝后台重建时保留原活动，绝不结束录音。
    run.renewal?.invalidate()
    run.renewal = Timer.scheduledTimer(withTimeInterval: 7.75 * 3600, repeats: false) { [weak self, weak run] _ in
      Task { @MainActor in
        if let run, current.activityState == .active, self?.present(run, current.content.state) == true {
          await current.end(nil, dismissalPolicy: .immediate)
        }
      }
    }
    return true
  }
}
