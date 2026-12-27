import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/main.dart';

class FakeDesktop extends Desktop {
  @override
  String? owner = 'original';
  @override
  bool get connected => true;
  final writes = <RowData>[];
  bool emptyReply = false;
  @override
  Future<dynamic> post(String path, RowData body) async {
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

Future<FakeDesktop> open(WidgetTester t, int kind, RowData item) async {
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
                item: {...blank(kind), 'title': '原始标题', 'revision': 1, ...item},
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
    await t.tap(find.textContaining('排期').first);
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
  testWidgets('本地任务没有截止日期时移动开始日不应补截止日期', (t) async {
    final pc = await open(t, 3, {
      'schedule': {
        'start': '2026-02-03',
        'kind': 'all_day',
        'timezone': 'Asia/Shanghai',
      },
    });
    await t.tap(find.textContaining('排期').first);
    await t.pumpAndSettle();
    t
        .widget<CupertinoDatePicker>(find.byType(CupertinoDatePicker))
        .onDateTimeChanged(DateTime(2026, 2, 5));
    await tap(t, '确定全天日期');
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
