import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

private struct Elapsed: View {
    let state: RecordingAttributes.ContentState
    var body: some View {
        Text(timerInterval: state.start...Date.distantFuture,
             pauseTime: state.pausedAt, countsDown: false)
        .monospacedDigit()
        .lineLimit(1)
        .minimumScaleFactor(0.65)
    }
}

private struct StatusSymbol: View {
    let paused: Bool
    var body: some View {
        if paused {
            Image(systemName: "pause.circle.fill")
                .foregroundStyle(.orange)
        } else {
            Image(systemName: "waveform")
                .foregroundStyle(.red)
                .symbolEffect(.variableColor.iterative, isActive: true)
        }
    }
}

private struct ActionPill: View {
    let session: String
    let command: String
    let title: String
    let icon: String
    let tint: Color
    var prominent: Bool = false

    var body: some View {
        Button(intent: RecordingCommand(session, command)) {
            Label(title, systemImage: icon)
                .font(.caption.weight(.semibold))
                .lineLimit(1)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 7)
        }
        .buttonStyle(.borderedProminent)
        .tint(prominent ? tint : tint.opacity(0.22))
        .foregroundStyle(prominent ? Color.white : tint)
        .clipShape(Capsule())
    }
}

private struct MarkBadge: View {
    let count: Int
    var body: some View {
        if count > 0 {
            Label("\(count)", systemImage: "flag.fill")
                .font(.caption2.weight(.semibold))
                .foregroundStyle(.orange)
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(.orange.opacity(0.18), in: Capsule())
        }
    }
}

private struct LockScreenControls: View {
    let context: ActivityViewContext<RecordingAttributes>
    var body: some View {
        let paused = context.state.pausedAt != nil
        let id = context.attributes.session
        let accent: Color = paused ? .orange : .red
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                StatusSymbol(paused: paused)
                    .font(.title3.weight(.semibold))
                    .frame(width: 34, height: 34)
                    .background(accent.opacity(0.18), in: Circle())
                VStack(alignment: .leading, spacing: 2) {
                    Text(paused ? "录音已暂停" : "会议录音中")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.white)
                    Text("栖点录音")
                        .font(.caption2)
                        .foregroundStyle(.white.opacity(0.7))
                }
                Spacer(minLength: 8)
                VStack(alignment: .trailing, spacing: 3) {
                    Elapsed(state: context.state)
                        .font(.title3.weight(.semibold))
                        .foregroundStyle(accent)
                    MarkBadge(count: context.state.markCount)
                }
            }
            HStack(spacing: 8) {
                ActionPill(session: id, command: "mark", title: "重点", icon: "flag.fill", tint: .orange)
                ActionPill(session: id, command: paused ? "resume" : "pause",
                           title: paused ? "继续" : "暂停",
                           icon: paused ? "play.fill" : "pause.fill", tint: accent)
                ActionPill(session: id, command: "stop", title: "结束", icon: "stop.fill", tint: .red, prominent: true)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
    }
}

@main
struct RecordingWidget: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: RecordingAttributes.self) { context in
            LockScreenControls(context: context)
                .activityBackgroundTint(Color.black.opacity(0.78))
                .activitySystemActionForegroundColor(.white)
        } dynamicIsland: { context in
            let paused = context.state.pausedAt != nil
            let id = context.attributes.session
            let accent: Color = paused ? .orange : .red
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    HStack(spacing: 8) {
                        StatusSymbol(paused: paused)
                            .font(.title3.weight(.semibold))
                            .frame(width: 30, height: 30)
                            .background(accent.opacity(0.2), in: Circle())
                        VStack(alignment: .leading, spacing: 1) {
                            Text("栖点录音")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                            Text(paused ? "录音已暂停" : "会议录音中")
                                .font(.subheadline.weight(.semibold))
                                .lineLimit(1)
                        }
                    }
                    .padding(.leading, 4)
                    .padding(.top, 2)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    VStack(alignment: .trailing, spacing: 3) {
                        Elapsed(state: context.state)
                            .font(.title3.weight(.semibold))
                            .foregroundStyle(accent)
                        MarkBadge(count: context.state.markCount)
                    }
                    .padding(.trailing, 4)
                    .padding(.top, 2)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    HStack(spacing: 8) {
                        ActionPill(session: id, command: "mark", title: "重点", icon: "flag.fill", tint: .orange)
                        ActionPill(session: id, command: paused ? "resume" : "pause",
                                   title: paused ? "继续" : "暂停",
                                   icon: paused ? "play.fill" : "pause.fill", tint: accent)
                        ActionPill(session: id, command: "stop", title: "结束", icon: "stop.fill", tint: .red, prominent: true)
                    }
                    .padding(.top, 6)
                }
            } compactLeading: {
                StatusSymbol(paused: paused)
                    .font(.system(size: 14, weight: .semibold))
                    .padding(.leading, 2)
            } compactTrailing: {
                Elapsed(state: context.state)
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(accent)
                    .frame(maxWidth: 62, alignment: .trailing)
                    .padding(.trailing, 2)
            } minimal: {
                if paused {
                    Image(systemName: "pause.fill")
                        .font(.system(size: 12, weight: .bold))
                        .foregroundStyle(.orange)
                } else {
                    Image(systemName: "waveform")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(.red)
                        .symbolEffect(.variableColor.iterative, isActive: true)
                }
            }
            .keylineTint(accent)
        }
    }
}
