import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

private struct Elapsed: View {
    let state: RecordingAttributes.ContentState
    var body: some View {
        Text(timerInterval: state.start...Date.distantFuture,
             pauseTime: state.pausedAt, countsDown: false)
        .monospacedDigit().lineLimit(1).minimumScaleFactor(0.6)
    }
}

private struct Controls: View {
    let context: ActivityViewContext<RecordingAttributes>
    var body: some View {
        let paused = context.state.pausedAt != nil
        let id = context.attributes.session
        HStack {
            Image(systemName: paused ? "pause.fill" : "waveform").foregroundStyle(.red)
            VStack(alignment: .leading) {
                Text(paused ? "录音已暂停" : "会议录音中").font(.caption)
                Elapsed(state: context.state).font(.headline)
            }
            Spacer()
            Button(intent: RecordingCommand(id, paused ? "resume" : "pause")) {
                Text(paused ? "继续" : "暂停")
            }.buttonStyle(.bordered)
            Button(intent: RecordingCommand(id, "stop")) {
                Text("结束")
            }.buttonStyle(.borderedProminent).tint(.red)
        }.padding(.horizontal)
    }
}

@main
struct RecordingWidget: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: RecordingAttributes.self) { context in
            Controls(context: context).padding(.vertical)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.center) { Controls(context: context) }
            } compactLeading: {
                Image(systemName: context.state.pausedAt == nil ? "waveform" : "pause.fill")
            } compactTrailing: {
                Elapsed(state: context.state).frame(width: 66)
            } minimal: {
                Image(systemName: context.state.pausedAt == nil ? "mic.fill" : "pause.fill")
            }
        }
    }
}
