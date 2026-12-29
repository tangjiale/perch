import 'dart:collection';

import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/live_transcript.dart';
import 'package:perch_mobile/main.dart';
import 'package:perch_mobile/recorder.dart';

// 记录实际索引读取次数，防止每次计时刷新都把历史字幕重新遍历一遍。
class _LongTranscript extends ListBase<CaptionLine> {
  @override
  int length = 10000;
  int reads = 0;
  String? name;

  @override
  CaptionLine operator [](int index) {
    RangeError.checkValidIndex(index, this);
    reads++;
    return CaptionLine(
      index * 1000,
      '第 $index 句',
      speaker: 'local-speaker:9',
      speakerName: name,
      speakerStatus: 'identified',
    );
  }

  @override
  void operator []=(int index, CaptionLine value) =>
      throw UnsupportedError('只读');
}

class _Desktop extends Desktop {
  @override
  String? owner = 'test';
  @override
  bool connected = true;
  @override
  Future<void> init() async {}
  @override
  Future<void> connect() async {}
  @override
  Future<dynamic> post(String path, RowData body) async => <RowData>[];
}

class _Recorder extends Recorder {
  @override
  bool active = true;
  @override
  String get meetingTitle => '小屏会议标题测试';
  @override
  Future<void> init() async {}
  @override
  Future<void> stop() async {
    if (!active) return;
    active = false;
    this.status = '已保存到本机';
    notifyListeners();
  }
}

void main() {
  Future<void> show(
    WidgetTester tester,
    List<CaptionLine> lines, {
    String message = '等待电脑模型',
    bool paired = true,
    bool connected = true,
    bool paused = false,
    double height = 260,
    String? stoppedStatus,
  }) async {
    await tester.pumpWidget(
      CupertinoApp(
        theme: const CupertinoThemeData(brightness: Brightness.dark),
        home: CupertinoPageScaffold(
          child: Center(
            child: MediaQuery(
              data: const MediaQueryData(
                size: Size(320, 480),
                disableAnimations: true,
              ),
              child: SizedBox(
                width: 296,
                height: height,
                child: LiveCaptionPanel(
                  lines: lines,
                  message: message,
                  paired: paired,
                  connected: connected,
                  paused: paused,
                  stoppedStatus: stoppedStatus,
                ),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  testWidgets('320 宽会议页随连接和录音状态切换标题，底部控制保留到结束', (t) async {
    await t.binding.setSurfaceSize(const Size(320, 480));
    addTearDown(() => t.binding.setSurfaceSize(null));
    final recorder = _Recorder()..status = '录音中';
    final desktop = _Desktop();
    await t.pumpWidget(
      CupertinoApp(
        home: Workbench(
          desktop: desktop,
          recorder: recorder,
          mode: Brightness.light,
          change: (_) {},
        ),
      ),
    );
    addTearDown(() async => t.pumpWidget(const SizedBox()));
    await t.pumpAndSettle();
    await t.tap(find.text('实时转录'));
    await t.pumpAndSettle();
    Finder title(String text) => find.descendant(
      of: find.byType(CupertinoNavigationBar),
      matching: find.text(text),
    );
    expect(title('实时转录'), findsOneWidget);
    expect(find.text('小屏会议标题测试'), findsOneWidget);
    desktop.connected = false;
    recorder.live.interrupt();
    await t.pumpAndSettle();
    expect(title('离线录音'), findsOneWidget);
    expect(find.text('正在本机保存录音'), findsOneWidget);
    desktop.connected = true;
    desktop.owner = null;
    recorder.live.interrupt();
    await t.pumpAndSettle();
    expect(title('离线录音'), findsOneWidget);
    expect(find.textContaining('未绑定电脑'), findsOneWidget);
    expect(find.text('结束').hitTestable(), findsOneWidget);
    await recorder.stop();
    await t.pumpAndSettle();
    expect(title('会议已结束'), findsOneWidget);
    expect(find.text('已保存到本机'), findsOneWidget);
    expect(find.text('结束'), findsNothing);
  });

  testWidgets('无字幕时如实显示模型、断线和未绑定状态', (t) async {
    await show(t, [], message: '电脑未配置转录模型');
    expect(find.text('电脑未配置转录模型'), findsOneWidget);
    expect(find.text('暂无字幕'), findsOneWidget);
    await show(t, [], connected: false);
    expect(find.textContaining('恢复连接后自动补传'), findsOneWidget);
    expect(find.text('正在本机保存录音'), findsOneWidget);
    expect(find.byIcon(CupertinoIcons.tray_arrow_down_fill), findsOneWidget);
    expect(find.text('暂无字幕'), findsNothing);
    expect(find.text('等待电脑模型'), findsNothing);
    await show(t, [], connected: false, paired: false);
    expect(find.textContaining('未绑定电脑'), findsOneWidget);
    expect(find.textContaining('自动补传'), findsNothing);
    expect(find.text('正在本机保存录音'), findsOneWidget);
    await show(t, [], connected: false, paused: true, height: 102);
    expect(find.text('录音已暂停'), findsOneWidget);
    expect(find.textContaining('正在'), findsNothing);
    expect(find.byIcon(CupertinoIcons.pause_fill), findsOneWidget);
    await show(t, [], connected: false, stoppedStatus: '已保存到本机');
    expect(find.text('已保存到本机'), findsOneWidget);
    expect(find.text('暂无字幕'), findsNothing);
    expect(find.textContaining('正在'), findsNothing);
  });

  testWidgets('临时字幕由正式结果替换，跨小时保留时间，停止后仍可回看', (t) async {
    await show(t, [CaptionLine(10861500, '待核对', partial: true)]);
    expect(find.text('03:01:01'), findsOneWidget);
    expect(find.text('识别中'), findsOneWidget);
    await show(t, [
      const CaptionLine(10861500, '待核对', partial: true),
    ], connected: false);
    expect(find.text('待核对'), findsOneWidget);
    expect(find.text('识别中'), findsNothing);
    expect(find.text('未定稿'), findsOneWidget);
    expect(find.text('正在本机保存录音'), findsNothing);
    final lines = [const CaptionLine(10861500, '已核对会议事项')];
    await show(t, lines, connected: false);
    expect(find.text('待核对'), findsNothing);
    expect(find.text('识别中'), findsNothing);
    expect(find.text('已核对会议事项'), findsOneWidget);
    await show(t, lines, connected: false, stoppedStatus: '已保存到本机');
    expect(find.text('已保存到本机'), findsOneWidget);
    expect(find.textContaining('离线录音'), findsNothing);
    expect(find.text('已核对会议事项'), findsOneWidget);
  });

  testWidgets('实时说话人使用确认的姓名及本场编号，候选不等于确认，文字状态独立', (t) async {
    await show(t, const [
      CaptionLine(
        1000,
        '开始',
        speaker: 'local-speaker:5',
        speakerStatus: 'identified',
      ),
      CaptionLine(
        2000,
        '补充',
        speaker: 'local-speaker:1',
        speakerStatus: 'identified',
      ),
      CaptionLine(
        3000,
        '稍等',
        speaker: 'local-speaker:3',
        speakerName: '林晓',
        speakerStatus: 'identified',
      ),
      CaptionLine(
        4000,
        '继续',
        speakerCandidate: 'local-speaker:3',
        speakerName: '林晓',
        speakerStatus: 'candidate',
        partial: true,
      ),
    ], height: 540);
    expect(find.text('说话人 5'), findsOneWidget);
    expect(find.text('说话人 1'), findsOneWidget);
    expect(find.text('林晓'), findsNWidgets(2));
    expect(find.text('待确认'), findsOneWidget);
    expect(find.text('识别中'), findsOneWidget);
    expect(find.text('00:00:04'), findsOneWidget);
    expect(
      t.getTopLeft(find.text('继续')).dy,
      lessThan(t.getTopLeft(find.text('开始')).dy),
    );
    for (final key in ['local-speaker:', 'chunk:', 'secret']) {
      expect(find.textContaining(key), findsNothing);
    }
  });

  testWidgets('万行实时稿刷新、补齐姓名和追加时仅读取视口及缓存附近的字幕', (t) async {
    final lines = _LongTranscript();
    await show(t, lines);
    expect(find.text('第 9999 句').hitTestable(), findsOneWidget);
    expect(lines.reads, lessThan(100));
    expect(find.text('说话人 9'), findsWidgets);
    lines.reads = 0;
    await show(t, lines, message: '实时转录中');
    expect(lines.reads, lessThan(100));

    lines.reads = 0;
    lines.name = '林晓';
    await show(t, lines);
    expect(find.text('林晓'), findsWidgets);
    expect(find.text('说话人 9'), findsNothing);
    expect(lines.reads, lessThan(100));

    lines.reads = 0;
    lines.length++;
    await show(t, lines);
    expect(find.text('第 10000 句'), findsOneWidget);
    expect(lines.reads, lessThan(100));
    await t.drag(find.byType(CustomScrollView), const Offset(0, -160));
    await t.pumpAndSettle();
    expect(find.text('回到最新'), findsOneWidget);
    lines.reads = 0;
    lines.length += 1000;
    await show(t, lines);
    expect(find.text('回到最新'), findsOneWidget);
    expect(lines.reads, lessThan(100));
    lines.reads = 0;
    await t.tap(find.text('回到最新'));
    await t.pumpAndSettle();
    expect(find.text('第 11000 句').hitTestable(), findsOneWidget);
    expect(lines.reads, lessThan(100));
  });

  testWidgets('未知、辨识中、未开启、不可用分开呈现，离线隐藏模型提示', (t) async {
    await show(t, const [
      CaptionLine(0, '甲', speakerStatus: 'unknown'),
      CaptionLine(1000, '乙', speakerStatus: 'identifying'),
    ]);
    expect(find.text('未知说话人'), findsOneWidget);
    expect(find.text('正在区分说话人'), findsOneWidget);
    expect(find.text('识别中'), findsNothing);
    const pending = [
      CaptionLine(1000, '乙', speakerStatus: 'identifying', partial: true),
    ];
    await show(t, pending, connected: false);
    expect(find.text('未知说话人'), findsOneWidget);
    expect(find.text('正在区分说话人'), findsNothing);
    expect(find.text('未定稿'), findsOneWidget);
    await show(t, pending, stoppedStatus: '已保存到本机');
    expect(find.text('未知说话人'), findsOneWidget);
    expect(find.text('正在区分说话人'), findsNothing);
    await show(t, const [CaptionLine(0, '甲', speakerStatus: 'disabled')]);
    expect(find.textContaining('说话人未开启'), findsOneWidget);
    expect(find.textContaining('会议语音'), findsOneWidget);
    const unavailable = [CaptionLine(0, '甲', speakerStatus: 'unavailable')];
    await show(t, unavailable);
    expect(find.text('说话人模型不可用'), findsOneWidget);
    await show(t, unavailable, connected: false);
    expect(find.text('说话人模型不可用'), findsNothing);
    expect(find.text('甲'), findsOneWidget);
  });

  testWidgets('跟随字幕及临时段换行，回看时不抢滚动，点回最新后恢复跟随', (t) async {
    final lines = <CaptionLine>[
      for (var i = 0; i < 60; i++) CaptionLine(i * 1000, '第 $i 段'),
    ];
    await show(t, lines);
    final list = find.byType(CustomScrollView);
    final position = t.widget<CustomScrollView>(list).controller!.position;
    expect(position.extentBefore, lessThan(1));
    expect(find.text('第 59 段'), findsOneWidget);
    lines.add(CaptionLine(60000, '临时结果', partial: true));
    await show(t, lines);
    lines.last = CaptionLine(60000, '长段落换行' * 20, partial: true);
    await show(t, lines);
    expect(position.extentBefore, lessThan(1));
    await t.drag(list, const Offset(0, -155));
    await t.pumpAndSettle();
    expect(find.text('回到最新'), findsOneWidget);
    final offset = position.pixels;
    lines.add(CaptionLine(61000, '下一段'));
    await show(t, lines);
    expect(position.pixels, closeTo(offset, .5));
    await t.tap(find.text('回到最新'));
    await t.pumpAndSettle();
    expect(find.text('回到最新'), findsNothing);
    expect(position.extentBefore, lessThan(1));
    lines.add(CaptionLine(62000, '最新一段'));
    await show(t, lines);
    expect(position.extentBefore, lessThan(1));
    expect(find.text('最新一段'), findsOneWidget);
  });
}
