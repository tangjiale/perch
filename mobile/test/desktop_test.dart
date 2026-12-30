import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'package:flutter/cupertino.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/main.dart' show Workbench;
import 'package:perch_mobile/recorder.dart';

class _NamedDesktop extends Desktop {
  @override
  String get owner => '019abcde-1234-7234-8123-1234deadbeef';
  @override
  String get machineName => '测试电脑';
  @override
  bool get connected => true;
  @override
  Future<void> init() async {}
  @override
  Future<dynamic> post(String path, RowData body) async => [];
}

class _Transfer extends Recorder {
  String? recipient;
  @override
  Future<void> init() async {}
  @override
  int get pending => 1;
  @override
  bool get needsConsent => true;
  @override
  Future<void> sync(
    String owner,
    RecorderPost post, {
    bool confirm = false,
  }) async {
    if (confirm) recipient = owner;
  }
}

class _Headers extends Fake implements HttpHeaders {
  @override
  set contentType(ContentType? value) {}
  @override
  void set(String name, Object value, {bool preserveHeaderCase = false}) {}
}

class _Response extends Stream<List<int>> implements HttpClientResponse {
  _Response(
    this.statusCode, [
    this.body = const {'token': 'test', 'owner': 'pc'},
  ]);
  final Object body;
  @override
  final int statusCode;
  @override
  StreamSubscription<List<int>> listen(
    void Function(List<int>)? onData, {
    Function? onError,
    void Function()? onDone,
    bool? cancelOnError,
  }) => Stream<List<int>>.value(utf8.encode(jsonEncode(body))).listen(
    onData,
    onError: onError,
    onDone: onDone,
    cancelOnError: cancelOnError,
  );
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _Request extends Fake implements HttpClientRequest {
  _Request(this.reply);
  final Future<HttpClientResponse> Function() reply;
  @override
  final headers = _Headers();
  @override
  set followRedirects(bool value) {
    expect(value, isFalse);
  }

  @override
  void add(List<int> data) => body = jsonDecode(utf8.decode(data)) as RowData;
  late final RowData body;
  @override
  Future<HttpClientResponse> close() => reply();
}

class _Client extends Fake implements HttpClient {
  _Client(this.onOpen);
  final Future<HttpClientRequest> Function(Uri) onOpen;
  @override
  void close({bool force = false}) {}
  @override
  set findProxy(String Function(Uri)? f) {}
  @override
  set connectionTimeout(Duration? d) {}
  @override
  set badCertificateCallback(bool Function(X509Certificate, String, int)? cb) {}
  @override
  Future<HttpClientRequest> postUrl(Uri url) => onOpen(url);
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final qr = jsonEncode({
    'urls': ['https://192.168.1.8:19483', 'https://100.65.2.5:19483'],
    'code': 'demo',
    'pin': 'a' * 64,
  });
  late Desktop host;
  late List<Uri> calls;
  setUp(() {
    FlutterSecureStorage.setMockInitialValues({});
    host = Desktop();
    calls = [];
  });

  Future<void> run(
    Future<HttpClientRequest> Function(Uri) open,
    Future<void> Function() work,
  ) => HttpOverrides.runZoned(
    work,
    createHttpClient: (_) => _Client((url) {
      calls.add(url);
      return open(url);
    }),
  );

  test('同一电脑换 IP 只探测原凭据，重启优先使用新地址并保留录音归属', () async {
    final changed = jsonEncode({
      ...parseQr(qr),
      'urls': ['https://192.168.3.15:19483'],
    });
    await run(
      (url) async => _Request(
        () async => url.path == '/pair'
            ? _Response(200)
            : _Response(200, {'deviceId': 'b91fe128' * 8}),
      ),
      () async {
        await host.pair(qr);
        final original = host.pairingId;
        expect(await host.refreshAddress(changed), isTrue);
        expect(host.phoneCode, 'B91FE128');
        final restored = Desktop();
        await restored.init();
        expect(restored.pairingId, original);
        expect(restored.phoneCode, 'B91FE128');
        await restored.connect();
        expect(calls.map((url) => url.path), ['/pair', '/list', '/list']);
        expect(calls.last.host, '192.168.3.15');
      },
    );
  });

  test('扫码更新地址时安全存储只读，仍可使用已验证的连接', () async {
    await run((_) async => _Request(() async => _Response(200)), () async {
      await host.pair(qr);
      final original = host.pairingId;
      final values = await Desktop.storage.readAll();
      FlutterSecureStorage.setMockInitialValues(Map.unmodifiable(values));
      await expectLater(
        host.refreshAddress(qr),
        throwsA(PairingIssue.addressStorage),
      );
      expect(host.connected, isTrue);
      final restored = Desktop();
      await restored.init();
      expect(restored.pairingId, original);
    });
  });

  test('暂时不可用不误判撤销，不重新发配对码，原授权仍可连接', () async {
    var status = 503;
    await run(
      (url) async =>
          _Request(() async => _Response(url.path == '/pair' ? 200 : status)),
      () async {
        await host.pair(qr);
        final original = host.pairingId;
        await host.connect();
        expect(host.connected, isFalse);
        expect(host.revoked, isFalse);
        await expectLater(
          host.refreshAddress(qr),
          throwsA(PairingIssue.address),
        );
        expect(host.revoked, isFalse);
        status = 200;
        await host.connect();
        expect(host.connected, isTrue);
        expect(host.pairingId, original);
        expect(calls.where((url) => url.path == '/pair'), hasLength(1));
        status = 401;
        expect(await host.refreshAddress(qr), isFalse);
        expect(host.revoked, isFalse);
        expect(host.authorizationIssue, AuthorizationIssue.invalid);
        expect(host.canAutoConnect, isFalse);
      },
    );
  });

  test('安装标识可跨重启和解绑，同名其他安装或其他电脑得到不同标识', () async {
    final dir = await Directory.systemTemp.createTemp('perch-phone');
    addTearDown(() => dir.delete(recursive: true));
    final slot = File('${dir.path}/desktop-slot');
    final requests = <_Request>[];
    await run(
      (url) async {
        final request = _Request(() async => _Response(200));
        requests.add(request);
        return request;
      },
      () async {
        await Desktop(bindingSlot: slot).pair(qr);
        final restored = Desktop(bindingSlot: slot);
        await restored.init();
        await restored.connect();
        await restored.forget();
        await restored.pair(qr);
        await restored.forget();
        await restored.pair(jsonEncode({...parseQr(qr), 'pin': 'b' * 64}));
        await Desktop(bindingSlot: File('${dir.path}/other')).pair(qr);
        final ids = requests.map((r) => r.body['installation']).toList();
        expect(ids.first, matches(RegExp(r'^[a-f0-9]{64}$')));
        expect(ids.take(3), everyElement(ids.first));
        expect(ids.toSet(), hasLength(3));
        expect(requests[1].body['probe'], isTrue);
        expect(requests[1].body.containsKey('code'), isFalse);
      },
    );
  });

  test('异证书不探测原令牌，换绑被拒绝后原凭据可重载', () async {
    final other = jsonEncode({...parseQr(qr), 'pin': 'b' * 64});
    var allowed = true;
    await run(
      (url) async => _Request(() async => _Response(allowed ? 200 : 403)),
      () async {
        await host.pair(qr);
        final original = host.pairingId;
        allowed = false;
        expect(await host.refreshAddress(other), isFalse);
        expect(calls, hasLength(1));
        await expectLater(
          host.pair(other, replace: true),
          throwsA(PairingIssue.declined),
        );
        expect(host.connected, isTrue);
        final restored = Desktop();
        await restored.init();
        expect(restored.pairingId, original);
      },
    );
  });

  test('首个局域网地址握手不匹配时可改走 Tailscale 配对', () async {
    var sent = 0;
    await run((url) async {
      expect(sent, 0);
      if (url.host.startsWith('192.')) throw const HandshakeException();
      return _Request(() async => _Response(200));
    }, () => host.pair(qr, onRequestSent: () => sent++));
    expect(sent, 1);
    expect(host.connected, true);
    expect(host.owner, 'pc');
    expect(host.machineName, isNull);
    expect(host.deviceLabel, '电脑标识  PC\n本机配对编号  暂不可用');
    expect(calls.last.host, '100.65.2.5');
  });

  test('全部地址不可达时不提示电脑确认', () async {
    await run((_) async => throw const SocketException('offline'), () async {
      await expectLater(
        host.pair(qr, onRequestSent: () => fail('尚未建立连接')),
        throwsA(PairingIssue.unreachable),
      );
    });
    expect(calls, hasLength(2));
  });

  test('电脑拒绝和手机无法保存分别提示，两种情况均不重放配对码', () async {
    FlutterSecureStorage.setMockInitialValues(const {});
    for (final status in [403, 200]) {
      calls.clear();
      await run((_) async => _Request(() async => _Response(status)), () async {
        await expectLater(
          host.pair(qr),
          throwsA(status == 403 ? PairingIssue.declined : PairingIssue.storage),
        );
      });
      expect(calls, hasLength(1));
      expect(host.owner, isNull);
    }
  });

  testWidgets('设备弹层和转交确认展示同一电脑名、短标识，传输仍用完整归属', (t) async {
    final pc = _NamedDesktop();
    final rec = _Transfer();
    await t.pumpWidget(
      CupertinoApp(
        home: Workbench(
          mode: Brightness.light,
          change: (_) {},
          desktop: pc,
          recorder: rec,
        ),
      ),
    );
    await t.pumpAndSettle();
    await t.tap(find.text('已连接'));
    await t.pumpAndSettle();
    expect(find.text('测试电脑\n电脑标识  DEADBEEF\n本机配对编号  暂不可用'), findsOneWidget);
    await t.tap(find.text('取消'));
    await t.pumpAndSettle();
    await t.tap(find.textContaining('确认转交'));
    await t.pumpAndSettle();
    expect(
      find.textContaining('测试电脑\n电脑标识  DEADBEEF\n本机配对编号  暂不可用'),
      findsOneWidget,
    );
    expect(rec.recipient, isNull);
    await t.tap(find.text('确认'));
    await t.pumpAndSettle();
    expect(rec.recipient, pc.owner);
    await t.pumpWidget(const SizedBox());
  });

  test('配对持久化电脑名，重连更新名称，旧数组和无效名称不覆盖，不更改归属', () async {
    const id = '019abcde-1234-7234-8123-1234deadbeef';
    Object probe = {'machineName': '办公室电脑', 'owner': '不可信的替换值'};
    await run(
      (url) async => _Request(
        () async => _Response(
          200,
          url.path == '/pair'
              ? {'owner': id, 'token': 'test', 'machineName': '  测试电脑  '}
              : probe,
        ),
      ),
      () async {
        await host.pair(qr);
        expect(host.machineName, '测试电脑');
        expect(host.deviceLabel, '测试电脑\n电脑标识  DEADBEEF\n本机配对编号  暂不可用');
        final restored = Desktop();
        await restored.init();
        expect(restored.machineName, '测试电脑');
        await restored.connect();
        expect(restored.machineName, '办公室电脑');
        expect(restored.owner, id);
        final again = Desktop();
        await again.init();
        expect(again.machineName, '办公室电脑');
        for (final old in [
          [],
          {'machineName': '   '},
          {'machineName': 12},
        ]) {
          probe = old;
          await again.connect();
          expect(again.connected, isTrue);
          expect(again.machineName, '办公室电脑');
          expect(again.owner, id);
        }
        await again.forget();
        expect(again.machineName, isNull);
        expect(again.owner, isNull);
      },
    );
  });

  test('旧配对升到新版探测后补齐名称，手动重连可刷新名称', () async {
    var name = '书房电脑';
    await run(
      (url) async => _Request(
        () async => url.path == '/pair'
            ? _Response(200)
            : _Response(200, {'machineName': name}),
      ),
      () async {
        await host.pair(qr);
        expect(host.machineName, isNull);
        await host.connect();
        expect(host.deviceLabel, '书房电脑\n电脑标识  PC\n本机配对编号  暂不可用');
        name = '新名称';
        await host.connect();
        expect(host.machineName, name);
        expect(host.owner, 'pc');
      },
    );
  });

  test('迟到的名称探测不能恢复已解除的设备或凭据', () async {
    final response = Completer<HttpClientResponse>();
    final sent = Completer<void>();
    await run(
      (url) async => _Request(() async {
        if (url.path == '/pair') return _Response(200);
        sent.complete();
        return response.future;
      }),
      () async {
        await host.pair(qr);
        final reconnect = host.connect();
        await sent.future;
        await host.forget();
        response.complete(_Response(200, {'machineName': '旧电脑'}));
        await reconnect;
        expect(host.connected, isFalse);
        expect(host.machineName, isNull);
        final restored = Desktop();
        await restored.init();
        expect(restored.owner, isNull);
      },
    );
  });

  test('已发出的配对结果未知，不向下一个地址重发一次性配对码', () async {
    await run(
      (url) async => _Request(() async => throw const SocketException('lost')),
      () async {
        await expectLater(host.pair(qr), throwsA(isA<SocketException>()));
      },
    );
    expect(calls, hasLength(1));
    expect(host.connected, false);
  });

  test('旧连接的迟到失败不会清除新连接', () async {
    final delayed = Completer<HttpClientResponse>();
    final started = Completer<void>();
    await run(
      (url) async => _Request(() async {
        if (url.path == '/save') {
          started.complete();
          return delayed.future;
        }
        if (url.path == '/audio') throw const SocketException('lost');
        return _Response(200);
      }),
      () async {
        await host.pair(qr);
        final lateResult = expectLater(
          host.post('/save', {}),
          throwsA(isA<SocketException>()),
        );
        await started.future;
        await expectLater(
          host.post('/audio', {}),
          throwsA(isA<SocketException>()),
        );
        await host.connect();
        expect(host.connected, true);
        delayed.completeError(const SocketException('late'));
        await lateResult;
        expect(host.connected, true);
        expect(calls.where((u) => u.path == '/save'), hasLength(1));
      },
    );
  });

  test('无效配对码始终返回格式错误', () {
    for (final value in ['null', '[]', '{}', '{"urls":[2]}']) {
      expect(() => parseQr(value), throwsFormatException);
    }
  });

  test('无效录音回执不能推进分片或确认整场已保存', () async {
    await run((_) async => _Request(() async => _Response(200)), () async {
      await host.pair(qr);
      await expectLater(host.post('/chunk', {'seq': 0}), throwsStateError);
      await expectLater(
        host.post('/finish', {'id': 'a', 'count': 2}),
        throwsStateError,
      );
    });
  });

  test('同会议中另一段采集的完成回执不能触发本机清理', () async {
    await run(
      (url) async => _Request(
        () async => url.path == '/pair'
            ? _Response(200)
            : _Response(200, {
                'id': 'a',
                'mobileUpload': {
                  'finished': true,
                  'nextSeq': 2,
                  'capture': 'other',
                },
              }),
      ),
      () async {
        await host.pair(qr);
        await expectLater(
          host.post('/finish', {'id': 'a', 'count': 2, 'capture': 'current'}),
          throwsStateError,
        );
      },
    );
  });

  test('安全存储拒绝操作时停用旧凭据，重启不回连且可以换槽配对', () async {
    final dir = await Directory.systemTemp.createTemp('perch-binding');
    addTearDown(() => dir.delete(recursive: true));
    final slot = File('${dir.path}/desktop-slot');
    final values = <String, String>{};
    FlutterSecureStorage.setMockInitialValues(values);
    await run((url) async => _Request(() async => _Response(200)), () async {
      final pc = Desktop(bindingSlot: slot);
      await pc.init();
      await pc.pair(qr);
      FlutterSecureStorage.setMockInitialValues(Map.unmodifiable(values));
      await pc.forget();
      expect(pc.retiredCredential, isTrue);
      expect(pc.owner, isNull);
      expect(await slot.readAsString(), matches(RegExp(r'^[a-f0-9-]{36}$')));
      FlutterSecureStorage.setMockInitialValues(values);
      final restored = Desktop(bindingSlot: slot);
      await restored.init();
      expect(restored.owner, isNull);
      await restored.pair(qr);
      final again = Desktop(bindingSlot: slot);
      await again.init();
      expect(again.pairingId, restored.pairingId);
      expect(again.owner, 'pc');
    });
  });

  test('电脑删除授权后本地解绑不发请求，重启并重新扫码同电脑获得新的配对标识', () async {
    await run(
      (url) async => _Request(
        () async => url.path == '/pair'
            ? _Response(200)
            : _Response(401, {'error': '已移除', 'reason': 'removed'}),
      ),
      () async {
        await host.pair(qr);
        final previous = host.pairingId;
        expect(previous, isNotNull);
        await host.connect();
        expect(host.revoked, isTrue);
        await host.forget();
        final restored = Desktop();
        await restored.init();
        expect(restored.owner, isNull);
        expect(calls, hasLength(2));
        await restored.pair(qr);
        expect(restored.owner, 'pc');
        expect(restored.pairingId, isNot(previous));
        final again = Desktop();
        await again.init();
        expect(again.pairingId, restored.pairingId);
      },
    );
  });

  for (final issue in [
    AuthorizationIssue.removed,
    AuthorizationIssue.replaced,
  ]) {
    test('${issue.label}不复核、不尝试其他地址，重启和扫码也不能复活原授权', () async {
      await run(
        (url) async => _Request(
          () async => url.path == '/pair'
              ? _Response(200)
              : _Response(401, {'error': '授权失效', 'reason': issue.name}),
        ),
        () async {
          await host.pair(qr);
          final original = host.pairingId;
          await expectLater(
            host.post('/save', {}),
            throwsA(isA<HttpException>()),
          );
          expect(host.authorizationIssue, issue);
          expect(host.revoked, isTrue);
          expect(host.connected, isFalse);
          await host.connect();
          final restored = Desktop();
          await restored.init();
          expect(restored.statusLabel, issue.label);
          expect(restored.pairingId, original);
          expect(restored.owner, 'pc');
          await restored.connect();
          expect(await restored.refreshAddress(qr), isFalse);
          expect(calls.map((url) => url.path), ['/pair', '/save']);
          await restored.forget();
          expect(restored.authorizationIssue, isNull);
          expect(restored.owner, isNull);
        },
      );
    });
  }

  test('旧版错误文案不能证明移除，复核成功只恢复连接，不确认或重放写入', () async {
    final requests = <_Request>[];
    await run(
      (url) async {
        final req = _Request(
          () async => switch (url.path) {
            '/pair' => _Response(200),
            '/save' => _Response(401, {'error': '电脑已移除此设备'}),
            '/list' => _Response(200, {'deviceId': '1aB2cD34' * 8}),
            _ => throw StateError('意外请求'),
          },
        );
        requests.add(req);
        return req;
      },
      () async {
        await host.pair(qr);
        final original = host.pairingId;
        await expectLater(
          host.post('/save', {'id': 'task'}),
          throwsA(isA<HttpException>()),
        );
        expect(host.connected, isTrue);
        expect(host.authorizationIssue, isNull);
        expect(host.pairingId, original);
        expect(host.phoneCode, '1AB2CD34');
        expect(calls.map((url) => url.path), ['/pair', '/save', '/list']);
        expect(calls.last.authority, calls[1].authority);
        expect(requests.last.body, {'kind': 'task', 'probe': true});
      },
    );
  });

  for (final scan in [false, true]) {
    test('两次 401 后停自动重连，${scan ? "同证书扫码" : "手动重连"}一次即可恢复原绑定', () async {
      var accepted = false;
      final requests = <_Request>[];
      await run(
        (url) async {
          final req = _Request(
            () async => url.path == '/pair'
                ? _Response(200)
                : accepted
                ? _Response(200, [])
                : _Response(401, {'error': '授权失效', 'reason': 'invalid'}),
          );
          requests.add(req);
          return req;
        },
        () async {
          await host.pair(qr);
          final original = host.pairingId;
          await Future.wait([host.connect(), host.connect()]);
          expect(host.revoked, isFalse);
          expect(host.canAutoConnect, isFalse);
          expect(host.statusLabel, '授权失效');
          expect(calls.map((u) => u.path), ['/pair', '/list', '/list']);
          expect(calls[1], calls.last);
          final restored = Desktop();
          await restored.init();
          expect(restored.canAutoConnect, isFalse);
          expect(restored.authorizationIssue, AuthorizationIssue.invalid);
          accepted = true;
          if (scan) {
            final changed = jsonEncode({
              ...parseQr(qr),
              'urls': ['https://192.168.3.15:19483'],
            });
            expect(await restored.refreshAddress(changed), isTrue);
            expect(calls.last.host, '192.168.3.15');
          } else {
            await restored.connect();
          }
          expect(calls, hasLength(4));
          expect(calls.last.path, '/list');
          expect(requests.last.body, {'kind': 'task', 'probe': true});
          expect(restored.connected, isTrue);
          expect(restored.canAutoConnect, isTrue);
          expect(restored.authorizationIssue, isNull);
          final again = Desktop();
          await again.init();
          expect(again.authorizationIssue, isNull);
          expect(again.pairingId, original);
          expect(again.owner, 'pc');
        },
      );
    });
  }

  test('失效后手动重连首选地址离线，可从同证书的备用地址恢复', () async {
    var manual = false;
    await run(
      (url) async {
        if (url.path == '/pair') return _Request(() async => _Response(200));
        if (!manual) return _Request(() async => _Response(401));
        if (url.host == '192.168.1.8') throw const SocketException('局域网离线');
        return _Request(
          () async => _Response(200, {'deviceId': 'abcd1234' * 8}),
        );
      },
      () async {
        await host.pair(qr);
        final original = host.pairingId;
        await host.connect();
        expect(host.authorizationIssue, AuthorizationIssue.invalid);
        expect(calls, hasLength(3));
        manual = true;
        await host.connect();
        expect(host.connected, isTrue);
        expect(host.pairingId, original);
        expect(host.phoneCode, 'ABCD1234');
        expect(calls.last.host, '100.65.2.5');
        expect(calls.where((url) => url.path == '/pair'), hasLength(1));
      },
    );
  });

  test('复核仅一次，临时故障为离线，后续明确替换则立即停用', () async {
    var unavailable = true;
    await run(
      (url) async => _Request(() async {
        if (url.path == '/pair') return _Response(200);
        if (calls.length.isEven) return _Response(401, {'reason': 'unknown'});
        return unavailable
            ? _Response(503)
            : _Response(401, {'reason': 'replaced', 'error': '已替换'});
      }),
      () async {
        await host.pair(qr);
        await host.connect();
        expect(host.statusLabel, '电脑离线');
        expect(host.authorizationIssue, isNull);
        expect(host.canAutoConnect, isFalse);
        expect(calls, hasLength(3));
        unavailable = false;
        await host.connect();
        expect(host.authorizationIssue, AuthorizationIssue.replaced);
        expect(calls, hasLength(5));
        expect(calls.map((u) => u.host).toSet(), hasLength(1));
      },
    );
  });

  test('旧业务复核期间解绑再配对，迟到的撤销不能覆盖新凭据', () async {
    final probe = Completer<HttpClientResponse>();
    final sent = Completer<void>();
    await run(
      (url) async => _Request(() async {
        if (url.path == '/pair') return _Response(200);
        if (url.path == '/save') return _Response(401);
        sent.complete();
        return probe.future;
      }),
      () async {
        await host.pair(qr);
        final failure = expectLater(
          host.post('/save', {}),
          throwsA(isA<HttpException>()),
        );
        await sent.future;
        final connecting = host.connect();
        await host.forget();
        await host.pair(qr);
        final current = host.pairingId;
        probe.complete(_Response(401, {'reason': 'removed'}));
        await failure;
        await connecting;
        expect(host.connected, isTrue);
        expect(host.authorizationIssue, isNull);
        final restored = Desktop();
        await restored.init();
        expect(restored.pairingId, current);
        expect(restored.authorizationIssue, isNull);
        expect(calls.map((u) => u.path), ['/pair', '/save', '/list', '/pair']);
      },
    );
  });

  test('配对码收到 401 不复核也不重发', () async {
    await run((url) async => _Request(() async => _Response(401)), () async {
      await expectLater(host.pair(qr), throwsA(PairingIssue.declined));
      expect(calls.single.path, '/pair');
    });
  });

  test('安装文件丢失从安全凭据恢复，重启、解绑后沿用，异证书隔离', () async {
    final dir = await Directory.systemTemp.createTemp('perch-seed');
    addTearDown(() => dir.delete(recursive: true));
    final slot = File('${dir.path}/desktop-slot');
    final file = File('${slot.path}.installation');
    final requests = <_Request>[];
    await run(
      (url) async {
        final req = _Request(() async => _Response(200));
        requests.add(req);
        return req;
      },
      () async {
        await Desktop(bindingSlot: slot).pair(qr);
        final seed = await file.readAsString();
        final id = requests.first.body['installation'];
        final creds = jsonDecode((await Desktop.storage.read(key: 'desktop'))!);
        expect(creds['installation'], id);
        await file.delete();
        final restored = Desktop(bindingSlot: slot);
        await restored.init();
        await restored.connect();
        expect(await file.readAsString(), seed);
        await restored.pair(qr, replace: true);
        await restored.forget();
        final fresh = Desktop(bindingSlot: slot);
        await fresh.pair(qr);
        await fresh.pair(
          jsonEncode({...parseQr(qr), 'pin': 'e' * 64}),
          replace: true,
        );
        expect(
          requests.take(4).map((r) => r.body['installation']),
          everyElement(id),
        );
        expect(requests.last.body['installation'], isNot(id));
        expect(
          requests.any((r) => r.body.containsKey('installationSeed')),
          isFalse,
        );
      },
    );
  });

  test('配对只接受 64 位十六进制，旧编号大写且无效探测不覆盖', () async {
    Object reply = {'deviceId': 'not-valid'};
    await run(
      (url) async => _Request(
        () async => url.path == '/pair'
            ? _Response(200, {
                'owner': 'abc',
                'token': 'test',
                'deviceId': 'ab12cdef' * 8,
              })
            : _Response(200, reply),
      ),
      () async {
        await host.pair(qr);
        expect(host.phoneCode, 'AB12CDEF');
        final creds = jsonDecode((await Desktop.storage.read(key: 'desktop'))!);
        creds['phoneCode'] = 'ab12cdef';
        creds.remove('installation');
        await Desktop.storage.write(key: 'desktop', value: jsonEncode(creds));
        final restored = Desktop();
        await restored.init();
        expect(restored.phoneCode, 'AB12CDEF');
        for (final old in [
          [],
          {'deviceId': 'abcdef12'},
          {'deviceId': 'z' * 64},
        ]) {
          reply = old;
          await restored.connect();
          expect(restored.phoneCode, 'AB12CDEF');
        }
        expect(restored.deviceLabel, '电脑标识  ABC\n本机配对编号  AB12CDEF');
        expect(restored.owner, 'abc');
        expect(
          jsonDecode(
            (await Desktop.storage.read(key: 'desktop'))!,
          )['installation'],
          isNotNull,
        );
      },
    );
  });
}
