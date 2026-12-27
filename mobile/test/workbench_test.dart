import 'dart:async';
import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/main.dart';
import 'package:perch_mobile/recorder.dart';

class _PC extends Desktop {
  @override
  String? owner = 'fixture';
  @override
  bool connected = true;
  final calls = <String>[];
  Completer<void>? slow;
  String? fail;
  @override
  Future<void> init() async {}
  @override
  Future<dynamic> post(String path, RowData body) async {
    final kind = body['kind'] as String;
    calls.add(kind);
    if (kind == fail) throw StateError('列表异常');
    if (slow != null) await slow!.future;
    if (path == '/get') return {'id': kind, 'title': '示例$kind', 'revision': 1};
    return [
      {
        'id': kind,
        'title': '示例$kind',
        'revision': 1,
        'status': 'todo',
        if (kind == 'requirement') 'convertedAt': 3000,
      },
    ];
  }
}

class _Recorder extends Recorder {
  @override
  Future<void> init() async {}
  @override
  bool active = false;
  @override
  Future<void> start(String? owner) async {
    active = true;
    notifyListeners();
  }

  @override
  Future<void> stop() async {
    if (!active) return;
    active = false;
    notifyListeners();
  }
}

void main() {
  late _PC pc;
  late _Recorder rec;
  Future<void> open(WidgetTester tester) async {
    pc = _PC();
    rec = _Recorder();
    await tester.pumpWidget(
      CupertinoApp(
        home: Workbench(
          mode: Brightness.light,
          change: (_) {},
          desktop: pc,
          recorder: rec,
        ),
      ),
    );
    await tester.pumpAndSettle();
    addTearDown(() async {
      await tester.pumpWidget(const SizedBox());
    });
  }

  testWidgets('快速切换时前一次轮询完成后立即加载当前页', (t) async {
    await open(t);
    pc.calls.clear();
    pc.slow = Completer();
    await t.tap(find.text('BUG'));
    await t.pump();
    await t.tap(find.text('任务'));
    await t.pump();
    pc.slow!.complete();
    await t.pumpAndSettle();
    expect(pc.calls, ['bug', 'task']);
  });
  testWidgets('历史转换需求不回到待处理，删除关联任务仍显示已转任务', (t) async {
    await open(t);
    expect(find.text('示例requirement'), findsNothing);
    await t.tap(find.text('需求'));
    await t.pumpAndSettle();
    expect(find.text('已转任务'), findsOneWidget);
  });
  testWidgets('系统快捷结束录音后不保留失效的录音控件', (t) async {
    await open(t);
    await t.tap(find.text('开始会议录音'));
    await t.pumpAndSettle();
    expect(find.text('重点'), findsOneWidget);
    await rec.stop();
    await t.pumpAndSettle();
    expect(find.text('重点'), findsNothing);
    expect(find.text('结束'), findsNothing);
  });
  testWidgets('某个列表读取失败不妨碍其他模块和下次恢复', (t) async {
    await open(t);
    pc.calls.clear();
    pc.fail = 'task';
    await t.pump(const Duration(seconds: 6));
    await t.pumpAndSettle();
    expect(pc.calls, contains('meeting'));
    expect(find.textContaining('同步未完成'), findsOneWidget);
    pc.fail = null;
    await t.pump(const Duration(seconds: 6));
    await t.pumpAndSettle();
    expect(find.textContaining('同步未完成'), findsNothing);
  });

  testWidgets('详情在切页后才返回时不能突然打开旧页面', (t) async {
    await open(t);
    await t.tap(find.text('会议'));
    await t.pumpAndSettle();
    pc.slow = Completer();
    await t.tap(find.text('示例meeting'));
    await t.pump();
    await t.tap(find.text('任务'));
    await t.pump();
    pc.slow!.complete();
    await t.pumpAndSettle();
    expect(find.byType(Editor), findsNothing);
    expect(find.text('示例task'), findsOneWidget);
  });
}
