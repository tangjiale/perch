import 'dart:async';

import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/agent_usage.dart';
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/perch_ui.dart';

class _PC extends Desktop {
  final calls = <(String, RowData)>[];
  final responses = <Completer<dynamic>>[];

  @override
  Future<dynamic> post(String path, RowData body) {
    calls.add((path, body));
    final response = Completer<dynamic>();
    responses.add(response);
    return response.future;
  }
}

Widget _app(_PC pc, {Brightness? brightness, bool reduced = false}) =>
    CupertinoApp(
      theme: CupertinoThemeData(
        brightness: brightness,
        primaryColor: PerchInk.accent,
      ),
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(context).copyWith(disableAnimations: reduced),
        child: child!,
      ),
      home: AgentUsagePage(pc: pc),
    );

double _progress(WidgetTester tester) => tester
    .widget<FractionallySizedBox>(
      find.descendant(
        of: find.byType(PerchPanel),
        matching: find.byType(FractionallySizedBox),
      ),
    )
    .widthFactor!;

RowData _row({
  String id = 'a',
  String kind = 'quota_used_percent',
  String window = 'primary',
  String label = '5h',
  num? value = 0,
  String status = 'fresh',
  String unit = '%',
  String? reset,
}) => {
  'connectionId': id,
  'displayName': '测试连接 $id',
  'agentType': 'codex',
  'metricKind': kind,
  'windowKey': window,
  'windowLabel': label,
  'value': value,
  'unit': unit,
  'direction': kind == 'quota_remaining_percent' ? 'remaining' : 'used',
  'status': status,
  'resetAt': reset,
  'observedAt': DateTime(2026, 12, 18, 9, 30).millisecondsSinceEpoch,
};

void main() {
  testWidgets('用量刷新从上次进度平滑过渡，数字只显示新快照并轻弹', (tester) async {
    final pc = _PC();
    await tester.pumpWidget(_app(pc));
    pc.responses.single.complete([_row(value: 20)]);
    await tester.pumpAndSettle();
    expect(_progress(tester), .2);
    final baseline = tester.getTopLeft(find.text('已用 20%')).dy;

    await tester.tap(find.text('刷新'));
    await tester.pump();
    pc.responses.last.complete([_row(value: 85)]);
    await tester.pump();
    await tester.pump();
    expect(find.text('已用 20%'), findsNothing);
    expect(tester.getTopLeft(find.text('已用 85%')).dy, greaterThan(baseline));
    expect(_progress(tester), .2);
    await tester.pump(const Duration(milliseconds: 60));
    expect(_progress(tester), inExclusiveRange(.2, .85));
    await tester.pumpAndSettle();
    expect(_progress(tester), .85);
    expect(tester.getTopLeft(find.text('已用 85%')).dy, baseline);
  });

  testWidgets('减少动态效果时进度和数值即时更新，失效快照不残留旧用量', (tester) async {
    final pc = _PC();
    await tester.pumpWidget(_app(pc, reduced: true));
    pc.responses.single.complete([_row(value: 90)]);
    await tester.pumpAndSettle();
    final baseline = tester.getTopLeft(find.text('已用 90%')).dy;
    await tester.tap(find.text('刷新'));
    await tester.pump();
    pc.responses.last.complete([_row(value: 15)]);
    await tester.pump();
    await tester.pump();
    expect(_progress(tester), .15);
    expect(tester.getTopLeft(find.text('已用 15%')).dy, baseline);
    await tester.tap(find.text('刷新'));
    await tester.pump();
    pc.responses.last.complete([_row(status: 'error', value: 15)]);
    await tester.pumpAndSettle();
    expect(find.text('已用 15%'), findsNothing);
    expect(find.byType(PerchPanel), findsNothing);
    expect(find.text('暂无已连接且可读取用量的智能体'), findsOneWidget);
  });

  testWidgets('旧桌面快照按连接筛选，保留零值和有数值的过期窗口', (tester) async {
    final pc = _PC();
    await tester.pumpWidget(_app(pc));
    pc.responses.single.complete([
      _row(id: 'empty', value: null),
      _row(id: 'empty', status: 'auth_required', value: 35),
      _row(id: 'missing', status: 'unavailable'),
      _row(id: 'failed', status: 'error', value: 15),
      _row(id: 'invalid', value: double.infinity),
      _row(id: 'zero', value: 0),
      _row(id: 'cached', status: 'stale', value: 24),
    ]);
    await tester.pumpAndSettle();
    expect(find.byType(PerchPanel), findsNWidgets(2));
    expect(find.text('测试连接 zero'), findsOneWidget);
    expect(find.text('测试连接 cached'), findsOneWidget);
    expect(find.text('已用 0%'), findsOneWidget);
  });

  testWidgets('按连接和窗口展示额度、积分、余额及今日消费，时间使用本地时区', (tester) async {
    final pc = _PC();
    await tester.pumpWidget(_app(pc, brightness: Brightness.light));
    pc.responses.single.complete([
      _row(window: 'weekly', label: '每周', value: 90.1),
      _row(
        id: 'b',
        kind: 'balance',
        window: 'CNY',
        label: '余额 (CNY)',
        value: 3.5,
        unit: '¥',
      ),
      _row(
        value: 69.6,
        reset: DateTime(2026, 12, 19, 10, 5).toUtc().toIso8601String(),
      ),
      _row(
        kind: 'credits',
        window: 'balance',
        label: '积分',
        value: 8.9,
        unit: '积分',
      ),
      _row(
        id: 'b',
        kind: 'daily_spend',
        window: 'daily',
        label: '今日',
        unit: r'US$',
      ),
    ]);
    await tester.pumpAndSettle();
    expect(find.byType(PerchPanel), findsNWidgets(2));
    expect(find.text('测试连接 a'), findsOneWidget);
    expect(find.text('测试连接 b'), findsOneWidget);
    expect(
      tester.getTopLeft(find.text('5h')).dy,
      lessThan(tester.getTopLeft(find.text('每周')).dy),
    );
    expect(
      tester.widget<Text>(find.text('已用 70%')).style!.color!.toARGB32(),
      PerchInk.orange.color.toARGB32(),
    );
    expect(
      tester.widget<Text>(find.text('已用 90%')).style!.color!.toARGB32(),
      PerchInk.coral.color.toARGB32(),
    );
    expect(find.text('重置时间 2026-12-19 10:05'), findsOneWidget);
    expect(find.text('电脑端最近更新 2026-12-18 09:30'), findsNWidgets(2));
    expect(find.text('可用积分'), findsOneWidget);
    expect(find.text('8'), findsOneWidget);
    expect(find.text('余额 (CNY)'), findsOneWidget);
    expect(find.text('¥3.50'), findsOneWidget);
    expect(find.text('今日消费'), findsOneWidget);
    expect(find.text(r'US$0'), findsOneWidget);
    expect(find.textContaining('设置'), findsNothing);
  });

  testWidgets('空值、不可用与真实零值分开，错误不展示旧数值', (tester) async {
    final pc = _PC();
    await tester.pumpWidget(_app(pc));
    pc.responses.single.complete([
      _row(value: null, reset: 'invalid'),
      _row(kind: 'balance', value: null, unit: '¥', label: '余额'),
      _row(status: 'auth_required', value: 5),
      _row(status: 'error', value: 7),
      _row(status: 'unavailable', value: 3),
      _row(window: 'mcp', kind: 'mcp_quota_percent', label: 'MCP'),
      _row(
        window: 'weekly',
        kind: 'quota_remaining_percent',
        value: 9,
        status: 'stale',
      ),
    ]);
    await tester.pumpAndSettle();
    expect(find.text('不可用'), findsNWidgets(3));
    expect(find.text('需配置密钥'), findsOneWidget);
    expect(find.text('查询失败'), findsOneWidget);
    expect(find.textContaining('重置时间'), findsNothing);
    expect(find.textContaining('¥'), findsNothing);
    expect(find.text('已用 0%'), findsOneWidget);
    expect(find.text('剩余 9%（已过期）'), findsOneWidget);
    expect(find.textContaining('%'), findsNWidgets(2));
  });

  testWidgets('首次加载与刷新只查询电脑快照，等待时不可重复刷新', (tester) async {
    final pc = _PC();
    await tester.pumpWidget(_app(pc));
    expect(find.text('正在读取电脑端用量…'), findsOneWidget);
    pc.responses.single.complete([]);
    await tester.pumpAndSettle();
    expect(find.text('暂无已连接且可读取用量的智能体'), findsOneWidget);
    await tester.tap(find.text('刷新'));
    await tester.pump();
    expect(find.text('刷新'), findsNothing);
    pc.responses.last.complete([_row(value: 21)]);
    await tester.pumpAndSettle();
    expect(find.text('已用 21%'), findsOneWidget);
    await tester.tap(find.text('刷新'));
    await tester.pump();
    pc.responses.last.complete([_row(value: 32)]);
    await tester.pumpAndSettle();
    expect(find.text('已用 21%'), findsNothing);
    expect(find.text('已用 32%'), findsOneWidget);
    expect(pc.calls, hasLength(3));
    for (final (path, body) in pc.calls) {
      expect(path, '/agent/usage');
      expect(body, isEmpty);
    }
  });

  testWidgets('请求失败或响应异常时使用中文提示，支持刷新恢复', (tester) async {
    final pc = _PC();
    await tester.pumpWidget(_app(pc));
    pc.responses.single.completeError(StateError('内部错误详情'));
    await tester.pumpAndSettle();
    expect(find.textContaining('内部错误详情'), findsNothing);
    expect(find.textContaining('无法读取用量'), findsOneWidget);
    await tester.tap(find.text('刷新'));
    await tester.pump();
    pc.responses.last.complete([null]);
    await tester.pumpAndSettle();
    expect(find.textContaining('无法读取用量'), findsOneWidget);
    await tester.tap(find.text('刷新'));
    await tester.pump();
    pc.responses.last.complete([_row(value: 1)]);
    await tester.pumpAndSettle();
    expect(find.text('已用 1%'), findsOneWidget);
  });

  testWidgets('深色窄屏可显示长窗口，换电脑后忽略旧响应', (tester) async {
    tester.view.physicalSize = const Size(320, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final old = _PC(), pc = _PC();
    await tester.pumpWidget(_app(old, brightness: Brightness.dark));
    await tester.pumpWidget(_app(pc, brightness: Brightness.dark));
    pc.responses.single.complete([
      _row(label: '一个很长的额度窗口名称，用来检查窄屏下的多行排版', value: 125),
    ]);
    await tester.pumpAndSettle();
    old.responses.single.complete([_row(id: '旧电脑', value: 5)]);
    await tester.pumpAndSettle();
    expect(find.textContaining('旧电脑'), findsNothing);
    expect(
      tester.widget<Text>(find.text('已用 100%')).style!.color!.toARGB32(),
      PerchInk.coral.darkColor.toARGB32(),
    );
    expect(tester.takeException(), isNull);
  });
}
