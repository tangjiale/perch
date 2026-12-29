import 'dart:async';
import 'dart:convert';
import 'package:flutter/services.dart';
import 'dart:io';
import 'package:crypto/crypto.dart';
import 'package:flutter/cupertino.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/updates.dart';

class _Client extends Fake implements HttpClient {
  final List<Uri> urls = [];
  final Map data;
  _Client(this.data);
  @override
  set userAgent(String? value) {}
  @override
  void close({bool force = false}) {}
  @override
  Future<HttpClientRequest> getUrl(Uri uri) async {
    urls.add(uri);
    return _Request(
      uri.host == 'api.github.com' ? utf8.encode(jsonEncode(data)) : [1, 2, 3],
    );
  }
}

class _Request extends Fake implements HttpClientRequest {
  final List<int> bytes;
  _Request(this.bytes);
  @override
  set followRedirects(bool value) {}
  @override
  Future<HttpClientResponse> close() async => _Response(bytes);
}

class _Response extends Fake implements HttpClientResponse {
  final List<int> bytes;
  _Response(this.bytes);
  @override
  int get statusCode => 200;
  @override
  Stream<List<int>> timeout(
    Duration timeLimit, {
    void Function(EventSink<List<int>>)? onTimeout,
  }) => Stream.value(bytes);
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final asset = {
    'state': 'uploaded',
    'size': 3,
    'digest': 'sha256:${sha256.convert([1, 2, 3])}',
    'browser_download_url': 'https://example.com/other',
  };
  final data = {
    'tag_name': 'v0.2.20',
    'draft': false,
    'prerelease': false,
    'body': '更新说明',
    'assets': [
      {...asset, 'name': 'Perch_arm64-v8a.apk'},
      {...asset, 'name': 'Perch_0.2.20_arm64-v8a.apk'},
      {...asset, 'name': 'Perch_unsigned.ipa'},
      {...asset, 'name': 'Perch_0.2.20.apk'},
      {...asset, 'name': 'Perch_0.2.20_unsigned.ipa'},
    ],
  };
  test('模拟 GitHub 检查、下载、权限返回后复用，离开页面不弹安装器', () async {
    final temp = await Directory.systemTemp.createTemp();
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    const channel = MethodChannel('perch/update'),
        paths = MethodChannel('plugins.flutter.io/path_provider');
    var installs = 0;
    messenger.setMockMethodCallHandler(paths, (call) async => temp.path);
    messenger.setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'version') {
        return {'version': '0.2.19', 'build': '2004'};
      }
      expect(call.method, 'install');
      expect(call.arguments['version'], '0.2.20');
      return ++installs == 1 ? 'permission' : 'opened';
    });
    addTearDown(() async {
      messenger.setMockMethodCallHandler(channel, null);
      messenger.setMockMethodCallHandler(paths, null);
      await temp.delete(recursive: true);
    });
    final client = _Client(data), u = AppUpdates();
    await HttpOverrides.runZoned(() async {
      await u.check();
      await u.check(automatic: true);
      expect(u.showNotice, isTrue, reason: u.message);
      await u.update(() => false);
      expect(u.ready, isTrue, reason: u.message);
      expect(installs, 0);
      await u.update(() => true);
      expect(u.message, contains('允许'));
      await u.update(() => true);
      expect(installs, 2);
      expect(client.urls.length, 2);
      expect(
        client.urls.first.toString(),
        'https://api.github.com/repos/tangjiale/perch/releases/latest',
      );
      expect(client.urls.last, u.release!.url);
    }, createHttpClient: (_) => client);
    u.dispose();
  });
  Release? parse(Map value) => Release.parse(value, '0.2.19', ios: false);
  test('按数字比较，拒绝回退、同版和预发布标记', () {
    expect(newer('0.10.1', '0.9.11'), isTrue);
    expect(parse({...data, 'tag_name': 'v0.2.19'}), isNull);
    expect(parse({...data, 'tag_name': 'v0.2.9'}), isNull);
    for (final change in [
      {'draft': true},
      {'prerelease': true},
      {'tag_name': 'v0.3.0-beta'},
    ]) {
      expect(() => parse({...data, ...change}), throwsFormatException);
    }
  });
  test('仅用项目 GitHub 的固定版本和指定平台资产', () {
    expect(
      parse(data)!.url.toString(),
      'https://github.com/tangjiale/perch/releases/download/v0.2.20/Perch_0.2.20.apk',
    );
    expect(
      Release.parse(data, '0.1.0', ios: true)!.url.path,
      endsWith('/v0.2.20/Perch_0.2.20_unsigned.ipa'),
    );
  });
  test('缺包、未上传、无摘要和过大安装包不会进入更新流程', () {
    for (final change in [
      {'state': 'new'},
      {'digest': null},
      {'size': 300000000},
      {'name': 'other.apk'},
    ]) {
      expect(
        () => parse({
          ...data,
          'assets': [
            {...asset, 'name': 'Perch_arm64-v8a.apk', ...change},
          ],
        }),
        throwsFormatException,
      );
    }
  });
  test('复用文件前拒绝截断和同长度损坏的安装包', () async {
    final temp = await Directory.systemTemp.createTemp();
    addTearDown(() => temp.delete(recursive: true));
    final file = File('${temp.path}/Perch.apk');
    final release = parse(data)!;
    for (final bytes in [
      [1, 2],
      [3, 2, 1],
      [1, 2, 3],
    ]) {
      await file.writeAsBytes(bytes);
      expect(
        await verified(file, release),
        bytes.first == 1 && bytes.length == 3,
      );
    }
  });
  testWidgets('展示本机版本、构建和说明，稍后仅隐藏当前版本提示', (tester) async {
    final updates = AppUpdates()
      ..version = '0.2.19'
      ..build = '2004'
      ..release = parse(data);
    await tester.pumpWidget(
      CupertinoApp(home: UpdatePage(updates, () => false)),
    );
    expect(find.textContaining('0.2.19 · 构建 2004'), findsOneWidget);
    expect(find.textContaining('GitHub 正式版 0.2.20'), findsOneWidget);
    expect(find.text('更新说明'), findsOneWidget);
    expect(updates.showNotice, isTrue);
    updates.dismiss();
    expect(updates.showNotice, isFalse);
    updates.release = parse({...data, 'tag_name': 'v0.2.21'});
    expect(updates.showNotice, isTrue);
  });
  test('iOS 解析 manifest.plist，缺省时为 null', () {
    final withManifest = {
      ...data,
      'assets': [
        ...(data['assets'] as List),
        {
          'name': 'Perch_0.2.20_manifest.plist',
          'state': 'uploaded',
          'size': 512,
        },
      ],
    };
    expect(
      Release.parse(withManifest, '0.1.0', ios: true)!.manifestUrl?.toString(),
      'https://github.com/tangjiale/perch/releases/download/v0.2.20/Perch_0.2.20_manifest.plist',
    );
    expect(Release.parse(data, '0.1.0', ios: true)!.manifestUrl, isNull);
  });
  test('LiveContainer 无远端清单也先下载校验，离开后可复用本地包继续安装', () async {
    final temp = await Directory.systemTemp.createTemp();
    const paths = MethodChannel('plugins.flutter.io/path_provider');
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    const channel = MethodChannel('perch/update');
    messenger.setMockMethodCallHandler(paths, (call) async => temp.path);
    addTearDown(() async {
      messenger.setMockMethodCallHandler(paths, null);
      await temp.delete(recursive: true);
    });
    Map<dynamic, dynamic>? openArgs;
    messenger.setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'version') {
        return {
          'version': '0.2.19',
          'build': '48',
          'iosInstaller': 'livecontainer',
          'altStoreAvailable': 'true',
        };
      }
      expect(call.method, 'open_updater');
      openArgs = call.arguments as Map<dynamic, dynamic>;
      return 'opened';
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    final client = _Client(data), u = AppUpdates(ios: true);
    await HttpOverrides.runZoned(() async {
      await u.check();
      expect(u.supportsIosOnlineUpdate, isTrue);
      expect(u.primaryActionLabel, '下载并更新');
      expect(u.showAltStoreOption, isTrue);
      await u.openAltStore(() => true);
      expect(openArgs!['mode'], 'altstore');
      expect(openArgs!['ipaUrl'], u.release!.url.toString());
      expect(client.urls.length, 1);
      expect(u.primaryActionLabel, '下载并更新');
      u.iosInstaller = 'altstore';
      expect(u.showAltStoreOption, isFalse);
      expect(u.primaryActionLabel, '在 AltStore 中在线更新');
      u.iosInstaller = 'livecontainer';
      openArgs = null;
      var checks = 0;
      await u.update(() => ++checks == 1);
      expect(openArgs, isNull);
      expect(u.ready, isTrue);
      expect(u.primaryActionLabel, '继续在 LiveContainer 中安装');
      final file = File('${temp.path}/updates/Perch.ipa');
      expect(await verified(file, u.release!), isTrue);
      await u.update(() => true);
      expect(client.urls.length, 2);
      expect(openArgs!['mode'], 'livecontainer');
      expect(
        openArgs!['ipaUrl'],
        'https://github.com/tangjiale/perch/releases/download/v0.2.20/Perch_0.2.20_unsigned.ipa',
      );
      openArgs = null;
      await file.writeAsBytes([3, 2, 1]);
      await u.update(() => true);
      expect(client.urls.length, 3);
      expect(await verified(file, u.release!), isTrue);
      expect(openArgs, isNotNull);
    }, createHttpClient: (_) => client);
    u.dispose();
  });
  test('LiveContainer 支持手动备用分享，非安装器环境回退分享 IPA', () async {
    final temp = await Directory.systemTemp.createTemp();
    final withManifest = {
      ...data,
      'assets': [
        ...(data['assets'] as List),
        {
          'name': 'Perch_0.2.20_manifest.plist',
          'state': 'uploaded',
          'size': 512,
        },
      ],
    };
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    const channel = MethodChannel('perch/update'),
        paths = MethodChannel('plugins.flutter.io/path_provider');
    var installs = 0;
    var installerMode = 'livecontainer';
    messenger.setMockMethodCallHandler(paths, (call) async => temp.path);
    messenger.setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'version') {
        return {
          'version': '0.2.19',
          'build': '48',
          'iosInstaller': installerMode,
        };
      }
      expect(call.method, 'install');
      installs++;
      return 'opened';
    });
    addTearDown(() async {
      messenger.setMockMethodCallHandler(channel, null);
      messenger.setMockMethodCallHandler(paths, null);
      await temp.delete(recursive: true);
    });
    final client = _Client(withManifest), u = AppUpdates(ios: true);
    await HttpOverrides.runZoned(() async {
      await u.check();
      await u.update(() => true, forceShare: true);
      expect(installs, 1);
      expect(u.ready, isTrue);
      installerMode = 'share';
      u.iosInstaller = 'share';
      expect(u.supportsIosOnlineUpdate, isFalse);
      await u.update(() => true);
      expect(installs, 2);
    }, createHttpClient: (_) => client);
    u.dispose();
  });
  testWidgets('更新日志渲染标题和列表，不加载外部图片', (tester) async {
    final updates = AppUpdates(ios: true)
      ..release = Release.parse(
        {
          ...data,
          'body':
              '# 栖点 v0.2.20\n\n## 问题修复\n\n- **解决闪退**\n\n![示例](https://example.org/img)',
        },
        '0.2.19',
        ios: true,
      );
    await tester.pumpWidget(
      CupertinoApp(home: UpdatePage(updates, () => true)),
    );
    for (final text in ['栖点 v0.2.20', '问题修复', '解决闪退', '示例']) {
      expect(find.text(text, findRichText: true), findsOneWidget);
    }
    expect(find.byType(Image), findsNothing);
  });
  testWidgets('iOS LiveContainer 更新页展示在线更新、订阅源和手动备用按钮', (tester) async {
    final withManifest = {
      ...data,
      'assets': [
        ...(data['assets'] as List),
        {
          'name': 'Perch_0.2.20_manifest.plist',
          'state': 'uploaded',
          'size': 512,
        },
      ],
    };
    final updates = AppUpdates(ios: true)
      ..version = '0.2.19'
      ..build = '48'
      ..iosInstaller = 'livecontainer'
      ..release = Release.parse(withManifest, '0.2.19', ios: true);
    await tester.pumpWidget(
      CupertinoApp(home: UpdatePage(updates, () => false)),
    );
    expect(find.text('下载并更新'), findsOneWidget);
    expect(find.text('在 AltStore 中在线更新'), findsNothing);
    expect(find.text('下载并分享 IPA（手动备用）'), findsOneWidget);
    expect(find.text('复制订阅源地址（LiveContainer / AltStore）'), findsOneWidget);
  });
}
