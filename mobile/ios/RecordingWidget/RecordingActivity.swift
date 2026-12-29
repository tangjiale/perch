import ActivityKit
import AppIntents
import Foundation

@available(iOS 17.0, *)
struct RecordingAttributes: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        var start: Date
        var pausedAt: Date?
        var markCount: Int = 0
    }
    let session: String
}

// LiveActivityIntent 在主应用进程执行，不向扩展共享密钥、文件或会议内容。
@available(iOS 17.0, *)
struct RecordingCommand: LiveActivityIntent {
    static var title: LocalizedStringResource = "控制会议录音"
    static var isDiscoverable: Bool { false }
    @MainActor static var send: (@MainActor (String, String) async -> Void)?

    @Parameter(title: "本次录音") var session: String
    @Parameter(title: "操作") var command: String
    init() {}
    init(_ session: String, _ command: String) {
        self.session = session
        self.command = command
    }
    @MainActor func perform() async throws -> some IntentResult {
        guard ["pause", "resume", "mark", "stop"].contains(command) else { return .result() }
        await Self.send?(session, command)
        return .result()
    }
}
