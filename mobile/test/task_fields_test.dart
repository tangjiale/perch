import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/perch_ui.dart';

import 'editor_test.dart' show open, tap;

void main() {
  testWidgets('窄屏深色下实时显示结束日，确认后按排他边界保存', (t) async {
    await t.binding.setSurfaceSize(const Size(360, 850));
    addTearDown(() => t.binding.setSurfaceSize(null));
    t.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
    addTearDown(t.platformDispatcher.clearPlatformBrightnessTestValue);
    t.platformDispatcher.accessibilityFeaturesTestValue =
        const FakeAccessibilityFeatures(disableAnimations: true);
    addTearDown(t.platformDispatcher.clearAccessibilityFeaturesTestValue);
    final pc = await open(t, 3, {
      'schedule': {
        'kind': 'all_day',
        'start': '2026-12-01',
        'end': '2026-12-05',
        'timezone': 'Asia/Shanghai',
      },
    });
    await tap(t, '结束日期');
    expect(find.textContaining('结束日期  2026-12-04'), findsOneWidget);
    final picker = t.widget<CupertinoDatePicker>(
      find.byType(CupertinoDatePicker),
    );
    picker.onDateTimeChanged(DateTime(2026, 12, 8));
    await t.pump();
    final preview = find.text('结束日期  2026-12-08');
    expect(
      t.widget<Text>(preview).style?.color?.toARGB32(),
      PerchInk.accent.darkColor.toARGB32(),
    );
    expect(
      find.ancestor(
        of: preview,
        matching: find.byType(TweenAnimationBuilder<double>),
      ),
      findsNothing,
    );
    expect(find.text('2026-12-04'), findsOneWidget);
    expect(pc.writes, isEmpty);
    await tap(t, '确定');
    expect(find.text('2026-12-08'), findsOneWidget);
    await tap(t, '保存');
    expect(pc.writes.single['item']['schedule']['end'], '2026-12-09');
  });

  testWidgets('所属项目列表勾选当前项，切换优先级更新字段值', (t) async {
    final pc = await open(t, 3, {'projectId': 'remote'});
    await tap(t, '所属项目');
    final selected = find.widgetWithText(CupertinoListTile, '研发 · 禅道项目');
    expect(
      find.descendant(
        of: selected,
        matching: find.byIcon(CupertinoIcons.check_mark),
      ),
      findsOneWidget,
    );
    await tap(t, '研发 · 禅道项目');
    await tap(t, '优先级');
    await tap(t, '高');
    expect(find.text('高'), findsOneWidget);
    expect(find.text('普通'), findsNothing);
    expect(pc.writes, isEmpty);
  });
}
