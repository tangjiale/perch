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
  Completer<void>? probe;
  @override
  Future<void> connect() async {
    if (probe != null) await probe!.future;
  }

  @override
  Future<void> forget() async {
    connected = false;
    owner = null;
  }

  Completer<void>? slow;
  String? fail;
  List<RowData>? tasks, bugs, requirements;
  int restoreFailures = 0;
  @override
  Future<void> init() async {
    if (restoreFailures > 0) {
      restoreFailures--;
      throw StateError('设备尚未解锁');
    }
  }

  @override
  Future<dynamic> post(String path, RowData body) async {
    final kind = body['kind'] as String;
    calls.add(kind);
    if (path == '/save') {
      return {...body['item'] as RowData, 'id': 'demo', 'revision': 1};
    }
    if (kind == fail) throw StateError('列表异常');
    if (slow != null) await slow!.future;
    if (path == '/get') return {'id': kind, 'title': '示例$kind', 'revision': 1};
    if (kind == 'task' && tasks != null) return tasks;
    if (kind == 'bug' && bugs != null) return bugs;
    if (kind == 'requirement' && requirements != null) return requirements;
    return [
      {
        'id': kind,
        'title': '示例$kind',
        'revision': 1,
        'status': kind == 'bug' ? 'active' : 'todo',
        if (kind == 'requirement') 'convertedAt': 3000,
      },
    ];
  }
}

class _Recorder extends Recorder {
  @override
  Future<void> init() async {
    if (broken) throw StateError('录音密钥不可用');
  }

  bool broken = false;
  @override
  bool active = false;
  RowData? started;
  RecordingIssue? failure;
  int settings = 0;
  @override
  Future<bool> openRecordingSettings() async {
    settings++;
    return true;
  }

  @override
  Future<void> start(String? owner, {RowData? meeting}) async {
    started = meeting;
    if (failure != null) throw RecordingStartError(failure!);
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
  Future<void> open(WidgetTester tester, {int restoreFailures = 0}) async {
    pc = _PC()..restoreFailures = restoreFailures;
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

  testWidgets('离线重连挂起、录音队列损坏仍可解除绑定并回到扫码页', (t) async {
    await open(t);
    pc.connected = false;
    rec.broken = true;
    pc.probe = Completer<void>();
    await t.tap(find.text('任务'));
    await t.pumpAndSettle();
    expect(find.text('重新扫码绑定'), findsOneWidget);
    await t.tap(find.text('检查连接'));
    await t.pumpAndSettle();
    await t.tap(find.text('重新连接'));
    await t.pump();
    await t.pump(const Duration(seconds: 1));
    await t.tap(find.text('检查连接'));
    await t.pump();
    await t.pump(const Duration(seconds: 1));
    await t.tap(find.text('解除绑定'));
    await t.pump();
    await t.pump(const Duration(seconds: 1));
    await t.tap(find.text('确认'));
    await t.pumpAndSettle();
    expect(pc.owner, isNull);
    expect(find.text('扫码绑定电脑'), findsOneWidget);
    pc.probe!.complete();
    await t.pumpAndSettle();
    expect(find.textContaining('操作未确认'), findsNothing);
    expect(find.textContaining('连接失败'), findsNothing);
  });

  testWidgets('启动时暂时无法读取绑定，恢复后自动重试原连接', (t) async {
    await open(t, restoreFailures: 1);
    expect(find.text(PairingIssue.localStorage.message), findsOneWidget);
    expect(pc.calls, isEmpty);
    await t.pump(const Duration(seconds: 6));
    await t.pumpAndSettle();
    expect(find.text(PairingIssue.localStorage.message), findsNothing);
    expect(pc.calls, contains('task'));
  });

  testWidgets('取消重新扫码不会清除当前电脑', (t) async {
    await open(t);
    pc.connected = false;
    await t.tap(find.text('任务'));
    await t.pumpAndSettle();
    await t.tap(find.text('重新扫码绑定'));
    await t.pumpAndSettle();
    await t.tap(find.text('取消'));
    await t.pumpAndSettle();
    expect(pc.owner, 'fixture');
  });

  testWidgets('首页标题操作在窄屏下与内容右边缘对齐，展开收起保持一致', (t) async {
    await t.binding.setSurfaceSize(const Size(320, 780));
    addTearDown(() => t.binding.setSurfaceSize(null));
    await open(t);
    pc.tasks = [
      for (int i = 0; i < 4; i++) {'title': '任务$i', 'status': 'todo'},
    ];
    await t.pump(const Duration(seconds: 6));
    await t.pumpAndSettle();
    final right = t
        .getTopRight(find.widgetWithText(CupertinoButton, 'BUG 修复'))
        .dx;
    void rightAligned(String text) {
      final button = find.widgetWithText(CupertinoButton, text);
      expect(t.getTopRight(button).dx, closeTo(right, .5));
      expect(t.getTopRight(find.text(text)).dx, greaterThan(right - 26));
    }

    rightAligned('显示全部');
    rightAligned('全部会议');
    await t.tap(find.text('显示全部'));
    await t.pumpAndSettle();
    rightAligned('收起');
    rightAligned('全部会议');
    await t.tap(find.text('收起'));
    await t.pumpAndSettle();
    rightAligned('显示全部');
    await t.tap(find.text('全部会议'));
    await t.pumpAndSettle();
    expect(find.text('会议助手'), findsOneWidget);
  });
  testWidgets('窄屏固定导航，任务状态和关键词共同筛选，我的页不查询业务列表', (t) async {
    await t.binding.setSurfaceSize(const Size(320, 700));
    addTearDown(() => t.binding.setSurfaceSize(null));
    await open(t);
    pc.tasks = [
      {'title': '整理合同', 'status': 'doing'},
      {'title': '整理发票', 'status': 'done'},
      {'title': '确认合同', 'status': 'done'},
    ];
    await t.tap(find.text('任务'));
    await t.pumpAndSettle();
    final bar = find.byType(CupertinoTabBar);
    expect(t.getBottomRight(bar).dy, 700);
    expect(find.text('整理合同'), findsOneWidget);
    expect(find.text('整理发票'), findsNothing);
    expect(find.text('确认合同'), findsNothing);
    await t.tap(
      find.descendant(
        of: find.byType(CupertinoSlidingSegmentedControl<String>),
        matching: find.text('已完成'),
      ),
    );
    await t.pumpAndSettle();
    expect(find.text('整理合同'), findsNothing);
    expect(find.text('整理发票'), findsOneWidget);
    await t.enterText(find.byType(CupertinoSearchTextField), '合同');
    await t.pumpAndSettle();
    expect(find.text('整理发票'), findsNothing);
    expect(find.text('确认合同'), findsOneWidget);
    pc.calls.clear();
    await t.tap(find.text('我的'));
    await t.pumpAndSettle();
    expect(find.text('重新连接'), findsOneWidget);
    expect(find.text('跟随系统'), findsOneWidget);
    expect(find.text('版本与更新'), findsOneWidget);
    expect(t.getBottomRight(bar).dy, 700);
    expect(pc.calls, isEmpty);
    await t.tap(find.text('任务'));
    await t.pumpAndSettle();
    expect(find.text('搜索任务'), findsOneWidget);
    expect(find.text('整理合同'), findsOneWidget);
    expect(find.text('确认合同'), findsNothing);
  });
  testWidgets('BUG 默认待解决，状态和搜索取交集，刷新保留条件，再次进入重置', (t) async {
    await t.binding.setSurfaceSize(const Size(320, 700));
    addTearDown(() => t.binding.setSurfaceSize(null));
    await open(t);
    pc.bugs = [
      {'title': '支付超时', 'status': 'active', 'source': 'local'},
      {'title': '提交异常', 'status': 'resolved', 'steps': '支付后提交'},
      {'title': '首页报错', 'status': 'resolved'},
      {'title': '支付白屏', 'status': 'closed'},
    ];
    Future<void> tap(Finder finder) async {
      await t.tap(finder);
      await t.pumpAndSettle();
    }

    final shortcut = find.widgetWithText(CupertinoButton, 'BUG 修复');
    final tabs = find.byType(CupertinoSlidingSegmentedControl<String>);
    Finder filter(String label) =>
        find.descendant(of: tabs, matching: find.text(label));
    await tap(shortcut);
    expect(
      t.widget<CupertinoSlidingSegmentedControl<String>>(tabs).groupValue,
      'active',
    );
    expect(find.text('支付超时'), findsOneWidget);
    expect(find.text('提交异常'), findsNothing);
    expect(find.text('支付白屏'), findsNothing);
    await t.enterText(find.byType(CupertinoSearchTextField), '支付');
    await tap(filter('已解决'));
    await t.pump(const Duration(seconds: 6));
    await t.pumpAndSettle();
    expect(find.text('提交异常'), findsOneWidget);
    expect(find.text('首页报错'), findsNothing);
    expect(find.text('支付超时'), findsNothing);
    await tap(filter('已关闭'));
    expect(find.text('支付白屏'), findsOneWidget);
    expect(find.text('提交异常'), findsNothing);
    await tap(filter('全部'));
    expect(find.text('提交异常'), findsOneWidget);
    expect(find.text('支付超时'), findsOneWidget);
    expect(find.text('支付白屏'), findsOneWidget);
    expect(find.text('首页报错'), findsNothing);
    await tap(find.text('任务'));
    expect(
      t.widget<CupertinoSlidingSegmentedControl<String>>(tabs).groupValue,
      'doing',
    );
    await tap(find.text('首页'));
    await tap(shortcut);
    expect(
      t.widget<CupertinoSlidingSegmentedControl<String>>(tabs).groupValue,
      'active',
    );
    expect(find.text('搜索BUG'), findsOneWidget);
  });

  testWidgets('大字号下 BUG 长列表保留顶部筛选，切换到空状态后能回到第一条', (t) async {
    await t.binding.setSurfaceSize(const Size(320, 660));
    addTearDown(() => t.binding.setSurfaceSize(null));
    t.platformDispatcher.textScaleFactorTestValue = 1.6;
    t.platformDispatcher.accessibilityFeaturesTestValue =
        const FakeAccessibilityFeatures(disableAnimations: true);
    addTearDown(t.platformDispatcher.clearTextScaleFactorTestValue);
    addTearDown(t.platformDispatcher.clearAccessibilityFeaturesTestValue);
    await open(t);
    pc.bugs = [
      for (var i = 0; i < 45; i++)
        {
          'title': '测试问题$i',
          'remoteId': '$i',
          'productName': '栖点手机端',
          'status': 'active',
        },
    ];
    await t.tap(find.widgetWithText(CupertinoButton, 'BUG 修复'));
    await t.pumpAndSettle();
    await t.drag(find.byType(CustomScrollView).first, const Offset(0, -750));
    await t.pumpAndSettle();
    expect(find.text('测试问题0').hitTestable(), findsNothing);
    await t.tap(find.text('已关闭'));
    await t.pumpAndSettle();
    expect(find.text('暂无已关闭的 BUG').hitTestable(), findsOneWidget);
    await t.tap(find.text('待解决'));
    await t.pumpAndSettle();
    expect(find.text('测试问题0').hitTestable(), findsOneWidget);
    await t.enterText(find.byType(CupertinoSearchTextField), '#44');
    await t.pumpAndSettle();
    expect(find.text('测试问题44'), findsOneWidget);
    expect(find.text('测试问题0'), findsNothing);
  });

  testWidgets('快速切换时前一次轮询完成后立即加载当前页', (t) async {
    await open(t);
    pc.calls.clear();
    pc.slow = Completer();
    await t.tap(find.widgetWithText(CupertinoButton, 'BUG 修复'));
    await t.pump();
    await t.tap(find.text('任务'));
    await t.pump();
    pc.slow!.complete();
    await t.pumpAndSettle();
    expect(pc.calls, ['bug', 'task']);
  });
  testWidgets('默认只看待转换，删除关联任务后仍可在已转换中找到历史需求', (t) async {
    await open(t);
    expect(find.text('示例requirement'), findsNothing);
    await t.tap(find.text('需求'));
    await t.pumpAndSettle();
    expect(find.text('暂无待转换的需求'), findsOneWidget);
    await t.tap(find.text('已转换'));
    await t.pumpAndSettle();
    expect(find.text('示例requirement'), findsOneWidget);
  });
  testWidgets('需求按转换状态和关键词共同筛选，兼容仅有转换时间或任务关联', (t) async {
    await open(t);
    pc.requirements = [
      {'title': '尚未处理', 'summary': '支付'},
      {'title': '历史需求', 'convertedAt': 3000},
      {'title': '关联需求', 'taskId': 't', 'summary': '支付'},
    ];
    await t.tap(find.text('需求'));
    await t.pumpAndSettle();
    expect(find.text('尚未处理'), findsOneWidget);
    expect(find.text('历史需求'), findsNothing);
    expect(find.text('关联需求'), findsNothing);
    await t.tap(find.text('已转换'));
    await t.pumpAndSettle();
    expect(find.text('尚未处理'), findsNothing);
    expect(find.text('历史需求'), findsOneWidget);
    await t.enterText(find.byType(CupertinoSearchTextField), '支付');
    await t.pumpAndSettle();
    expect(find.text('历史需求'), findsNothing);
    expect(find.text('关联需求'), findsOneWidget);
    await t.tap(find.text('待转换'));
    await t.pumpAndSettle();
    expect(find.text('尚未处理'), findsOneWidget);
    expect(find.text('关联需求'), findsNothing);
    await t.tap(find.text('全部'));
    await t.pumpAndSettle();
    expect(find.text('关联需求'), findsOneWidget);
    expect(find.text('历史需求'), findsNothing);
    await t.tap(find.text('任务'));
    await t.pumpAndSettle();
    await t.tap(find.text('需求'));
    await t.pumpAndSettle();
    expect(find.text('尚未处理'), findsOneWidget);
    expect(find.text('关联需求'), findsNothing);
  });
  testWidgets('从未录音的会议详情开始转录时沿用旧会议，不再次创建', (t) async {
    await open(t);
    await t.tap(find.text('全部会议'));
    await t.pumpAndSettle();
    await t.tap(find.text('示例meeting'));
    await t.pumpAndSettle();
    expect(find.text('开始实时转录'), findsOneWidget);
    await t.tap(find.text('开始实时转录'));
    await t.pumpAndSettle();
    expect(rec.active, isTrue);
    expect(rec.started?['id'], 'meeting');
    expect(rec.started?['revision'], 1);
  });
  testWidgets('创建成功后麦克风被拒，设置返回后用户主动重试原会议', (t) async {
    await open(t);
    rec.failure = RecordingIssue.permission;
    await t.tap(find.byKey(const ValueKey('new-meeting-fab')));
    await t.pumpAndSettle();
    for (final label in ['创建会议', '开始实时转录']) {
      await t.tap(find.text(label));
      await t.pumpAndSettle();
    }
    expect(rec.active, isFalse);
    expect(find.text('麦克风权限未开启'), findsOneWidget);
    expect(find.textContaining('操作未确认'), findsNothing);
    final created = rec.started;
    expect(created?['id'], 'demo');
    await t.tap(find.text('去设置'));
    await t.pumpAndSettle();
    expect(rec.settings, 1);
    rec.failure = null;
    await t.tap(find.text('重新开始'));
    await t.pumpAndSettle();
    expect(rec.started, same(created));
    expect(rec.active, isTrue);
    expect(find.text('重点'), findsOneWidget);
    await rec.stop();
    await t.pumpAndSettle();
    expect(find.textContaining('麦克风权限未开启'), findsNothing);
  });
  testWidgets('存储异常在顶部保留具体原因，不误报权限错误', (t) async {
    await open(t);
    rec.failure = RecordingIssue.storage;
    await t.tap(find.byKey(const ValueKey('new-meeting-fab')));
    await t.pumpAndSettle();
    for (final label in ['创建会议', '开始实时转录']) {
      await t.tap(find.text(label));
      await t.pumpAndSettle();
    }
    expect(find.text('去设置'), findsNothing);
    await t.tap(find.text('取消'));
    await t.pumpAndSettle();
    expect(find.text('无法保存录音，请从原会议重新开始'), findsOneWidget);
    expect(find.textContaining('操作未确认'), findsNothing);
  });
  testWidgets('系统快捷结束录音后不保留失效的录音控件', (t) async {
    await open(t);
    await t.tap(find.byKey(const ValueKey('new-meeting-fab')));
    await t.pumpAndSettle();
    expect(rec.active, isFalse);
    await t.tap(find.text('创建会议'));
    await t.pumpAndSettle();
    expect(rec.active, isFalse);
    await t.tap(find.text('开始实时转录'));
    await t.pump();
    await t.pump(const Duration(milliseconds: 80));
    expect(rec.started, isNull, reason: '退场动画结束前不启动采集');
    await t.pumpAndSettle();
    expect(rec.started?['id'], 'demo');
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
    pc.tasks = [
      {'title': '示例task', 'status': 'doing'},
    ];
    await t.tap(find.widgetWithText(CupertinoButton, '会议助手'));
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
