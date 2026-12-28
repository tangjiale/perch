import 'dart:async';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/live_transcript.dart';

void main() {
  late LiveTranscript live;
  setUp(() => live = LiveTranscript());
  tearDown(() => live.dispose());
  Map<String, dynamic> result({
    String stream = '一',
    int base = 0,
    int from = 0,
    List<String> lines = const [],
    String? partial,
  }) => {
    'id': '本场',
    'stream': stream,
    'status': 'listening',
    'from': from,
    'baseMs': base,
    'lines': [
      for (final (i, s) in lines.indexed)
        {'startMs': base + (i + from) * 1000, 'text': s},
    ],
    if (partial != null)
      'partial': {
        'startMs': base + (lines.length + from) * 1000,
        'text': partial,
      },
  };
  Future<void> send(Map<String, dynamic> response) =>
      live.poll('本场', (_) async => response);
  test('临时字幕原位替换，断线恢复不重发已确认句子', () async {
    await send(result(lines: ['开场'], partial: '今天'));
    expect(live.lines.last.partial, isTrue);
    await send(result(from: 1, partial: '今天讨论'));
    expect(live.lines.map((l) => l.text), ['开场', '今天讨论']);
    live.interrupt();
    expect(live.lines, hasLength(2));
    await live.poll('本场', (req) async {
      expect(req, {'id': '本场', 'stream': '一', 'after': 1, 'speakers': true});
      return result(from: 1, lines: ['今天讨论进度。']);
    });
    expect(live.lines.last.partial, isFalse);
    expect(live.lines.map((l) => l.text), ['开场', '今天讨论进度。']);
    await send(result(stream: '二', base: 1000, lines: ['校正'], partial: '下一项'));
    expect(live.lines.map((l) => l.text), ['开场', '校正', '下一项']);
    expect(live.lines.last.startMs, 2000);
  });
  test('声学结果迟到时重切未稳定的原段，姓名可以稍后补上，重连后不沿用旧身份', () async {
    await send({
      ...result(lines: ['甲乙']),
      'next': 0,
      'stableLines': 0,
    });
    expect(live.lines.single.text, '甲乙');
    await send({
      ...result(),
      'next': 1,
      'stableLines': 2,
      'lines': [
        {
          'startMs': 0,
          'text': '甲',
          'speaker': 'local-speaker:1',
          'speakerStatus': 'identified',
        },
        {
          'startMs': 1000,
          'text': '乙',
          'speakerCandidate': 'local-speaker:2',
          'speakerStatus': 'candidate',
        },
      ],
    });
    expect(live.lines.map((l) => l.text), ['甲', '乙']);
    expect(live.lines[1].speaker, isNull);
    expect(live.lines[1].speakerCandidate, 'local-speaker:2');
    await send({
      ...result(from: 1),
      'speakerNames': {'local-speaker:1': '林晓'},
    });
    expect(live.lines.first.speakerName, '林晓');
    await send({
      ...result(stream: '二', base: 2000),
      'speakerNames': {'local-speaker:1': '陈舟'},
      'lines': [
        {
          'startMs': 2000,
          'text': '丙',
          'speaker': 'local-speaker:1',
          'speakerStatus': 'identified',
        },
      ],
    });
    expect(live.lines.map((l) => l.speakerName), ['林晓', null, '陈舟']);
    expect(live.lines.last.speaker, isNot(live.lines.first.speaker));
  });

  test('坏回执、未知请求、语音服务异常不删除文字', () async {
    await send(result(lines: ['保留']));
    await send({...result(from: 1), 'id': '另一场'});
    await send(result(from: 20, lines: ['跳序']));
    await send(result(from: 1, lines: ['']));
    await live.poll('本场', (_) async => throw TimeoutException('失败'));
    expect(live.message, contains('录音继续'));
    await send({'id': '本场', 'status': 'notConfigured'});
    expect(live.message, contains('仅录音'));
    expect(live.lines.single.text, '保留');
  });
  test('同一时刻只发一次，断网或新会议后不接纳迟到结果', () async {
    for (final invalidate in [live.interrupt, live.reset]) {
      live.reset();
      final first = Completer<dynamic>();
      var count = 0;
      final old = live.poll('本场', (_) {
        count++;
        return first.future;
      });
      await live.poll('本场', (_) async {
        count++;
        return null;
      });
      expect(count, 1);
      invalidate();
      await send(result(lines: ['重连后']));
      first.complete(result(lines: ['迟到']));
      await old;
      expect(live.lines.single.text, '重连后');
    }
  });
}
