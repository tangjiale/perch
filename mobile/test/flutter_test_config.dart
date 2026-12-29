import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  // 桌面联调需要真实回环 TLS，Widget 测试绑定会拦截 HttpClient。
  if (Platform.environment.containsKey('PERCH_TEST_QR')) {
    await testMain();
    return;
  }
  TestWidgetsFlutterBinding.ensureInitialized();
  // Flutter 的测试渲染器不会自动注册包字体。名称需与 IconData 的包前缀一致。
  final icons = FontLoader('packages/cupertino_icons/CupertinoIcons')
    ..addFont(
      rootBundle.load('packages/cupertino_icons/assets/CupertinoIcons.ttf'),
    );
  await icons.load();
  await testMain();
}
