import 'dart:async';
import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/agent_feed.dart';
import 'package:perch_mobile/agent_hub.dart' show AgentHubPage;
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/main.dart';
import 'package:perch_mobile/perch_ui.dart';
import 'package:perch_mobile/recorder.dart';

class _Recorder extends Recorder {
  @override
  Future<void> init() async {}
}

class _PC extends Desktop {
  @override
  bool connected = true;
  @override
  String? owner = 'test';
  @override
  Future<void> init() async {}
  final calls = <(String, RowData)>[];
  bool deny = false, fail = false;
  final items = <RowData>[
    for (final id in ['手机上问答', '讨论计划'])
      {
        'id': id,
        'title': id,
        'projectId': 'p',
        'updatedAt': 123,
        'pinned': false,
      },
  ];
  RowData? next;
  Completer<RowData>? pending, reply;
  @override
  Future<dynamic> post(String path, RowData body) async {
    calls.add((path, body));
    if (deny) throw const AgentRequestError(403);
    switch (path) {
      case '/list':
      case '/agent/usage':
        return [];
      case '/agent/index':
        return <String, dynamic>{
          'projects': <RowData>[
            {'id': 'p', 'name': '测试项目'},
          ],
          'conversations': items,
        };
      case '/agent/create':
        final title = body['title'];
        items.insert(0, {
          'id': title,
          'title': title,
          'projectId': 'p',
          'updatedAt': 125,
        });
        return <String, dynamic>{'id': title};
      case '/agent/send':
        if (fail) throw TimeoutException('未知');
        if (reply != null) return reply!.future;
        return <String, dynamic>{'runId': 'r'};
      case '/agent/chat':
        if (pending != null) return pending!.future;
        final id = body['id'];
        return <String, dynamic>{
          'id': id,
          'title': id,
          'stamp': 's',
          'revision': 8,
          'messages': <RowData>[
            if (body['after'] == null) ...[
              {
                'id': '1',
                'seq': 1,
                'role': 'user',
                'content': '提问 $id',
                'createdAt': 123,
              },
              {
                'id': '2',
                'seq': 2,
                'role': 'assistant',
                'content':
                    '**回复**\n\n```dart\nprint(1);\n```\n\n![附件](https://example.invalid/test.png)',
                'createdAt': 124,
                'agentType': 'codex',
                'model': 'gpt-historical',
              },
            ],
          ],
          ...?next,
        };
      default:
        throw StateError(path);
    }
  }
}

void main() {
  testWidgets('深色窄屏减少动态效果时，实时回复、折叠和搜索仍可用', (t) async {
    await t.binding.setSurfaceSize(const Size(320, 660));
    addTearDown(() => t.binding.setSurfaceSize(null));
    final pc = _PC()
      ..next = {
        'runId': 'r',
        'runAgentType': 'codex',
        'runModel': '实时模型',
        'liveText': '正在同步内容',
      };
    pc.items.first['status'] = 'planning';
    await t.pumpWidget(
      CupertinoApp(
        theme: const CupertinoThemeData(brightness: Brightness.dark),
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context).copyWith(
            disableAnimations: true,
            textScaler: const TextScaler.linear(1.3),
          ),
          child: child!,
        ),
        home: CupertinoPageScaffold(
          child: AgentHubPage(
            pc: pc,
            memory: AgentMemory(),
            onDisconnect: () {},
          ),
        ),
      ),
    );
    await t.pumpAndSettle();
    expect(find.text('正在回复…'), findsOneWidget);
    expect(find.byType(CupertinoActivityIndicator), findsNothing);
    expect(
      find.ancestor(of: find.text('实时模型'), matching: find.byType(PerchPanel)),
      findsOneWidget,
    );
    await t.tap(find.byIcon(CupertinoIcons.sidebar_left));
    await t.pumpAndSettle();
    expect(find.byType(CupertinoActivityIndicator), findsNothing);
    await t.tap(find.text('测试项目').last);
    await t.pumpAndSettle();
    expect(find.text('讨论计划'), findsNothing);
    expect(
      t.widget<AnimatedRotation>(find.byType(AnimatedRotation)).duration,
      Duration.zero,
    );
    await t.enterText(find.byType(CupertinoSearchTextField), '讨论');
    await t.pumpAndSettle();
    expect(find.text('讨论计划'), findsOneWidget);
    await t.tap(find.text('讨论计划'));
    await t.pumpAndSettle();
    expect(find.byType(CupertinoSearchTextField), findsNothing);
    expect(pc.calls.last.$2['id'], '讨论计划');
    await t.pumpWidget(const SizedBox());
  });

  testWidgets('手机底栏进入 Agent，抽屉切换、草稿、问答、新建及用量', (t) async {
    await t.binding.setSurfaceSize(const Size(350, 740));
    addTearDown(() => t.binding.setSurfaceSize(null));
    final pc = _PC();
    await t.pumpWidget(
      CupertinoApp(
        home: Workbench(
          mode: Brightness.light,
          change: (_) {},
          desktop: pc,
          recorder: _Recorder(),
        ),
      ),
    );
    await t.pumpAndSettle();
    await t.tap(find.text('Agent'));
    await t.pumpAndSettle();
    expect(find.text('提问 手机上问答'), findsOneWidget);
    expect(find.text('[图片 · 附件]'), findsOneWidget);
    expect(find.text('Codex'), findsOneWidget);
    expect(find.text('gpt-historical'), findsOneWidget);
    expect(
      find.image(const AssetImage('assets/agents/codex.png')),
      findsOneWidget,
    );
    await t.enterText(find.byType(CupertinoTextField), '草稿');
    await t.tap(find.byIcon(CupertinoIcons.sidebar_left));
    await t.pumpAndSettle();
    await t.tap(find.text('测试项目').last);
    await t.pumpAndSettle();
    expect(find.text('讨论计划'), findsNothing);
    await t.tap(find.text('测试项目').last);
    await t.pumpAndSettle();
    await t.tap(find.text('讨论计划'));
    await t.pumpAndSettle();
    expect(find.text('提问 讨论计划'), findsOneWidget);
    expect(find.text('草稿'), findsNothing);
    await t.enterText(find.byType(CupertinoTextField), '继续');
    await t.pump();
    await t.tap(find.byIcon(CupertinoIcons.arrow_up_circle_fill));
    await t.pumpAndSettle();
    final send = pc.calls.singleWhere((v) => v.$1 == '/agent/send').$2;
    expect(send['content'], '继续');
    expect(send['id'], '讨论计划');
    expect(send['revision'], 8);
    expect(find.text('继续'), findsNothing);
    await t.tap(find.byIcon(CupertinoIcons.square_pencil));
    await t.pumpAndSettle();
    await t.enterText(find.byType(CupertinoTextField).last, '新对话');
    await t.tap(find.text('创建'));
    await t.pumpAndSettle();
    expect(find.text('新对话'), findsOneWidget);
    await t.tap(find.byIcon(CupertinoIcons.chart_bar_alt_fill));
    await t.pumpAndSettle();
    expect(find.text('智能体用量'), findsOneWidget);
    await t.pageBack();
    await t.pumpAndSettle();
    await t.tap(find.byIcon(CupertinoIcons.sidebar_left));
    await t.pumpAndSettle();
    await t.tap(find.text('手机上问答'));
    await t.pumpAndSettle();
    expect(find.text('草稿'), findsOneWidget);
    pc.deny = true;
    await t.pump(const Duration(seconds: 2));
    await t.pumpAndSettle();
    expect(find.text('需要电脑授权'), findsOneWidget);
    expect(find.text('草稿'), findsNothing);
    await t.pumpWidget(const SizedBox());
  });

  testWidgets('分段回复和历史消息分别显示自己的图标和模型', (t) async {
    final pc = _PC()
      ..next = {
        'runId': 'r',
        'runModel': 'sonnet-live',
        'runAgentType': 'claude',
        'liveText': '分段回复',
      };
    await t.pumpWidget(
      CupertinoApp(
        home: Workbench(
          mode: Brightness.dark,
          change: (_) {},
          desktop: pc,
          recorder: _Recorder(),
        ),
      ),
    );
    await t.pumpAndSettle();
    await t.tap(find.text('Agent'));
    await t.pump();
    await t.pump(const Duration(milliseconds: 300));
    expect(find.text('sonnet-live'), findsOneWidget);
    expect(find.text('Claude Code'), findsOneWidget);
    expect(
      find.image(const AssetImage('assets/agents/claude.png')),
      findsOneWidget,
    );
    expect(find.text('gpt-historical'), findsOneWidget);
    pc.next = {
      'messages': <RowData>[
        {
          'id': '3',
          'seq': 3,
          'role': 'assistant',
          'content': '完整回复',
          'createdAt': 128,
          'agentType': 'claude',
          'model': 'sonnet-actual',
          'runId': 'r',
        },
      ],
    };
    await t.pump(const Duration(seconds: 1));
    await t.pumpAndSettle();
    expect(find.text('sonnet-actual'), findsOneWidget);
    expect(find.text('sonnet-live'), findsNothing);
    expect(find.text('gpt-historical'), findsOneWidget);
    await t.pumpWidget(const SizedBox());
  });

  test('切换底栏时同一草稿只能发一次，迟到的成功回执保留后来编辑的内容', () async {
    final pc = _PC()..reply = Completer<RowData>();
    final memory = AgentMemory();
    final first = AgentFeed(pc, memory, () {});
    await first.refresh();
    memory.drafts[first.selected!] = '继续';
    final sending = first.send('继续');
    first.dispose();
    final next = AgentFeed(pc, memory, () {});
    addTearDown(next.dispose);
    await next.refresh();
    expect(next.canSend, isFalse);
    await next.send('继续');
    memory.drafts[next.selected!] = '下一句';
    pc.reply!.complete({'runId': 'r'});
    await sending;
    expect(pc.calls.where((v) => v.$1 == '/agent/send'), hasLength(1));
    expect(memory.drafts[next.selected!], '下一句');
  });

  test('延迟返回的旧会话不能覆盖新会话，未知结果不重发', () async {
    final pc = _PC();
    final feed = AgentFeed(pc, AgentMemory(), () {});
    addTearDown(feed.dispose);
    await feed.refresh();
    final late = pc.pending = Completer<RowData>();
    final old = feed.refresh();
    pc.pending = null;
    feed.select('讨论计划');
    await Future<void>.delayed(Duration.zero);
    late.complete({'id': '手机上问答', 'messages': []});
    await old;
    expect(feed.detail?['id'], '讨论计划');
    pc.fail = true;
    feed.memory.drafts['讨论计划'] = '继续';
    await feed.send('继续');
    await feed.refresh();
    expect(feed.memory.drafts['讨论计划'], '继续');
    expect(feed.writeNotice, isNotEmpty);
    expect(pc.calls.where((v) => v.$1 == '/agent/send'), hasLength(1));
  });

  test('向上翻页并接收电脑分段回复，完成后只展示最终消息', () async {
    final pc = _PC()..next = {'more': true};
    final feed = AgentFeed(pc, AgentMemory(), () {});
    addTearDown(feed.dispose);
    await feed.refresh();
    expect(feed.more, isTrue);
    pc.next = {
      'messages': <RowData>[
        {'seq': 0},
      ],
    };
    await feed.refresh(older: true);
    expect(pc.calls.last.$2['before'], 1);
    pc.next = {'runId': 'r', 'liveText': '第一段'};
    await feed.refresh();
    expect(pc.calls.last.$2['after'], 2);
    expect(feed.live, '第一段');
    expect(feed.canSend, isFalse);
    pc.next = {'runId': 'r', 'liveText': null};
    await feed.refresh();
    expect(feed.live, '第一段');
    pc.next = {
      'messages': <RowData>[
        {'seq': 3, 'runId': 'r', 'content': '完整回复'},
      ],
    };
    await feed.refresh();
    expect(feed.live, isEmpty);
    expect(feed.messages.map((v) => v['seq']), [0, 1, 2, 3]);
    expect(feed.canSend, isTrue);
  });
}
