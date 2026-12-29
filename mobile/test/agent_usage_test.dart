import 'dart:async';

import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/agent_provider.dart';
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
  'observedAt': DateTime.now()
      .subtract(const Duration(minutes: 5))
      .millisecondsSinceEpoch,
};

void main() {
  testWidgets('品牌名称、共用图标和未知类型回退与桌面一致', (tester) async {
    const brands = {
      'codex': ('Codex', 'codex'),
      'claude': ('Claude Code', 'claude'),
      'antigravity': ('Antigravity', 'antigravity'),
      'grok': ('Grok', 'grok'),
      'opencode': ('OpenCode', 'opencode'),
      'opencode_go': ('OpenCode Go', 'opencode'),
      'dsh': ('DSH Harness', 'deepseek'),
      'deepseek_api': ('DeepSeek API', 'deepseek'),
      'kimi': ('Kimi Code', 'kimi'),
      'pi': ('Pi', 'pi'),
      'minimax': ('MiniMax', 'minimax'),
      'glm_coding_plan': ('GLM Coding Plan', 'glm'),
      'zcode': ('zcode', 'glm'),
    };
    await tester.pumpWidget(
      CupertinoApp(
        home: Wrap(
          children: [
            for (final type in brands.keys)
              AgentIcon(type, key: ValueKey(type)),
            const AgentIcon('custom'),
          ],
        ),
      ),
    );
    await tester.pumpAndSettle();
    for (final entry in brands.entries) {
      expect(agentName(entry.key), entry.value.$1);
      expect(
        find.descendant(
          of: find.byKey(ValueKey(entry.key)),
          matching: find.image(
            AssetImage('assets/agents/${entry.value.$2}.png'),
          ),
        ),
        findsOneWidget,
      );
    }
    expect(agentName(null), 'Agent');
    expect(agentName('custom'), 'custom');
    expect(find.byIcon(CupertinoIcons.circle), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('跟随桌面连接顺序和可见性，详情读取账户标签与订阅类型', (tester) async {
    final pc = _PC();
    await tester.pumpWidget(_app(pc));
    pc.responses.single.complete([
      _row(id: '已禁用')..['enabled'] = false,
      _row(id: '隐藏')..['visibleInBar'] = false,
      _row(id: '未就绪')..addAll({'kind': 'executor', 'resolvedPath': null}),
      _row(id: 'z')
        ..addAll({'agentType': 'deepseek_api', 'accountLabel': '工作账户'}),
      _row(id: 'b', kind: 'daily_spend', unit: '¥', value: 1.6)..addAll({
        'agentType': 'opencode_go',
        'kind': 'usage_only',
        'displayName': '',
      }),
      _row(id: 'a')..['kind'] = 'executor',
    ]);
    await tester.pumpAndSettle();
    expect(find.byType(PerchPanel), findsNWidgets(3));
    expect(
      tester.getTopLeft(find.text('DeepSeek')).dy,
      lessThan(tester.getTopLeft(find.text('OpenCode Go')).dy),
    );
    expect(find.text('¥1.60 今日'), findsOneWidget);
    await tester.tap(find.text('DeepSeek'));
    await tester.pumpAndSettle();
    expect(find.text('工作账户'), findsOneWidget);
    await tester.tap(find.text('OpenCode Go'));
    await tester.pumpAndSettle();
    expect(find.text('仅用量订阅'), findsOneWidget);
    expect(find.text('Zen 余额'), findsOneWidget);
    expect(find.text('此用量响应中不包含余额'), findsOneWidget);
    await tester.tap(find.text('测试连接 a'));
    await tester.pumpAndSettle();
    expect(find.text('系统默认'), findsOneWidget);
    expect(pc.calls, hasLength(1));
  });

  testWidgets('精简选择最新有效窗口，详细按桌面顺序且切换剩余比例不重查', (tester) async {
    final pc = _PC();
    final now = DateTime.now();
    String after(int minutes) =>
        now.add(Duration(minutes: minutes)).toUtc().toIso8601String();
    await tester.pumpWidget(_app(pc));
    pc.responses.single.complete([
      _row(
        window: '3p-5h',
        label: 'Claude/GPT 5h',
        value: 89.5,
        reset: after(65),
      ),
      _row(
        window: 'weekly',
        label: '周',
        value: 99,
        status: 'stale',
        reset: after(53),
      ),
      _row(
        window: 'gemini-5h',
        label: 'Gemini 5h',
        value: 70,
        reset: after(120),
      ),
      _row(
        window: 'mcp',
        label: 'MCP',
        value: 100,
        status: 'error',
        reset: after(2),
      ),
      _row(window: 'secondary', label: '次要', value: 40),
      _row(window: 'primary', label: '主要', value: 0),
    ]);
    await tester.pumpAndSettle();
    expect(find.text('1小时 5分钟 Claude/GPT'), findsOneWidget);
    expect(find.text('90%'), findsOneWidget);
    await tester.tap(find.text('剩余'));
    await tester.pumpAndSettle();
    expect(find.text('10%'), findsOneWidget);
    expect(_progress(tester), .1);
    await tester.tap(find.text('详细'));
    await tester.pumpAndSettle();
    expect(find.text('53分钟后重置'), findsOneWidget);
    expect(find.text('MCP'), findsNothing);
    final positions = [
      'Gemini 5h',
      '主要',
      '周',
      '次要',
      'Claude/GPT 5h',
    ].map((s) => tester.getTopLeft(find.text(s)).dy).toList();
    expect(positions, orderedEquals(positions.toList()..sort()));
    expect(find.text('11%'), findsOneWidget);
    expect(find.text('100%'), findsOneWidget);
    expect(
      tester.widget<Text>(find.text('30%')).style!.color!.toARGB32(),
      PerchInk.orange.color.toARGB32(),
    );
    expect(
      tester.widget<Text>(find.text('1%')).style!.color!.toARGB32(),
      PerchInk.coral.color.toARGB32(),
    );
    expect(
      tester
          .widgetList<PerchProgress>(find.byType(PerchProgress))
          .map((p) => p.fraction),
      orderedEquals([.3, 1, .02, .6, .11]),
    );
    expect(pc.calls, hasLength(1));
  });

  testWidgets('用量刷新从上次进度平滑过渡，数字只显示新快照并轻弹', (tester) async {
    final pc = _PC();
    await tester.pumpWidget(_app(pc));
    pc.responses.single.complete([_row(value: 20)]);
    await tester.pumpAndSettle();
    expect(_progress(tester), .2);
    final baseline = tester.getTopLeft(find.text('20%')).dy;

    await tester.tap(find.text('刷新'));
    await tester.pump();
    pc.responses.last.complete([_row(value: 85)]);
    await tester.pump();
    await tester.pump();
    expect(find.text('20%'), findsNothing);
    expect(tester.getTopLeft(find.text('85%')).dy, greaterThan(baseline));
    expect(_progress(tester), .2);
    await tester.pump(const Duration(milliseconds: 60));
    expect(_progress(tester), inExclusiveRange(.2, .85));
    await tester.pumpAndSettle();
    expect(_progress(tester), .85);
    expect(tester.getTopLeft(find.text('85%')).dy, baseline);
  });

  testWidgets('减少动态效果时进度和数值即时更新，失效快照不残留旧用量', (tester) async {
    final pc = _PC();
    await tester.pumpWidget(_app(pc, reduced: true));
    pc.responses.single.complete([_row(value: 90)]);
    await tester.pumpAndSettle();
    final baseline = tester.getTopLeft(find.text('90%')).dy;
    await tester.tap(find.text('刷新'));
    await tester.pump();
    pc.responses.last.complete([_row(value: 15)]);
    await tester.pump();
    await tester.pump();
    expect(_progress(tester), .15);
    expect(tester.getTopLeft(find.text('15%')).dy, baseline);
    await tester.tap(find.text('刷新'));
    await tester.pump();
    pc.responses.last.complete([_row(status: 'error', value: 15)]);
    await tester.pumpAndSettle();
    expect(find.text('15%'), findsNothing);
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
    expect(find.text('0%'), findsOneWidget);
  });

  testWidgets('精简展示最紧张窗口，按连接展开额度、积分、余额、今日消费和相对时间', (tester) async {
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
        reset: DateTime.now()
            .add(const Duration(hours: 52))
            .toUtc()
            .toIso8601String(),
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
    expect(find.text('90% 8 积分'), findsOneWidget);
    expect(find.text('¥3.50'), findsOneWidget);
    expect(find.text('5h'), findsNothing);
    await tester.tap(find.text('测试连接 a'));
    await tester.pumpAndSettle();
    expect(
      tester.getTopLeft(find.text('5h')).dy,
      lessThan(tester.getTopLeft(find.text('每周')).dy),
    );
    expect(
      tester.widget<Text>(find.text('70%')).style!.color!.toARGB32(),
      PerchInk.orange.color.toARGB32(),
    );
    expect(
      tester.widget<Text>(find.text('90%')).style!.color!.toARGB32(),
      PerchInk.coral.color.toARGB32(),
    );
    expect(find.text('2天 4小时后重置'), findsOneWidget);
    expect(find.text('更新于 5分钟前'), findsOneWidget);
    expect(find.text('积分'), findsOneWidget);
    expect(find.text('可用积分 8'), findsOneWidget);
    await tester.tap(find.text('测试连接 b'));
    await tester.pumpAndSettle();
    expect(find.text('可用积分 8'), findsNothing);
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
    expect(find.text('0% MCP'), findsOneWidget);
    await tester.tap(find.text('测试连接 a'));
    await tester.pumpAndSettle();
    expect(find.text('不可用'), findsNothing);
    expect(find.text('查询失败'), findsNothing);
    expect(find.text('5h'), findsNothing);
    expect(find.textContaining('重置'), findsNothing);
    expect(find.textContaining('¥'), findsNothing);
    expect(find.text('0%'), findsOneWidget);
    expect(find.textContaining('%'), findsOneWidget);
    expect(find.text('系统默认'), findsNothing);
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
    expect(find.text('21%'), findsOneWidget);
    await tester.tap(find.text('刷新'));
    await tester.pump();
    pc.responses.last.complete([_row(value: 32)]);
    await tester.pumpAndSettle();
    expect(find.text('21%'), findsNothing);
    expect(find.text('32%'), findsOneWidget);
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
    expect(find.text('1%'), findsOneWidget);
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
    await tester.tap(find.text('详细'));
    await tester.pumpAndSettle();
    expect(find.textContaining('一个很长'), findsOneWidget);
    expect(
      tester.widget<Text>(find.text('100%')).style!.color!.toARGB32(),
      PerchInk.coral.darkColor.toARGB32(),
    );
    expect(tester.takeException(), isNull);
  });
}
