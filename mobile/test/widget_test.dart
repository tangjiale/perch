import 'dart:convert';
import 'package:flutter/cupertino.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/main.dart';
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/landscape.dart';

void main() {
  testWidgets('首页快捷入口和导航实际绘制不同图形，避免图标字体缺失时全为方框', (t) async {
    final key = GlobalKey();
    Future<List<int>> pixels(IconData icon) async {
      await t.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: Center(
            child: RepaintBoundary(
              key: key,
              child: Icon(icon, size: 32, color: CupertinoColors.black),
            ),
          ),
        ),
      );
      final boundary =
          key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
      return (await t.runAsync(() async {
        final image = await boundary.toImage();
        try {
          return (await image.toByteData())!.buffer.asUint8List();
        } finally {
          image.dispose();
        }
      }))!;
    }

    final mic = await pixels(CupertinoIcons.mic_fill);
    final bug = await pixels(CupertinoIcons.ant_fill);
    final home = await pixels(CupertinoIcons.house_fill);
    expect(mic, isNot(equals(bug)));
    expect(bug, isNot(equals(home)));
    expect(home, isNot(equals(mic)));
  });

  testWidgets('窄屏离线可录音，业务列表不显示示例内容', (tester) async {
    await tester.binding.setSurfaceSize(const Size(320, 700));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(const Perch());
    await tester.pump();
    expect(find.byKey(const ValueKey('new-meeting-fab')), findsOneWidget);
    await tester.tap(find.text('任务'));
    await tester.pumpAndSettle();
    expect(find.text('我的任务'), findsOneWidget);
    expect(find.text('绑定电脑后查看任务'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('未配对时首页、会议助手与 BUG 页不显示右上角扫码按钮，且新建会议位于右下角圆形入口', (t) async {
    await t.binding.setSurfaceSize(const Size(430, 932));
    addTearDown(() => t.binding.setSurfaceSize(null));
    await t.pumpWidget(const Perch());
    await t.pumpAndSettle();

    expect(find.text('扫码'), findsNothing);
    expect(find.widgetWithText(CupertinoButton, '扫码绑定电脑'), findsOneWidget);
    final fab = find.byKey(const ValueKey('new-meeting-fab'));
    expect(fab, findsOneWidget);
    final rect = t.getRect(fab);
    expect(rect.width, closeTo(56, 1));
    expect(rect.height, closeTo(56, 1));
    expect(rect.left, greaterThan(300));

    for (final label in ['会议助手', 'BUG 修复']) {
      await t.tap(find.text(label));
      await t.pumpAndSettle();
      expect(find.text('扫码'), findsNothing);
      expect(find.widgetWithText(CupertinoButton, '扫码绑定电脑'), findsOneWidget);
      expect(fab, label == '会议助手' ? findsOneWidget : findsNothing);
      await t.tap(find.byIcon(CupertinoIcons.back));
      await t.pumpAndSettle();
    }
    await t.pumpWidget(const SizedBox());
  });

  testWidgets('未配对的任务和需求页只有一个扫码入口，配对引导靠近标题', (t) async {
    await t.binding.setSurfaceSize(const Size(430, 932));
    addTearDown(() => t.binding.setSurfaceSize(null));
    await t.pumpWidget(const Perch());
    await t.pumpAndSettle();
    for (final label in ['任务', '需求']) {
      await t.tap(find.text(label));
      await t.pumpAndSettle();
      expect(find.text('扫码'), findsNothing);
      expect(find.text('离线时仍可录音'), findsNothing);
      expect(find.text('绑定电脑后查看$label'), findsOneWidget);
      final art = t.getRect(find.byType(DeviceArt));
      final button = t.getRect(find.widgetWithText(CupertinoButton, '扫码绑定电脑'));
      final top = t.getBottomLeft(find.text(label == '任务' ? '我的任务' : '需求池')).dy;
      final bottom = t.getTopLeft(find.byType(CupertinoTabBar)).dy;
      expect(art.center.dx, closeTo(215, 1));
      expect(button.center.dx, closeTo(215, 1));
      expect(art.top, greaterThan(top));
      expect(button.bottom, lessThan((top + bottom) / 2));
    }
    await t.pumpWidget(const SizedBox());
  });

  testWidgets('小屏放大文字后能滚动到扫码按钮，底栏不遮挡', (t) async {
    await t.binding.setSurfaceSize(const Size(320, 480));
    addTearDown(() => t.binding.setSurfaceSize(null));
    await t.pumpWidget(const Perch());
    await t.pumpAndSettle();
    await t.tap(find.text('需求'));
    await t.pumpAndSettle();
    t.platformDispatcher.textScaleFactorTestValue = 1.8;
    addTearDown(t.platformDispatcher.clearTextScaleFactorTestValue);
    await t.pumpAndSettle();
    final button = find.widgetWithText(CupertinoButton, '扫码绑定电脑');
    await t.ensureVisible(button);
    await t.pumpAndSettle();
    expect(button.hitTestable(), findsOneWidget);
    expect(
      t.getBottomLeft(button).dy,
      lessThan(t.getTopLeft(find.byType(CupertinoTabBar)).dy),
    );
    await t.pumpWidget(const SizedBox());
  });

  test('会议超过两小时保持累计时间', () {
    expect(clock(10861), '03:01:01');
  });
  test('配对码使用固定指纹且拒绝明文和带用户信息地址', () {
    String qr(String url) => jsonEncode({
      'urls': [url],
      'pin': 'a' * 64,
      'code': 'demo',
    });
    expect(parseQr(qr('https://100.66.1.1:8848'))['code'], 'demo');
    for (final url in [
      'http://localhost',
      'https://name@host',
      'https://host/path',
    ]) {
      expect(() => parseQr(qr(url)), throwsFormatException);
    }
  });
  test('不同模块创建独立记录', () {
    expect(blank(1)['durationMs'], 0);
    expect(blank(2)['status'], 'active');
    expect(blank(3)['status'], 'todo');
    expect(blank(4)['revision'], 0);
    expect(blank(2)['id'], isNot(blank(2)['id']));
  });
}
