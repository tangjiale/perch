import 'dart:async';

import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/meeting_setup.dart';

class _Computer extends Desktop {
  @override
  String? owner = 'pc-a';
  @override
  bool connected = true;
  final writes = <RowData>[];
  final response = Completer<dynamic>();
  final results = <RowData?>[];

  @override
  Future<dynamic> post(String path, RowData body) {
    expect(path, '/save');
    writes.add(body);
    return response.future;
  }
}

Future<void> _tap(WidgetTester t, String label) async {
  await t.ensureVisible(find.text(label));
  await t.pumpAndSettle();
  await t.tap(find.text(label));
  await t.pumpAndSettle();
}

Future<_Computer> _open(WidgetTester t, {bool online = true}) async {
  final pc = _Computer()..connected = online;
  if (!online) pc.owner = null;
  await t.binding.setSurfaceSize(const Size(320, 640));
  addTearDown(() => t.binding.setSurfaceSize(null));
  await t.pumpWidget(
    CupertinoApp(
      theme: CupertinoThemeData(
        brightness: online ? Brightness.light : Brightness.dark,
      ),
      home: Builder(
        builder: (context) => CupertinoButton(
          onPressed: () async {
            pc.results.add(
              await Navigator.push<RowData>(
                context,
                CupertinoPageRoute(builder: (_) => MeetingSetup(pc: pc)),
              ),
            );
          },
          child: const Text('打开'),
        ),
      ),
    ),
  );
  await _tap(t, '打开');
  return pc;
}

void main() {
  final fields = find.byType(CupertinoTextField);

  testWidgets('标准屏首屏可见四项资料和纪要详略，长文增高后内部滚动', (t) async {
    await _open(t);
    await t.binding.setSurfaceSize(const Size(375, 750));
    await t.pumpAndSettle();
    for (var i = 1; i <= 4; i++) {
      expect(t.getSize(fields.at(i)).height, lessThan(48));
      expect(fields.at(i).hitTestable(), findsOneWidget);
    }
    expect(find.text('标准').hitTestable(), findsOneWidget);
    expect(find.text('创建会议').hitTestable(), findsOneWidget);
    final notes = fields.at(4);
    final initial = t.getSize(notes).height;
    await t.enterText(notes, '第一行\n第二行');
    await t.pump();
    expect(t.getSize(notes).height, greaterThan(initial));
    await t.enterText(notes, '多行笔记\n' * 12);
    await t.pumpAndSettle();
    expect(t.getSize(notes).height, lessThan(initial * 6));
    final scroll = find.descendant(
      of: notes,
      matching: find.byType(Scrollable),
    );
    expect(
      t.state<ScrollableState>(scroll).position.maxScrollExtent,
      greaterThan(0),
    );
  });

  testWidgets('创建前掉线，原表单和纪要选项保留，手机建会不发送请求', (t) async {
    final pc = await _open(t);
    await t.enterText(fields.first, '团队讨论');
    await t.enterText(fields.at(1), '小李，张华');
    await t.enterText(fields.at(4), '明天复核');
    await _tap(t, '简洁');
    pc.connected = false;
    await t.pump(const Duration(seconds: 1));
    expect(find.textContaining('电脑离线'), findsOneWidget);
    expect(find.text('团队讨论'), findsOneWidget);
    await _tap(t, '创建会议');
    await _tap(t, '开始离线录音');
    final draft = pc.results.single!;
    expect(draft.containsKey('id'), isFalse);
    expect(draft['title'], '团队讨论');
    expect(draft['context']['participants'], ['小李', '张华']);
    expect(draft['context']['notes'], '明天复核');
    expect(draft['context']['summaryStyle'], 'brief');
    expect(pc.writes, isEmpty);
  });

  testWidgets('回执后掉线，开始离线录音保留原会议标识和版本', (t) async {
    final pc = await _open(t);
    pc.response.complete({'id': 'm', 'revision': 3});
    await _tap(t, '创建会议');
    expect(find.text('已保存到电脑，可稍后从会议详情开始'), findsOneWidget);
    pc.connected = false;
    await t.pump(const Duration(seconds: 1));
    expect(find.text('稍后开始'), findsOneWidget);
    await _tap(t, '开始离线录音');
    expect(pc.results.single!['id'], 'm');
    expect(pc.results.single!['revision'], 3);
    expect(pc.writes, hasLength(1));
  });

  testWidgets('点击开始瞬间断线，更新为离线按钮供用户确认', (t) async {
    final pc = await _open(t);
    pc.response.complete({'id': 'm', 'revision': 2});
    await _tap(t, '创建会议');
    pc.connected = false;
    await t.tap(find.text('开始实时转录'));
    await t.pumpAndSettle();
    expect(pc.results, isEmpty);
    await _tap(t, '开始离线录音');
    expect(pc.results.single!['id'], 'm');
    expect(pc.writes, hasLength(1));
  });

  testWidgets('回执前掉线且超时，不会回退为新的离线会议', (t) async {
    final pc = await _open(t);
    await t.tap(find.text('创建会议'));
    pc.connected = false;
    await t.pump(const Duration(seconds: 1));
    pc.response.completeError(TimeoutException('未确认'));
    await t.pumpAndSettle();
    await t.pump(const Duration(seconds: 1));
    await _tap(t, '创建会议');
    expect(find.textContaining('未能确认创建结果'), findsOneWidget);
    expect(find.text('开始离线录音'), findsNothing);
    expect(pc.writes, hasLength(1));
    expect(pc.results, isEmpty);
  });

  testWidgets('已保存的会议掉线后换绑，不能离线带走原会议', (t) async {
    final pc = await _open(t);
    pc.response.complete({'id': 'm', 'revision': 1});
    await _tap(t, '创建会议');
    pc.connected = false;
    await t.pump(const Duration(seconds: 1));
    pc.owner = 'pc-b';
    await _tap(t, '开始离线录音');
    expect(find.textContaining('电脑连接已变化'), findsOneWidget);
    expect(pc.results, isEmpty);
    expect(pc.writes, hasLength(1));
  });

  testWidgets('线上创建先保存资料，点击开始后才返回会议', (t) async {
    final pc = await _open(t);
    expect(
      t.widget<CupertinoTextField>(fields.first).controller!.text,
      matches(RegExp(r'\d{4}-\d\d-\d\d \d\d:\d\d')),
    );
    for (final (index, text) in [
      '  研发会  ',
      '甲，乙;甲\n 丙 ',
      '讨论方案',
      '栖点；栖点,项目',
      '核对范围',
    ].indexed) {
      await t.enterText(fields.at(index), text);
    }
    await _tap(t, '详细');
    pc.response.complete({'id': 'm-1', 'revision': 1});
    await _tap(t, '创建会议');
    final data = {
      'title': '研发会',
      'context': {
        'participants': ['甲', '乙', '丙'],
        'background': '讨论方案',
        'glossary': ['栖点', '项目'],
        'notes': '核对范围',
        'summaryStyle': 'detailed',
      },
    };
    expect(pc.writes.single, {
      'kind': 'meeting',
      'item': {...data, 'revision': 0},
    });
    expect(pc.results, isEmpty);
    expect(find.text('会议已创建'), findsOneWidget);
    await _tap(t, '开始实时转录');
    expect(pc.results.single, {...data, 'id': 'm-1', 'revision': 1});
  });

  testWidgets('稍后开始只返回空值，不重复创建', (t) async {
    final pc = await _open(t);
    pc.response.complete({'id': 'm', 'revision': 1});
    await _tap(t, '创建会议');
    await _tap(t, '稍后开始');
    expect(pc.results.single, isNull);
    expect(pc.writes, hasLength(1));
  });

  testWidgets('未配对可离线创建，仅开始录音时返回本地资料', (t) async {
    final pc = await _open(t, online: false);
    await t.enterText(fields.first, '离线讨论');
    await _tap(t, '创建会议');
    expect(pc.results, isEmpty);
    expect(find.text('开始实时转录'), findsNothing);
    await _tap(t, '开始离线录音');
    expect(pc.writes, isEmpty);
    expect(pc.results.single!.keys, unorderedEquals(['title', 'context']));
    expect(pc.results.single!['title'], '离线讨论');
  });

  testWidgets('离线创建后直接返回放弃草稿', (t) async {
    final pc = await _open(t, online: false);
    await _tap(t, '创建会议');
    await t.pageBack();
    await t.pumpAndSettle();
    expect(pc.results.single, isNull);
    expect(pc.writes, isEmpty);
  });

  testWidgets('校验标题和名单上限，按 Unicode 码点计数', (t) async {
    final pc = await _open(t);
    await t.enterText(fields.first, '  ');
    await _tap(t, '创建会议');
    expect(find.text('请输入会议标题'), findsOneWidget);
    await t.enterText(fields.first, '🎤' * 200);
    await t.enterText(
      fields.at(1),
      List.generate(101, (i) => '成员$i').join(','),
    );
    await _tap(t, '创建会议');
    expect(find.text('参会人最多 100 项'), findsOneWidget);
    await t.enterText(fields.at(1), '甲');
    await t.enterText(fields.at(3), '词' * 101);
    await _tap(t, '创建会议');
    expect(find.text('会议热词每项最多 100 字'), findsOneWidget);
    expect(pc.writes, isEmpty);
  });

  for (final invalid in [
    null,
    {'id': ' ', 'revision': 1},
    {'id': 'm', 'revision': 0},
    {'id': 'm', 'revision': '1'},
  ]) {
    testWidgets('双击和未确认回执不会重发 $invalid', (t) async {
      final pc = await _open(t);
      await t.tap(find.text('创建会议'));
      await t.tap(find.text('创建会议'));
      await t.pump();
      expect(pc.writes, hasLength(1));
      if (invalid == null) {
        pc.response.completeError(TimeoutException('未确认'));
      } else {
        pc.response.complete(invalid);
      }
      await t.pumpAndSettle();
      expect(find.textContaining('未能确认创建结果'), findsOneWidget);
      await _tap(t, '创建会议');
      expect(pc.writes, hasLength(1));
      expect(pc.results, isEmpty);
    });
  }

  testWidgets('创建前或准备页换绑均阻止操作', (t) async {
    final pc = await _open(t);
    pc.owner = 'pc-b';
    await _tap(t, '创建会议');
    expect(pc.writes, isEmpty);
    pc.owner = 'pc-a';
    pc.response.complete({'id': 'm', 'revision': 1});
    await _tap(t, '创建会议');
    pc.owner = 'pc-b';
    await _tap(t, '开始实时转录');
    expect(pc.results, isEmpty);
    expect(find.textContaining('电脑连接已变化'), findsOneWidget);
  });

  testWidgets('写入过程中换绑不接受原电脑回执', (t) async {
    final pc = await _open(t);
    await t.tap(find.text('创建会议'));
    await t.pump();
    pc.owner = 'pc-b';
    pc.response.complete({'id': 'm', 'revision': 1});
    await t.pumpAndSettle();
    expect(find.textContaining('未能确认创建结果'), findsOneWidget);
    expect(pc.results, isEmpty);
  });
}
