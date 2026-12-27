// 由 Rust 的 flutter_desktop_roundtrip 显式调用。拒绝真实设备地址。
import 'dart:convert';
import 'dart:io';
import 'package:cryptography/cryptography.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/main.dart';
import 'package:perch_mobile/recorder.dart';
import 'fixture_mic.dart';

void main() {
  test('真实桌面 TLS 配对、凭据重载、四模块读写和断点补传', () async {
    final qr = Platform.environment['PERCH_TEST_QR']!;
    final urls = parseQr(qr)['urls'] as List;
    expect(Uri.parse(urls.single).host, '127.0.0.1');
    FlutterSecureStorage.setMockInitialValues({});
    await Desktop().pair(qr);
    final pc = Desktop();
    await pc.init();
    expect(pc.machineName, '测试电脑');
    await pc.connect();
    expect(pc.connected, isTrue);
    expect(pc.machineName, '测试电脑');
    for (int k = 1; k <= 4; k++) {
      final kind = kinds[k];
      final draft = blank(k)..['title'] = '联调';
      final created = await pc.post('/save', {'kind': kind, 'item': draft});
      final id = created['id'];
      expect(id, k == 2 ? 'local-bug-${draft["id"]}' : draft['id']);
      final rows = await pc.post('/list', {'kind': kind}) as List;
      expect(rows.single['id'], id);
      final saved = await pc.post('/save', {
        'kind': kind,
        'item': {'id': id, 'revision': created['revision'], 'title': '更新'},
      });
      final detail = await pc.post('/get', {'kind': kind, 'id': id});
      expect(detail['title'], '更新');
      await expectLater(
        pc.post('/delete', {'kind': kind, 'item': created}),
        throwsStateError,
      );
      final deleted = await pc.post('/delete', {'kind': kind, 'item': saved});
      expect(deleted['ok'], true);
    }
    final dir = await Directory.systemTemp.createTemp('perch-roundtrip-');
    final mic = TestMic();
    final recorder = Recorder.testing(
      dir,
      await AesGcm.with256bits().newSecretKey(),
      mic,
    );
    addTearDown(() async {
      await recorder.stop();
      recorder.dispose();
      await dir.delete(recursive: true);
    });
    await recorder.start(pc.owner);
    mic.feed(32000);
    await recorder.mark();
    mic.feed(16000);
    await recorder.stop();
    await expectLater(
      recorder.sync(pc.owner!, (path, body) async {
        await pc.post(path, body);
        throw const SocketException('模拟首片已入库但回执丢失');
      }),
      throwsA(isA<SocketException>()),
    );
    expect(recorder.pending, 1);
    await recorder.sync(pc.owner!, pc.post);
    expect(recorder.pending, 0);
    final meetings = await pc.post('/list', {'kind': 'meeting'}) as List;
    final id = meetings.single['id'];
    final detail = await pc.post('/get', {'kind': 'meeting', 'id': id});
    expect(detail['durationMs'], 1500);
    expect(detail['audioChunks'], 2);
    expect(detail['markers'].single['atMs'], 1000);
    final audio = await pc.post('/audio', {
      'id': id,
      'startMs': 999,
      'endMs': 1001,
    });
    expect(base64Decode(audio['audioBase64']).length, 44 + 64);
  });
}
