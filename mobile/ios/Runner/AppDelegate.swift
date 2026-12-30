import ActivityKit
import AVFAudio
import AudioToolbox
import Flutter
import QuickLook
import UIKit
import UniformTypeIdentifiers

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

private let inLiveContainer = ProcessInfo.processInfo.environment["LC_HOME_PATH"] != nil

private enum PerchIosUpdater {
  private static let repoPrefix = "/tangjiale/perch/releases/download/"
  private static let queryAllowed: CharacterSet = {
    var set = CharacterSet.alphanumerics
    set.insert(charactersIn: "-._~")
    return set
  }()

  static func detectInstaller() -> String {
    // 宿主可能在进程启动后才设置环境变量，ProcessInfo 的快照会漏掉它。
    let selector = NSSelectorFromString("lcAppUrlScheme")
    if getenv("LC_HOME_PATH") != nil || UserDefaults.responds(to: selector) {
      if UserDefaults.responds(to: selector),
         let scheme = UserDefaults.perform(selector)?.takeUnretainedValue() as? String,
         !scheme.isEmpty,
         scheme.lowercased() != "livecontainer" {
        return "livecontainer_secondary"
      }
      return "livecontainer"
    }
    for (scheme, mode) in [("sidestore", "sidestore"),
                          ("altstore", "altstore"),
                          ("livecontainer", "livecontainer_external")] {
      if let url = URL(string: "\(scheme)://"), UIApplication.shared.canOpenURL(url) {
        return mode
      }
    }
    return "share"
  }

  private static func encodeQueryValue(_ value: String) -> String? {
    value.addingPercentEncoding(withAllowedCharacters: queryAllowed)
  }

  private static func isValidReleaseAsset(_ value: String, suffix: String) -> Bool {
    guard let url = URL(string: value),
          url.scheme?.lowercased() == "https",
          url.user == nil,
          url.password == nil,
          url.port == nil,
          url.host?.lowercased() == "github.com",
          url.query == nil,
          url.fragment == nil,
          url.path.hasPrefix(repoPrefix),
          url.path.lowercased().hasSuffix(suffix) else {
      return false
    }
    return true
  }

  static func buildTargetURL(mode: String, ipaUrl: String) -> URL? {
    guard isValidReleaseAsset(ipaUrl, suffix: ".ipa") else { return nil }
    switch mode {
    case "livecontainer":
      // 主容器运行来宾时会拦截 install。通过内联清单让宿主重启后读取已校验的本地包。
      guard detectInstaller() == "livecontainer",
            let cache = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else { return nil }
      let file = cache.appendingPathComponent("updates/Perch.ipa")
      guard FileManager.default.isReadableFile(atPath: file.path) else { return nil }
      let plist = ["items": [["assets": [["kind": "software-package", "url": file.absoluteString]]]]]
      guard let data = try? PropertyListSerialization.data(fromPropertyList: plist, format: .binary, options: 0),
            let encodedManifest = encodeQueryValue("data:application/octet-stream;base64," + data.base64EncodedString()) else { return nil }
      let itms = "itms-services://?action=download-manifest&url=\(encodedManifest)"
      guard let encodedBase64 = encodeQueryValue(Data(itms.utf8).base64EncodedString()) else { return nil }
      return URL(string: "livecontainer://open-web-page?url=\(encodedBase64)")
    case "livecontainer_secondary", "livecontainer_external":
      guard let encodedIpa = encodeQueryValue(ipaUrl) else { return nil }
      return URL(string: "livecontainer://install?url=\(encodedIpa)")
    case "sidestore":
      guard let encodedIpa = encodeQueryValue(ipaUrl) else { return nil }
      return URL(string: "sidestore://install?url=\(encodedIpa)")
    case "altstore":
      guard let encodedIpa = encodeQueryValue(ipaUrl) else { return nil }
      return URL(string: "altstore://install?url=\(encodedIpa)")
    default:
      return nil
    }
  }
}

// 音频会话和队列操作在独立串行队列执行，避免阻塞 iOS 页面切换。
// 同一队列串行处理上一场释放与下一场启动。仅 Flutter 通信回到主线程。
private let inputWorker = DispatchQueue(label: "perch.microphone", qos: .userInitiated)
private final class PCMInput {
  private var queue: AudioQueueRef?
  private var interruption: NSObjectProtocol?
  private var pending: FlutterResult?
  let id: String
  private let bridge: FlutterMethodChannel

  init(id: String, bridge: FlutterMethodChannel) {
    self.id = id
    self.bridge = bridge
  }

  private func check(_ status: OSStatus) throws {
    if status != noErr { throw NSError(domain: NSOSStatusErrorDomain, code: Int(status)) }
  }

  func start(_ reply: @escaping FlutterResult) {
    pending = { value in DispatchQueue.main.async { reply(value) } }
    let session = AVAudioSession.sharedInstance()
    var stage = "category"
    do {
      try session.setCategory(.record, mode: .default, options: [])
      stage = "activate"
      try session.setActive(true)
      stage = "input"
      guard session.isInputAvailable else { fail(stage, 0); return }
      var format = AudioStreamBasicDescription(mSampleRate: 16000,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked,
        mBytesPerPacket: 2, mFramesPerPacket: 1, mBytesPerFrame: 2,
        mChannelsPerFrame: 1, mBitsPerChannel: 16, mReserved: 0)
      var input: AudioQueueRef?
      stage = "queue"
      try check(AudioQueueNewInputWithDispatchQueue(&input, &format, 0, inputWorker) {
        [weak self] current, buffer, _, _, _ in
        guard let self, self.queue == current else { return }
        let count = Int(buffer.pointee.mAudioDataByteSize)
        if count > 0 {
          let bytes = Data(bytes: buffer.pointee.mAudioData, count: count)
          DispatchQueue.main.async {
            self.bridge.invokeMethod("pcm", arguments: [self.id, FlutterStandardTypedData(bytes: bytes)])
          }
          self.pending?(true)
          self.pending = nil
        }
        let status = AudioQueueEnqueueBuffer(current, buffer, 0, nil)
        if status != noErr { self.fail("buffer", Int(status)) }
      })
      guard let input else { fail(stage, 0); return }
      queue = input
      stage = "buffer"
      for _ in 0..<5 {
        var buffer: AudioQueueBufferRef?
        try check(AudioQueueAllocateBuffer(input, 3200, &buffer))
        guard let buffer else { fail(stage, 0); return }
        try check(AudioQueueEnqueueBuffer(input, buffer, 0, nil))
      }
      interruption = NotificationCenter.default.addObserver(
        forName: AVAudioSession.interruptionNotification, object: session, queue: .main
      ) { [weak self] note in
        if note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt == AVAudioSession.InterruptionType.began.rawValue {
          inputWorker.async { [weak self] in if self?.queue != nil { self?.fail("interrupted", 0) } }
        }
      }
      stage = "start"
      try check(AudioQueueStart(input, nil))
      inputWorker.asyncAfter(deadline: .now() + 4) { [weak self] in
        if self?.pending != nil { self?.fail("timeout", 0) }
      }
    } catch { fail(stage, (error as NSError).code) }
  }

  func pause(_ paused: Bool) -> Bool {
    guard let queue else { return false }
    return (paused ? AudioQueuePause(queue) : AudioQueueStart(queue, nil)) == noErr
  }

  private func fail(_ stage: String, _ code: Int) {
    let reply = pending
    pending = nil
    stop()
    if let reply {
      reply(FlutterError(code: stage, message: nil, details: code))
    } else {
      DispatchQueue.main.async { self.bridge.invokeMethod("pcmEnded", arguments: self.id) }
    }
  }

  func stop() {
    if let interruption { NotificationCenter.default.removeObserver(interruption) }
    interruption = nil
    if let input = queue {
      queue = nil
      AudioQueueDispose(input, true)
    }
    try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    pending?(false)
    pending = nil
  }
}

private final class AgentDocumentPicker: NSObject, UIDocumentPickerDelegate, QLPreviewControllerDataSource, QLPreviewControllerDelegate {
  private var previewURL: URL?
  private var preparing = false

  func preview(_ args: Any?, result: @escaping FlutterResult) {
    guard let values = args as? [String: Any], let name = values["name"] as? String,
          !name.isEmpty, name != ".", name != "..", !name.contains("/"), !name.contains("\\"),
          let data = (values["bytes"] as? FlutterStandardTypedData)?.data,
          data.count <= 20 * 1024 * 1024, !preparing, previewURL == nil, pending == nil else {
      result(FlutterError(code: "file", message: "暂时无法预览附件", details: nil))
      return
    }
    preparing = true
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
    let url = dir.appendingPathComponent(name, isDirectory: false)
    DispatchQueue.global(qos: .userInitiated).async {
      do {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false)
        try data.write(to: url, options: [.atomic, .completeFileProtection])
      } catch {
        try? FileManager.default.removeItem(at: dir)
        DispatchQueue.main.async {
          self.preparing = false
          result(FlutterError(code: "file", message: "无法读取附件", details: nil))
        }
        return
      }
      DispatchQueue.main.async {
        self.preparing = false
        guard let root = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene })
          .first(where: { $0.activationState == .foregroundActive })?
          .windows.first(where: { $0.isKeyWindow })?.rootViewController,
          root.presentedViewController == nil else {
          try? FileManager.default.removeItem(at: dir)
          result(FlutterError(code: "busy", message: "暂时无法预览附件", details: nil))
          return
        }
        self.previewURL = url
        if QLPreviewController.canPreview(url as NSURL) {
          let preview = QLPreviewController()
          preview.dataSource = self
          preview.delegate = self
          root.present(preview, animated: true)
        } else {
          // 不支持预览的格式可存入「文件」或交给对应应用。
          let sheet = UIActivityViewController(activityItems: [url], applicationActivities: nil)
          sheet.popoverPresentationController?.sourceView = root.view
          sheet.popoverPresentationController?.sourceRect = CGRect(
            x: root.view.bounds.midX, y: root.view.bounds.midY, width: 1, height: 1)
          sheet.completionWithItemsHandler = { [weak self] _, _, _, _ in self?.finishPreview() }
          root.present(sheet, animated: true)
        }
        result(nil)
      }
    }
  }

  func numberOfPreviewItems(in controller: QLPreviewController) -> Int { previewURL == nil ? 0 : 1 }
  func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> QLPreviewItem {
    return previewURL! as NSURL
  }
  func previewControllerDidDismiss(_ controller: QLPreviewController) { finishPreview() }

  private func finishPreview() {
    guard let url = previewURL else { return }
    previewURL = nil
    try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
  }

  private var pending: FlutterResult?

  func pick(_ result: @escaping FlutterResult) {
    guard pending == nil, let scene = UIApplication.shared.connectedScenes
      .compactMap({ $0 as? UIWindowScene }).first(where: { $0.activationState == .foregroundActive }),
      let root = scene.windows.first(where: { $0.isKeyWindow })?.rootViewController,
      root.presentedViewController == nil else {
        result(FlutterError(code: "busy", message: "暂时无法选择文件", details: nil))
        return
    }
    let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.data], asCopy: true)
    pending = result
    picker.delegate = self
    root.present(picker, animated: true)
  }

  func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
    pending?(nil)
    pending = nil
  }

  func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
    guard let result = pending else { return }
    pending = nil
    guard let url = urls.first else { result(nil); return }
    DispatchQueue.global(qos: .userInitiated).async {
      let limit = 20 * 1024 * 1024
      guard let file = try? FileHandle(forReadingFrom: url),
            let bytes = try? file.read(upToCount: limit + 1), !bytes.isEmpty, bytes.count <= limit else {
        DispatchQueue.main.async { result(FlutterError(code: "file", message: "请选择 20 MB 以内的非空文件", details: nil)) }
        return
      }
      DispatchQueue.main.async {
        result(["name": url.lastPathComponent, "bytes": FlutterStandardTypedData(bytes: bytes)])
      }
    }
  }
}

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  private let agentPicker = AgentDocumentPicker()
  private var recorder: FlutterMethodChannel?
  private var recording: RecordingRun?
  private var pcm: PCMInput?

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)
    let messenger = engineBridge.applicationRegistrar.messenger()
    FlutterMethodChannel(name: "perch/agent-files", binaryMessenger: messenger)
      .setMethodCallHandler { [agentPicker] call, result in
        switch call.method {
        case "pick": agentPicker.pick(result)
        case "preview": agentPicker.preview(call.arguments, result: result)
        default: result(FlutterMethodNotImplemented)
        }
      }
    let updates = FlutterMethodChannel(name: "perch/update", binaryMessenger: messenger)
    updates.setMethodCallHandler { call, result in
      switch call.method {
      case "version":
        let info = Bundle.main.infoDictionary
        result(["version": info?["CFBundleShortVersionString"] as? String ?? "",
                "build": info?["CFBundleVersion"] as? String ?? "",
                "altStoreAvailable": UIApplication.shared.canOpenURL(URL(string: "altstore://")!) ? "true" : "false",
                "iosInstaller": PerchIosUpdater.detectInstaller()])
      case "open_updater":
        guard let args = call.arguments as? [String: Any],
              let mode = args["mode"] as? String,
              let ipaUrl = args["ipaUrl"] as? String,
              let target = PerchIosUpdater.buildTargetURL(
                mode: mode,
                ipaUrl: ipaUrl
              ) else {
          result(FlutterError(code: "open_updater", message: "更新地址无效，请改用复制订阅源或手动分享 IPA", details: nil))
          return
        }
        UIApplication.shared.open(target, options: [:]) { ok in
          if ok {
            result("opened")
          } else {
            result(FlutterError(code: "open_updater", message: "无法打开安装器，请改用复制订阅源或手动分享 IPA", details: nil))
          }
        }
      case "install":
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let controller = scenes.first(where: { $0.activationState == .foregroundActive })?
                .windows.first(where: { $0.isKeyWindow })?.rootViewController,
              controller.presentedViewController == nil,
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

  // 默认 Flutter 平台通道在主线程分发。先同步登记会话和后台任务，再回执给 Dart。
  private func handleRecorder(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
    let args = call.arguments as? [String: Any]
    let id = args?["id"] as? String ?? call.arguments as? String ?? ""
    switch call.method {
    case "pcmStart":
      guard !id.isEmpty, let recorder, pcm == nil else { result(false); return }
      let input = PCMInput(id: id, bridge: recorder)
      pcm = input
      inputWorker.async { input.start(result) }
    case "pcmPause", "pcmResume":
      guard let input = pcm, input.id == id else { result(false); return }
      let paused = call.method == "pcmPause"
      inputWorker.async {
        let success = input.pause(paused)
        DispatchQueue.main.async { result(success) }
      }
    case "pcmStop":
      guard let input = pcm, input.id == id else { result(true); return }
      pcm = nil
      inputWorker.async {
        input.stop()
        DispatchQueue.main.async { result(true) }
      }
    case "microphone":
      let complete: (Bool) -> Void = { granted in
        DispatchQueue.main.async {
          if granted && inLiveContainer { result("pcm") } else { result(granted) }
        }
      }
      if #available(iOS 17.0, *) {
        AVAudioApplication.requestRecordPermission(completionHandler: complete)
      } else {
        AVAudioSession.sharedInstance().requestRecordPermission(complete)
      }
    case "settings":
      guard let url = URL(string: UIApplication.openSettingsURLString) else {
        result(false)
        return
      }
      UIApplication.shared.open(url, options: [:]) { result($0) }
    case "prepare", "start", "update":
      guard !id.isEmpty else { result(false); return }
      if call.method != "update", recording?.id != id {
        recording?.renewal?.invalidate()
        recording?.releaseTask()
        recording = RecordingRun(id)
      }
      if call.method == "prepare" { result(nil); return }
      guard !inLiveContainer, #available(iOS 17.0, *), let run = recording, run.id == id, !run.finalizing,
            ActivityAuthorizationInfo().areActivitiesEnabled else { result(false); return }
      let now = Date()
      let seconds = max(0, args?["seconds"] as? Int ?? 0)
      let marks = max(0, args?["marks"] as? Int ?? 0)
      let state = RecordingAttributes.ContentState(
        start: now.addingTimeInterval(-Double(seconds)),
        pausedAt: args?["paused"] as? Bool == true ? now : nil,
        markCount: marks)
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
      if !inLiveContainer, #available(iOS 17.0, *) {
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
