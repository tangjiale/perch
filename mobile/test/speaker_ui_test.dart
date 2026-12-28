import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/main.dart';

class _MeetingDesktop extends Desktop {
  @override
  String get owner => 'test';
  @override
  bool get connected => true;
  final writes = <RowData>[];

  @override
  Future<dynamic> post(String path, RowData body) async {
    expect(path, '/save');
    writes.add(body);
    return {'id': 'meeting', 'revision': 8};
  }
}

void main() {
  Future<_MeetingDesktop> open(WidgetTester t, RowData item) async {
    final pc = _MeetingDesktop();
    await t.pumpWidget(
      CupertinoApp(
        theme: const CupertinoThemeData(brightness: Brightness.dark),
        home: Editor(
          pc: pc,
          k: 1,
          item: {
            ...blank(1),
            'id': 'meeting',
            'revision': 7,
            'title': '例会',
            'context': {
              'participants': ['小林', '陈,明'],
            },
            ...item,
          },
        ),
      ),
    );
    await t.pumpAndSettle();
    return pc;
  }

  testWidgets('逐字稿姓名、编号、候选和未知均不直接暴露标识或套用参会顺序', (t) async {
    await t.binding.setSurfaceSize(const Size(320, 1250));
    addTearDown(() => t.binding.setSurfaceSize(null));
    await open(t, {
      'speakerNames': {
        'manual-speaker:abc': '严老师',
        'chunk:private:secret': 'chunk:private:secret',
      },
      'segments': [
        {'speaker': 'chunk:private:secret', 'text': '第一句'},
        {'speaker': 'local-speaker:1', 'text': '第二句'},
        {'speaker': 'manual-speaker:abc', 'text': '第三句'},
        {
          'speakerCandidate': 'manual-speaker:abc',
          'startMs': 61000,
          'text': '第四句',
        },
        {'speakerCandidate': 'local-speaker:8', 'text': '第五句'},
        {'text': '第六句'},
      ],
    });
    expect(find.text('说话人 1'), findsWidgets);
    expect(find.text('说话人 2'), findsWidgets);
    expect(find.text('严老师'), findsNWidgets(3));
    expect(find.text('说话人 8'), findsOneWidget);
    expect(find.text('待确认'), findsNWidgets(2));
    expect(find.text('未知说话人'), findsOneWidget);
    expect(find.text('00:01:01'), findsOneWidget);
    expect(find.text('小林'), findsNothing);
    for (final raw in [
      'chunk:',
      'secret',
      'local-speaker:',
      'manual-speaker:',
    ]) {
      expect(find.textContaining(raw), findsNothing);
    }
  });

  testWidgets('就地展开参会人，选择后更新全部同编号段落，只在保存时回传姓名映射', (t) async {
    final pc = await open(t, {
      'speakerNames': {'other': '另一个人'},
      'segments': [
        {'speaker': 'local-speaker:7', 'text': '第一句'},
        {'speaker': 'local-speaker:7', 'text': '第二句'},
      ],
    });
    await t.tap(find.text('选择参会人'));
    await t.pumpAndSettle();
    expect(find.byType(CupertinoActionSheet), findsNothing);
    expect(find.text('小林'), findsOneWidget);
    await t.tap(find.text('陈,明'));
    await t.pumpAndSettle();
    expect(pc.writes, isEmpty);
    expect(find.text('陈,明'), findsNWidgets(3));
    await t.tap(find.text('保存'));
    await t.pumpAndSettle();
    expect(pc.writes.single['item'], {
      'id': 'meeting',
      'revision': 7,
      'speakerNames': {'other': '另一个人', 'local-speaker:7': '陈,明'},
    });
  });

  testWidgets('展开后能读取新填写的参会人，只读时不提供改名入口', (t) async {
    const segments = [
      {'speaker': 'manual:opaque', 'text': '正文'},
    ];
    await open(t, {
      'segments': segments,
      'context': {'participants': []},
    });
    await t.tap(find.text('选择参会人'));
    await t.pumpAndSettle();
    expect(find.text('请先填写参会人'), findsOneWidget);
    await t.enterText(find.byType(CupertinoTextField).at(1), '小林、林晓、林晓');
    await t.pumpAndSettle();
    expect(find.text('林晓'), findsOneWidget);
    await t.pumpWidget(const SizedBox());
    await open(t, {'segments': segments, 'readOnly': true});
    expect(find.text('选择参会人'), findsNothing);
    expect(find.text('保存'), findsNothing);
  });
}
