import 'dart:convert';
import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/main.dart';
import 'package:perch_mobile/desktop.dart';

void main() {
  testWidgets('窄屏离线可录音，业务列表不显示示例内容', (tester) async {
    await tester.binding.setSurfaceSize(const Size(320, 700));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(const Perch());
    await tester.pump();
    expect(find.text('开始离线录音'), findsOneWidget);
    await tester.tap(find.text('任务'));
    await tester.pumpAndSettle();
    expect(find.text('我的任务'), findsOneWidget);
    expect(find.text('连接电脑后查看工作数据'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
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
