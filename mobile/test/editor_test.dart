import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/main.dart';

const sampleImage =
    'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';

class FakeDesktop extends Desktop {
  @override
  String? owner = 'original';
  @override
  bool get connected => true;
  final writes = <RowData>[];
  final images = <String>[];

  bool emptyReply = false;
  @override
  Future<dynamic> post(String path, RowData body) async {
    if (path == '/task-image' || path == '/bug-image') {
      images.add('$path/${body['source']}');
      return {'dataUrl': sampleImage};
    }
    if (path == '/list' && body['kind'] == 'project') {
      return <RowData>[
        {'id': 'local', 'name': '本地项目', 'source': 'local'},
        {'id': 'remote', 'name': '研发', 'source': 'zentao', 'connectionId': 'c'},
        {'id': 'other', 'name': '外部', 'source': 'zentao', 'connectionId': 'b'},
      ];
    }
    if (path == '/bug-assignees') {
      return [
        {'account': 'a', 'realname': '小林'},
      ];
    }
    writes.add(body);
    if (emptyReply) return null;
    return path == '/delete' ? {'ok': true} : {...body['item'], 'revision': 2};
  }
}

Future<FakeDesktop> open(
  WidgetTester t,
  int kind,
  RowData item, {
  bool create = false,
}) async {
  final pc = FakeDesktop();
  await t.pumpWidget(
    CupertinoApp(
      home: Builder(
        builder: (c) => CupertinoButton(
          onPressed: () => Navigator.of(c).push(
            CupertinoPageRoute(
              builder: (_) => Editor(
                pc: pc,
                k: kind,
                item: create
                    ? null
                    : {...blank(kind), 'title': '原始标题', 'revision': 1, ...item},
              ),
            ),
          ),
          child: const Text('打开'),
        ),
      ),
    ),
  );
  await tap(t, '打开');
  return pc;
}

Future<void> tap(WidgetTester t, String text) async {
  await t.tap(find.text(text).last);
  await t.pumpAndSettle();
}

void main() {
  for (final (kind, field, label) in [
    (2, 'steps', '复现步骤'),
    (3, 'notes', '备注'),
    (4, 'description', '需求描述'),
  ]) {
    testWidgets('$label 详情直接显示段落、链接和图片，改标题不写回正文', (t) async {
      await t.binding.setSurfaceSize(const Size(375, 850));
      addTearDown(() => t.binding.setSurfaceSize(null));
      final src = kind == 4 ? sampleImage : '%7B946.png%7D';
      final text =
          '<p><strong>开发说明</strong><br/><a target="_blank" href="https://example.test/doc">原型</a>&nbsp;链接</p><img src="$src"><p>迁移依赖</p>';
      final pc = await open(t, kind, {
        field: text,
        if (kind != 4) 'source': 'zentao',
      });
      expect(find.text(label), findsOneWidget);
      expect(find.text('开发说明'), findsOneWidget);
      expect(find.text('原型'), findsOneWidget);
      expect(find.text('迁移依赖'), findsOneWidget);
      expect(find.textContaining('<p>'), findsNothing);
      expect(find.byType(Image), findsOneWidget);
      expect(pc.images, [
        if (kind != 4) '/${kind == 3 ? "task" : "bug"}-image/$src',
      ]);
      await t.enterText(find.byType(CupertinoTextField).first, '改名');
      await tap(t, '保存');
      if (kind != 4) await tap(t, '确认');
      expect(pc.writes.single['item'].containsKey(field), isFalse);
    });
  }

  testWidgets('本地 BUG 编辑富文本后保留格式标记和图片', (t) async {
    final pc = await open(t, 2, {
      'steps': '<p>原步骤</p><img src="$sampleImage">',
      'stepsFormat': 'html',
    });
    await tap(t, '编辑正文');
    await t.enterText(find.byType(CupertinoTextField).last, '修改步骤');
    await tap(t, '保存');
    final item = pc.writes.single['item'];
    expect(item['steps'], contains('<p>修改步骤</p>'));
    expect(item['steps'], contains(sampleImage));
    expect(item['stepsFormat'], 'html');
  });

  testWidgets('新建禅道执行必须填起止日期，确认后才提交排期和提醒', (t) async {
    await t.binding.setSurfaceSize(const Size(360, 850));
    addTearDown(() => t.binding.setSurfaceSize(null));
    final pc = await open(t, 3, {}, create: true);
    expect(find.text('新建任务'), findsOneWidget);
    await t.enterText(find.byType(CupertinoTextField).first, '测试执行');
    await tap(t, '所属项目');
    await tap(t, '研发 · 禅道项目');
    await tap(t, '保存');
    expect(find.text('禅道执行需要填写开始和结束日期'), findsOneWidget);
    expect(pc.writes, isEmpty);
    await tap(t, '结束日期');
    await tap(t, '确定');
    await t.tap(find.byType(CupertinoSwitch).last);
    await t.pumpAndSettle();
    await tap(t, '提醒时间');
    await tap(t, '提前 1 小时');
    await tap(t, '保存');
    expect(pc.writes, isEmpty);
    await tap(t, '确认');
    final request = pc.writes.single;
    expect(request['action'], 'createExecution');
    final item = request['item'];
    expect(item['revision'], 0);
    expect(item['projectId'], 'remote');
    expect(item['status'], 'todo');
    expect(item['reminder'], {'enabled': true, 'advanceMinutes': 60});
    final schedule = item['schedule'];
    expect(schedule['kind'], 'all_day');
    expect(
      DateTime.parse(
        schedule['end'],
      ).difference(DateTime.parse(schedule['start'])),
      const Duration(days: 1),
    );
  });

  testWidgets('禅道任务仅可切换同连接项目，改名保留跨日排期和图文原文', (t) async {
    final pc = await open(t, 3, {
      'projectId': 'remote',
      'connectionId': 'c',
      'source': 'zentao',
      'notes': '<p>说明</p><img src="%7B946.png%7D">',
      'schedule': {
        'start': '2026-12-01',
        'end': '2026-12-05',
        'kind': 'all_day',
        'timezone': 'Asia/Shanghai',
      },
    });
    expect(find.text('禅道'), findsNothing);
    expect(find.text('2026-12-04'), findsOneWidget);
    await tap(t, '所属项目');
    expect(find.text('外部 · 禅道项目'), findsNothing);
    await tap(t, '研发 · 禅道项目');
    await t.enterText(find.byType(CupertinoTextField).first, '新标题');
    await tap(t, '保存');
    await tap(t, '确认');
    expect(
      pc.writes.single['item'].keys,
      unorderedEquals(['id', 'revision', 'title']),
    );
  });
  testWidgets('编辑后切换电脑不能把旧记录写入新电脑', (t) async {
    final pc = await open(t, 3, {});
    await t.enterText(find.byType(CupertinoTextField).first, '新标题');
    pc.owner = 'other';
    await tap(t, '保存');
    expect(pc.writes, isEmpty);
    expect(find.byType(Editor), findsOneWidget);
  });
  testWidgets('缺失写回凭证不能判为成功', (t) async {
    final pc = await open(t, 2, {});
    pc.emptyReply = true;
    await t.enterText(find.byType(CupertinoTextField).first, '新标题');
    await tap(t, '保存');
    expect(pc.writes, hasLength(1));
    expect(find.byType(Editor), findsOneWidget);
  });
  testWidgets('改标题不拆分已有参会人或回传转录全文', (t) async {
    final pc = await open(t, 1, {
      'context': {
        'participants': ['林,明'],
        'notes': '保留',
      },
      'segments': [
        {'text': '原文'},
      ],
    });
    await t.enterText(find.byType(CupertinoTextField).first, '新标题');
    await tap(t, '保存');
    final item = pc.writes.single['item'] as Map;
    expect(item.containsKey('segments'), isFalse);
    expect(item.containsKey('context'), isFalse);
  });
  testWidgets('取消日期弹窗不会覆盖跨日排期', (t) async {
    final pc = await open(t, 3, {
      'schedule': {
        'start': '2026-01-01',
        'end': '2026-01-05',
        'kind': 'all_day',
        'timezone': 'Asia/Shanghai',
      },
    });
    await t.tap(find.text('开始日期'));
    await t.pumpAndSettle();
    t
        .widget<CupertinoDatePicker>(find.byType(CupertinoDatePicker))
        .onDateTimeChanged(DateTime(2026, 2, 1));
    await t.tapAt(const Offset(10, 20));
    await t.pumpAndSettle();
    await t.enterText(find.byType(CupertinoTextField).first, '新标题');
    await tap(t, '保存');
    expect(pc.writes.single['item'].containsKey('schedule'), isFalse);
  });
  testWidgets('已转需求不可重复转换，修改标题不回传附件', (t) async {
    final pc = await open(t, 4, {
      'convertedAt': 123,
      'taskId': null,
      'description': '<p>内容</p>',
      'attachments': [
        {'name': 'a'},
      ],
    });
    expect(find.text('转为我的任务'), findsNothing);
    await t.enterText(find.byType(CupertinoTextField).first, '新标题');
    await tap(t, '保存');
    final item = pc.writes.single['item'] as Map;
    expect(item.containsKey('attachments'), isFalse);
    expect(item.containsKey('description'), isFalse);
  });
  testWidgets('激活沿用禅道原版本', (t) async {
    final pc = await open(t, 2, {'source': 'zentao', 'status': 'resolved'});
    await t.tap(find.textContaining('激活').first);
    await t.pumpAndSettle();
    await tap(t, '小林');
    await tap(t, '确认');
    expect(pc.writes.single['payload'], {'assignedTo': 'a'});
  });

  testWidgets('未保存的需求编辑不能因转换而丢失', (t) async {
    final pc = await open(t, 4, {});
    await t.enterText(find.byType(CupertinoTextField).first, '待保存的标题');
    await tap(t, '转为我的任务');
    expect(pc.writes, isEmpty);
    expect(find.textContaining('请先保存'), findsOneWidget);
  });
  testWidgets('需求转换打开新建任务，取消不写入，保存沿用原需求标识与版本', (t) async {
    await t.binding.setSurfaceSize(const Size(375, 940));
    addTearDown(() => t.binding.setSurfaceSize(null));
    const html = '<p>需求正文</p><img src="$sampleImage">';
    final pc = await open(t, 4, {
      'id': 'original-requirement',
      'revision': 7,
      'priority': 'high',
      'description': html,
      'estimatedStart': '2027-03-02T09:30',
      'attachments': [
        {'name': '附件'},
      ],
    });
    await tap(t, '转为我的任务');
    expect(find.text('新建任务'), findsOneWidget);
    expect(find.text('原始标题'), findsOneWidget);
    expect(find.text('需求正文'), findsOneWidget);
    expect(find.text('高'), findsOneWidget);
    expect(find.text('2027-03-02 09:30'), findsOneWidget);
    expect(find.text('删除任务'), findsNothing);
    await t.enterText(find.byType(CupertinoTextField).first, '放弃修改');
    await t.pageBack();
    await t.pumpAndSettle();
    expect(find.text('原始标题'), findsOneWidget);
    expect(pc.writes, isEmpty);
    await tap(t, '转为我的任务');
    await tap(t, '所属项目');
    await tap(t, '本地项目');
    await t.enterText(find.byType(CupertinoTextField).first, '任务新标题');
    expect(pc.writes, isEmpty);
    await tap(t, '保存');
    expect(find.text('打开'), findsOneWidget);
    final request = pc.writes.single;
    expect(request['kind'], 'task');
    expect(request.containsKey('action'), isFalse);
    final item = request['item'];
    expect(item['id'], 'original-requirement');
    expect(item['revision'], 0);
    expect(item['requirementOrigin'], {'revision': 7});
    expect(item['title'], '任务新标题');
    expect(item['notes'], html);
    expect(item['priority'], 'high');
    expect(item['projectId'], 'local');
    expect(item['schedule']['start'], '2027-03-02T01:30:00.000Z');
    expect(item.containsKey('attachments'), isFalse);
  });
  testWidgets('转换未获得保存凭证时保留任务页且禁止重复提交', (t) async {
    final pc = await open(t, 4, {'revision': 4});
    pc.emptyReply = true;
    await tap(t, '转为我的任务');
    await tap(t, '保存');
    expect(find.text('新建任务'), findsOneWidget);
    expect(find.textContaining('未能确认提交结果'), findsOneWidget);
    expect(
      t
          .widget<CupertinoButton>(find.widgetWithText(CupertinoButton, '保存'))
          .onPressed,
      isNull,
    );
    expect(pc.writes, hasLength(1));
  });
  testWidgets('继承禅道项目时要求完整全天排期和二次确认', (t) async {
    await t.binding.setSurfaceSize(const Size(375, 900));
    addTearDown(() => t.binding.setSurfaceSize(null));
    final pc = await open(t, 4, {
      'projectId': 'remote',
      'estimatedStart': '2027-03-02T09:30',
      'description': '初始内容',
    });
    await tap(t, '转为我的任务');
    expect(find.text('研发'), findsOneWidget);
    expect(find.text('2027-03-02'), findsOneWidget);
    await tap(t, '保存');
    expect(find.text('禅道执行需要填写开始和结束日期'), findsOneWidget);
    await tap(t, '结束日期');
    await tap(t, '确定');
    await t.enterText(find.byType(CupertinoTextField).last, '');
    await tap(t, '保存');
    expect(pc.writes, isEmpty);
    await tap(t, '确认');
    final request = pc.writes.single;
    expect(request['action'], 'createExecution');
    expect(request['item']['requirementOrigin'], {'revision': 1});
    expect(request['item']['schedule']['kind'], 'all_day');
    expect(request['item']['notes'], '');
  });
  testWidgets('本地任务没有截止日期时移动开始日不应补截止日期', (t) async {
    final pc = await open(t, 3, {
      'schedule': {
        'start': '2026-02-03',
        'kind': 'all_day',
        'timezone': 'Asia/Shanghai',
      },
    });
    await t.tap(find.text('开始日期'));
    await t.pumpAndSettle();
    t
        .widget<CupertinoDatePicker>(find.byType(CupertinoDatePicker))
        .onDateTimeChanged(DateTime(2026, 2, 5));
    await tap(t, '确定');
    await tap(t, '保存');
    final schedule = pc.writes.single['item']['schedule'] as Map;
    expect(schedule['start'], '2026-02-05');
    expect(schedule.containsKey('end'), isFalse);
  });
  testWidgets('未完成上传的会议不可在手机误删', (t) async {
    await open(t, 1, {
      'mobileUpload': {'finished': false},
    });
    await t.scrollUntilVisible(
      find.text('会议笔记').first,
      100,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('删除会议'), findsNothing);
  });
  testWidgets('本人创建的只读 BUG 仅可删除，不开放流转', (t) async {
    await open(t, 2, {
      'source': 'zentao',
      'readOnly': true,
      'canDelete': true,
      'status': 'resolved',
    });
    expect(find.text('保存'), findsNothing);
    expect(find.text('激活'), findsNothing);
    await t.scrollUntilVisible(
      find.text('删除BUG'),
      100,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('删除BUG'), findsOneWidget);
  });
}
