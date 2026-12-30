import 'dart:async';
import 'package:flutter/cupertino.dart';
import 'package:flutter/services.dart';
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
  RowData? next, actionReply;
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
      case '/agent/models':
        return <RowData>[
          {
            'agentType': 'codex',
            'connection': 'codex',
            'model': 'm',
            'label': '测试模型',
            'efforts': ['low', 'high'],
            'supportsFast': true,
          },
        ];
      case '/agent/action':
        return actionReply ?? <String, dynamic>{'ok': true};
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
  Future<void> showThread(WidgetTester t, _PC pc) async {
    await t.binding.setSurfaceSize(const Size(340, 940));
    addTearDown(() => t.binding.setSurfaceSize(null));
    await t.pumpWidget(
      CupertinoApp(
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context).copyWith(disableAnimations: true),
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
  }

  testWidgets('先规划模式在执行增量到达时显示交接、执行模型和步骤，约值仅供回复展示', (t) async {
    final pc = _PC()
      ..next = {
        'mobileActions': true,
        'mode': 'plan_only',
        'runId': 'exec',
        'startedAt': 201,
        'elapsedMs': 61000,
        'latestImplementingAt': 201,
        'stage': 'implementing',
        'runModel': 'm2',
        'runLabel': '实际执行模型',
        'runAgentType': 'claude',
        'liveText': '开工',
        'liveProgress': <String, dynamic>{
          'handoffPlanVersion': 2,
          'progress': <String, dynamic>{
            'steps': <RowData>[
              {'name': '读取文件', 'phase': 'running'},
            ],
          },
        },
        'messages': <RowData>[
          {
            'id': 'u',
            'seq': 1,
            'role': 'user',
            'content': '规划',
            'createdAt': 1,
          },
          {
            'id': 'p',
            'seq': 2,
            'role': 'assistant',
            'kind': 'plan',
            'content': '方案',
            'createdAt': 200,
            'agentType': 'codex',
            'model': 'm1',
            'estimatedTokens': 1234,
          },
        ],
      };
    await showThread(t, pc);
    pc.next!.remove('messages');
    expect(find.text('规划方案'), findsOneWidget);
    expect(find.text('协作实现'), findsOneWidget);
    expect(find.text('已批准并交接执行'), findsOneWidget);
    expect(find.textContaining('已附带批准方案 v2'), findsOneWidget);
    expect(find.text('实际执行模型'), findsOneWidget);
    expect(find.textContaining('输入 '), findsNothing);
    await t.tap(find.text('工作了 1 分 1 秒 · 1 步'));
    await t.pumpAndSettle();
    expect(find.text('进行中'), findsOneWidget);
    await t.tap(find.text('约 1.2k tokens'));
    await t.pumpAndSettle();
    expect(find.textContaining('估算约 1234 tokens'), findsOneWidget);
    await t.pumpWidget(const SizedBox());
  });

  testWidgets('底栏显示时间和同轮用量，复制分享、引用与钉选均触发实际操作', (t) async {
    final copies = <String>[];
    final messenger = t.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') {
        copies.add(call.arguments['text']);
      }
      return null;
    });
    addTearDown(
      () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
    );
    final time = DateTime(
      DateTime.now().year,
      3,
      4,
      8,
      9,
    ).millisecondsSinceEpoch;
    final pc = _PC()
      ..next = {
        'mobileActions': true,
        'mode': 'direct',
        'messages': <RowData>[
          {
            'id': 'u',
            'role': 'user',
            'seq': 1,
            'createdAt': time,
            'content': '问题',
            'runId': 'r',
          },
          {
            'id': 'a',
            'role': 'assistant',
            'seq': 2,
            'createdAt': time,
            'content': '回答',
            'runId': 'r',
            'agentType': 'codex',
            'stage': 'implementing',
            'usage': <String, dynamic>{
              'input': 1200,
              'cached': 900,
              'cacheWrite': 100,
              'output': 200,
              'thought': 100,
              'total': 1500,
              'cost': 0.12,
            },
          },
        ],
      };
    await showThread(t, pc);
    pc.next = {'mobileActions': true, 'mode': 'direct'};
    expect(find.text('协作实现'), findsNothing);
    expect(find.text('3月4日 08:09'), findsNWidgets(2));
    for (final title in ['输入 1.2k · 缓存 900 (75%)', '1.5k tokens']) {
      await t.tap(find.text(title));
      await t.pumpAndSettle();
      expect(find.text('缓存读取 900 tokens（命中 75%）'), findsOneWidget);
      expect(find.text('合计 1500 tokens'), findsOneWidget);
      expect(find.text('费用 \$0.1200'), findsOneWidget);
      await t.tap(find.text('完成'));
      await t.pumpAndSettle();
    }
    await t.tap(find.byIcon(CupertinoIcons.doc_on_doc).last);
    await t.pumpAndSettle();
    expect(find.text('已复制'), findsOneWidget);
    await t.tap(find.byIcon(CupertinoIcons.doc_on_doc));
    await t.pumpAndSettle();
    expect(copies, unorderedEquals(['问题', '回答']));
    await t.tap(find.byIcon(CupertinoIcons.share));
    await t.pumpAndSettle();
    expect(copies.last, '### Codex · 3月4日 08:09\n\n回答');
    expect(find.text('已复制 Markdown'), findsOneWidget);
    await t.enterText(find.byType(CupertinoTextField), '已有草稿');
    await t.tap(find.byIcon(CupertinoIcons.reply));
    await t.pumpAndSettle();
    expect(
      t
          .widget<CupertinoTextField>(find.byType(CupertinoTextField))
          .controller!
          .text,
      '已有草稿\n\n> 回答\n\n',
    );
    await t.tap(find.byIcon(CupertinoIcons.pin));
    await t.pumpAndSettle();
    pc.next = {
      'mobileActions': true,
      'constraints': <RowData>[
        {'sourceMsgId': 'u', 'id': 'pin-1', 'text': '问题'},
      ],
    };
    await t.tap(find.text('钉选为硬约束'));
    await t.pumpAndSettle();
    await t.tap(find.byIcon(CupertinoIcons.pin_fill));
    await t.pumpAndSettle();
    final actions = pc.calls
        .where((c) => c.$1 == '/agent/action')
        .map((c) => c.$2)
        .toList();
    expect(actions.map((c) => c['action']), [
      'pinConstraint',
      'unpinConstraint',
    ]);
    expect(actions.first['messageId'], 'u');
    expect(actions.last['constraintId'], 'pin-1');
    expect(pc.calls.where((c) => c.$1 == '/agent/send'), isEmpty);
    await t.pumpWidget(const SizedBox());
  });

  test('跨页旧提问只关联本轮真实用量，不跨过下一条提问', () async {
    final pc = _PC()
      ..next = {
        'more': true,
        'messages': <RowData>[
          {
            'role': 'assistant',
            'seq': 5,
            'runId': 'r',
            'usage': <String, dynamic>{'input': 200},
          },
        ],
      };
    final feed = AgentFeed(pc, AgentMemory(), () {});
    addTearDown(feed.dispose);
    await feed.refresh();
    pc.next = {
      'messages': <RowData>[
        {'role': 'user', 'seq': 1},
        {'role': 'assistant', 'seq': 2, 'estimatedTokens': 42},
        {'role': 'user', 'seq': 3},
        {'role': 'system', 'seq': 4},
      ],
    };
    await feed.refresh(older: true);
    expect(feed.messages.first['usage'], isNull);
    expect(feed.messages[2]['usage']['input'], 200);
  });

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

  test('带同轮标识的提问不遮挡流式内容，成功后只提交一次排队消息', () async {
    final pc = _PC()
      ..next = {
        'mobileActions': true,
        'runId': 'first',
        'liveText': '增量',
        'liveProgress': <String, dynamic>{'activity': '检查中'},
        'messages': <RowData>[
          {'id': 'u', 'seq': 1, 'role': 'user', 'runId': 'first'},
        ],
      };
    final feed = AgentFeed(pc, AgentMemory(), () {});
    addTearDown(feed.dispose);
    await feed.refresh();
    expect(feed.live, '增量');
    pc.next = {'mobileActions': true, 'runId': 'first', 'liveProgress': null};
    await feed.refresh();
    expect(feed.liveProgress?['activity'], '检查中');
    await feed.send('继续');
    await feed.send('第二条');
    feed.editQueue(1, up: true);
    expect(feed.queue.first['content'], '第二条');
    feed.editQueue(1, edit: true);
    expect(feed.memory.drafts[feed.selected], '继续');
    pc.next = {
      'mobileActions': true,
      'lastRunId': 'first',
      'runStatus': 'succeeded',
      'messages': <RowData>[
        {
          'id': 'a',
          'runId': 'first',
          'role': 'assistant',
          'seq': 2,
          'usage': {'input': 82},
        },
      ],
    };
    await feed.refresh();
    await Future<void>.delayed(Duration.zero);
    await feed.refresh();
    expect(feed.queue, isEmpty);
    expect(feed.messages.first['usage']['input'], 82);
    final sent = pc.calls.singleWhere((c) => c.$1 == '/agent/send').$2;
    expect(sent['content'], '第二条');
    expect(sent['after'], 'first');
  });

  for (final scenario in ['cancel', 'other', 'unknown', 'approval']) {
    test('排队遇到 $scenario 后保留待核对消息，不随下一轮重发', () async {
      final pc = _PC()..next = {'mobileActions': true, 'runId': 'first'};
      final feed = AgentFeed(pc, AgentMemory(), () {});
      addTearDown(feed.dispose);
      await feed.refresh();
      await feed.send('待核对消息');
      if (scenario == 'cancel') {
        await feed.action('cancel', feed.detail!);
        expect(
          pc.calls.singleWhere((c) => c.$1 == '/agent/action').$2['runId'],
          'first',
        );
      }
      pc.fail = scenario == 'unknown';
      pc.next = {
        'mobileActions': true,
        'lastRunId': scenario == 'other' ? 'other' : 'first',
        'runStatus': 'succeeded',
        if (scenario == 'approval') 'status': 'awaiting_plan_approval',
      };
      await feed.refresh();
      await Future<void>.delayed(Duration.zero);
      expect(feed.queue.single['after'], isNull);
      pc.fail = false;
      pc.next = {
        'mobileActions': true,
        'lastRunId': 'r',
        'runStatus': 'succeeded',
      };
      await feed.send('手动新消息');
      await feed.refresh();
      expect(feed.queue.single['content'], '待核对消息');
      expect(
        pc.calls.where(
          (c) => c.$1 == '/agent/send' && c.$2['content'] == '待核对消息',
        ),
        hasLength(scenario == 'unknown' ? 1 : 0),
      );
    });
  }

  testWidgets('深色窄屏显示执行步骤，切换规划模型和快速模式只发送允许字段', (t) async {
    await t.binding.setSurfaceSize(const Size(320, 680));
    addTearDown(() => t.binding.setSurfaceSize(null));
    final pc = _PC()
      ..next = {
        'mobileActions': true,
        'mode': 'direct',
        'permissionMode': 'default',
        'messages': <RowData>[
          {
            'id': 'a',
            'seq': 2,
            'createdAt': 100,
            'role': 'assistant',
            'agentType': 'codex',
            'content': '完成',
            'startedAt': 1,
            'endedAt': 2010,
            'thinking': '过程摘要',
            'usage': <String, dynamic>{
              'total': 345,
              'input': 300,
              'cached': 150,
              'output': 45,
            },
            'progress': <String, dynamic>{
              'steps': <RowData>[
                {'name': '检查文件', 'phase': 'completed'},
              ],
            },
          },
        ],
      };
    await t.pumpWidget(
      CupertinoApp(
        theme: const CupertinoThemeData(brightness: Brightness.dark),
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context).copyWith(
            textScaler: const TextScaler.linear(1.3),
            disableAnimations: true,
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
    await t.tap(find.textContaining('1 步'));
    await t.pumpAndSettle();
    expect(find.text('检查文件'), findsOneWidget);
    expect(find.text('过程摘要'), findsOneWidget);
    await t.tap(find.byIcon(CupertinoIcons.slider_horizontal_3));
    await t.pumpAndSettle();
    await t.tap(find.text('先规划'));
    await t.pumpAndSettle();
    await t.tap(find.text('测试模型'));
    await t.pumpAndSettle();
    await t.tap(find.byType(CupertinoSwitch));
    await t.pumpAndSettle();
    await t.tap(find.text('完成'));
    await t.pumpAndSettle();
    await t.enterText(find.byType(CupertinoTextField), '分析一下');
    await t.pump();
    await t.tap(find.byIcon(CupertinoIcons.arrow_up_circle_fill));
    await t.pumpAndSettle();
    final body = pc.calls.singleWhere((c) => c.$1 == '/agent/send').$2;
    expect(body['mode'], 'plan_only');
    expect(body.containsKey('permissionMode'), isFalse);
    expect(body['selection'], {
      'model': 'm',
      'connection': 'codex',
      'effort': 'high',
      'fast': true,
    });
    await t.pumpWidget(const SizedBox());
  });

  testWidgets('BUG 只创建会话并提取可见正文，不发起执行', (t) async {
    final pc = _PC();
    String? created, prompt;
    final item = {
      ...blank(2),
      'title': '登录失败',
      'revision': 1,
      'steps':
          '<p>第一步</p><script>private-script</script><p>第二步</p><img src="https://example.invalid/private-url" />',
    };
    await t.pumpWidget(
      CupertinoApp(
        home: Builder(
          builder: (ctx) => CupertinoButton(
            onPressed: () => Navigator.push(
              ctx,
              CupertinoPageRoute<bool>(
                builder: (_) => Editor(
                  pc: pc,
                  k: 2,
                  item: item,
                  onAgentDraft: (id, text) {
                    created = id;
                    prompt = text;
                  },
                ),
              ),
            ),
            child: const Text('详情'),
          ),
        ),
      ),
    );
    await t.tap(find.text('详情'));
    await t.pumpAndSettle();
    await t.ensureVisible(find.text('交给 Agent Hub'));
    await t.pumpAndSettle();
    await t.tap(find.text('交给 Agent Hub'));
    await t.pumpAndSettle();
    await t.tap(find.text('测试项目'));
    await t.pumpAndSettle();
    expect(created, 'BUG · 登录失败');
    expect(prompt, contains('第一步\n第二步'));
    expect(prompt, isNot(contains('private-')));
    expect(pc.calls.where((e) => e.$1 == '/agent/send'), isEmpty);
    expect(pc.calls.singleWhere((e) => e.$1 == '/agent/create').$2, {
      'projectId': 'p',
      'title': 'BUG · 登录失败',
    });
  });

  testWidgets('结构化多选回答不附加输入框的草稿或文件', (t) async {
    final pc = _PC()
      ..next = {
        'mobileActions': true,
        'messages': <RowData>[
          {
            'id': 'a',
            'seq': 2,
            'createdAt': 100,
            'role': 'assistant',
            'agentType': 'codex',
            'content': '选择要检查的端',
            'progress': <String, dynamic>{
              'questions': <RowData>[
                {
                  'title': '要覆盖哪些平台？',
                  'multi': true,
                  'options': <RowData>[
                    {'label': '安卓', 'description': '适配安卓'},
                    {'label': '苹果', 'recommended': true},
                  ],
                },
              ],
            },
          },
        ],
      };
    final memory = AgentMemory()
      ..drafts['手机上问答'] = '未完成的草稿'
      ..files['手机上问答'] = {'name': '未提交.txt', 'bytes': 'YWJj'};
    await t.pumpWidget(
      CupertinoApp(
        home: CupertinoPageScaffold(
          child: AgentHubPage(pc: pc, memory: memory, onDisconnect: () {}),
        ),
      ),
    );
    await t.pumpAndSettle();
    expect(find.text('推荐'), findsOneWidget);
    expect(find.text('适配安卓'), findsOneWidget);
    for (final label in ['安卓', '苹果', '提交回答']) {
      await t.ensureVisible(find.text(label));
      await t.tap(find.text(label));
      await t.pumpAndSettle();
    }
    final body = pc.calls.singleWhere((c) => c.$1 == '/agent/send').$2;
    expect(body['content'], contains('安卓'));
    expect(body['content'], contains('苹果'));
    expect(body.containsKey('file'), isFalse);
    expect(memory.files['手机上问答'], isNotNull);
    expect(memory.drafts['手机上问答'], '未完成的草稿');
    await t.pumpWidget(const SizedBox());
  });

  for (final changed in [true, false]) {
    test('批准后${changed ? '会话变更就停止' : '按电脑确认的方案版本交接'}', () async {
      final pc = _PC()
        ..next = {
          'mobileActions': true,
          'mode': 'plan_and_implement',
          'messages': <RowData>[
            {'id': 'plan', 'role': 'assistant', 'kind': 'plan', 'seq': 8},
          ],
        };
      final feed = AgentFeed(pc, AgentMemory(), () {});
      addTearDown(feed.dispose);
      await feed.refresh();
      pc.actionReply = {'ok': true, 'revision': 9, 'planVersion': 2};
      pc.next = {
        'mobileActions': true,
        'revision': changed ? 10 : 9,
        'planVersion': 2,
      };
      await feed.approve(feed.messages.last, execute: true, approved: false);
      final approve = pc.calls.singleWhere((c) => c.$1 == '/agent/action').$2;
      expect(approve['messageId'], 'plan');
      expect(approve['revision'], 8);
      final sent = pc.calls.where((c) => c.$1 == '/agent/send');
      if (changed) {
        expect(sent, isEmpty);
      } else {
        expect(sent.single.$2['planVersion'], 2);
        expect(sent.single.$2['executePlan'], true);
        expect(sent.single.$2['revision'], 9);
      }
    });
  }
}
