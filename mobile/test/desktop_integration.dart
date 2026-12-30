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
    final original = pc.pairingId;
    final code = pc.phoneCode;
    expect(code, matches(RegExp(r'^[A-F0-9]{8}$')));
    await pc.connect();
    // 已消费的一次性二维码只能复用地址，不能再次申请授权。
    expect(await pc.refreshAddress(qr), isTrue);
    expect(pc.phoneCode, code);
    expect(pc.pairingId, original);
    expect(pc.connected, isTrue);
    expect(pc.machineName, '测试电脑');
    if (Platform.environment['PERCH_TEST_AGENT'] == 'true') {
      final index = await pc.post('/agent/index', {});
      final project = index['projects'].single;
      expect(project['name'], '模拟项目');
      expect(project['canonicalRoot'], isNull);
      final created = await pc.post('/agent/create', {
        'projectId': project['id'],
        'title': '联调对话',
      });
      expect(created['id'], isNotEmpty);
      final blank = await pc.post('/agent/chat', {'id': created['id']});
      final pin = {
        'id': created['id'],
        'revision': blank['revision'],
        'action': 'pin',
        'pinned': true,
      };
      await pc.post('/agent/action', pin);
      await expectLater(
        pc.post('/agent/action', pin),
        throwsA(isA<AgentRequestError>()),
      );
      expect(
        (await pc.post('/agent/chat', {'id': created['id']}))['pinned'],
        true,
      );
      final choices = await pc.post('/agent/models', {});
      expect(choices.single['label'], '测试模型');
      expect(choices.single['binaryPath'], isNull);
      final id = index['conversations'].single['id'];
      final detail = await pc.post('/agent/chat', {'id': id});
      expect(detail['messages'].first['content'], '电脑提问');
      final desktopMessage = detail['messages'].first;
      final document = desktopMessage['attachments'].single;
      expect(document['name'], '说明.txt');
      expect(document['path'], isNull);
      final part = await pc.post('/agent/attachment', {
        'id': id,
        'messageId': desktopMessage['id'],
        'attachment': document['id'],
        'offset': 0,
      });
      expect(part, {'bytes': 'YWJj', 'offset': 0, 'size': 3});
      expect(detail['messages'].last['agentType'], 'claude');
      expect(detail['messages'].last['model'], 'test-actual');
      final request = <String, dynamic>{
        'id': id,
        'revision': detail['revision'],
        'content': '联调问题',
        'selection': {
          'connection': 'claude',
          'model': 'test-requested',
          'effort': 'high',
        },
        'file': {
          'name': '测试.png',
          'bytes': base64Encode([137, 80, 78, 71, 13, 10, 26, 10]),
        },
        'requestId': newId(),
      };
      await expectLater(
        pc.post('/agent/send', {
          ...request,
          'selection': {'connection': 'claude', 'model': 'unknown'},
        }),
        throwsA(isA<AgentRequestError>()),
      );
      final reply = await pc.post('/agent/send', request);
      expect(reply['runId'], isNotEmpty);
      var sawStream = false;
      for (int i = 0; i < 60; i++) {
        final chat = await pc.post('/agent/chat', {'id': id});
        if (chat['runId'] == null) break;
        if (chat['liveText'] == '模拟回复') {
          expect(chat['runAgentType'], 'claude');
          expect(chat['runModel'], 'test-requested');
          sawStream = true;
        }
        await Future<void>.delayed(const Duration(milliseconds: 100));
      }
      expect(sawStream, isTrue);
      final result = await pc.post('/agent/chat', {'id': id});
      expect(result['runId'], isNull);
      expect((result['messages'] as List).map((m) => m['content']), [
        '电脑提问',
        '模拟回复',
        '联调问题',
        '模拟回复',
      ]);
      expect(result['messages'].last['usage']['total'], 68);
      final overview = await pc.post('/agent/overview', {'id': id});
      expect(overview['stats']['byAgent'], isNotEmpty);
      expect(overview['files'], isList);
      expect(overview['workspacePath'], isNull);
      await expectLater(
        pc.post('/agent/send', {
          ...request,
          'revision': result['revision'],
          'requestId': newId(),
          'after': 'previous-run',
        }),
        throwsA(
          isA<AgentRequestError>().having((e) => e.status, 'status', 409),
        ),
      );
      final user = result['messages'][2];
      final file = user['attachments'].single;
      expect(file['path'], isNull);
      final image = await pc.post('/agent/image', {
        'id': id,
        'messageId': user['id'],
        'attachment': file['id'],
      });
      expect(image['bytes'], request['file']['bytes']);
      final incremental = await pc.post('/agent/chat', {
        'id': id,
        'after': result['messages'][2]['seq'],
      });
      expect(incremental['messages'].single['role'], 'assistant');
      for (final revision in [request['revision'], result['revision']]) {
        await expectLater(
          pc.post('/agent/send', {...request, 'revision': revision}),
          throwsA(
            isA<AgentRequestError>().having((e) => e.status, 'status', 409),
          ),
        );
      }
      final usage = await pc.post('/agent/usage', {});
      expect(usage.single['value'], 32);
      expect(jsonEncode(usage), isNot(contains('private-account')));
    }
    for (int k = 1; k <= 4; k++) {
      final kind = kinds[k];
      final draft = blank(k)..['title'] = '联调';
      const rich = '<p><strong>联调内容</strong><br>换行</p>';
      final field = [null, null, 'steps', 'notes', 'description'][k];
      if (field != null) draft[field] = rich;
      if (k == 2) draft['stepsFormat'] = 'html';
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
      if (field != null) {
        expect(detail[field], contains('<strong>联调内容</strong>'));
        expect(detail[field], created[field]);
      }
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
    final meeting =
        await pc.post('/save', {
              'kind': 'meeting',
              'item': {
                'revision': 0,
                'title': '联调会议',
                'context': {
                  'participants': ['小周'],
                  'background': '联调测试',
                },
              },
            })
            as RowData;
    await recorder.start(pc.owner, meeting: meeting);
    final sample = Platform.environment['PERCH_TEST_LIVE_PCM'];
    if (sample != null) {
      final pcm = File(sample).readAsBytesSync();
      final expectedSpeakers = int.tryParse(
        Platform.environment['PERCH_TEST_LIVE_SPEAKERS'] ?? '',
      );
      int speakerCount() => recorder.live.lines
          .map((l) => l.speaker)
          .whereType<String>()
          .toSet()
          .length;
      for (int i = 0; i + 32000 <= pcm.length; i += 32000) {
        mic.stream.add(pcm.sublist(i, i + 32000));
        if (i == 4 * 32000) {
          // 中途失联，连续两片只在手机持久化，重连后按原序号发送。
          recorder.live.interrupt();
          await expectLater(
            recorder.sync(
              pc.owner!,
              (_, _) async => throw const SocketException('offline'),
            ),
            throwsA(isA<SocketException>()),
          );
          expect(recorder.active, isTrue);
          continue;
        }
        if (i == 5 * 32000) continue;
        await recorder.sync(pc.owner!, pc.post);
        await recorder.preview(pc.owner!, pc.post);
        await Future<void>.delayed(
          Duration(milliseconds: expectedSpeakers == null ? 130 : 450),
        );
      }
      // 模型会先回几个字的临时稿。等到恢复连接后的词组出现再检查，仍在录音中。
      final phrase = Platform.environment['PERCH_TEST_LIVE_TEXT'];
      String captions() => recorder.live.lines.map((l) => l.text).join();
      bool recognized() =>
          (phrase == null
              ? captions().length > 2
              : captions().contains(phrase)) &&
          (expectedSpeakers == null || speakerCount() >= expectedSpeakers);
      for (var i = 0; i < 100 && !recognized(); i++) {
        await Future<void>.delayed(const Duration(milliseconds: 100));
        await recorder.preview(pc.owner!, pc.post);
      }
      expect(recorder.active, isTrue);
      expect(recorder.live.lines, isNotEmpty, reason: recorder.live.message);
      if (expectedSpeakers != null) {
        expect(speakerCount(), expectedSpeakers, reason: '录音结束前应收到已识别的说话人');
      }
      if (expectedSpeakers == null || expectedSpeakers == 0) {
        expect(
          recorder.live.lines.first.speakerStatus,
          expectedSpeakers == 0 ? 'unavailable' : 'disabled',
        );
      }
      expect(recognized(), isTrue, reason: recorder.live.message);
      final before = await pc.post('/get', {
        'kind': 'meeting',
        'id': meeting['id'],
      });
      expect(before['mobileUpload']['finished'], isFalse);
      expect(before['segments'], isEmpty);
      expect(before['audioChunks'], pcm.length ~/ 32000);
      await recorder.stop();
      await recorder.sync(pc.owner!, pc.post);
      for (var i = 0; i < 100; i++) {
        final saved = await pc.post('/get', {
          'kind': 'meeting',
          'id': meeting['id'],
        });
        if (saved['segments'].isNotEmpty) {
          expect(saved['mobileUpload']['finished'], isTrue);
          expect(saved['title'], '联调会议');
          if (expectedSpeakers != null) {
            final segments = (saved['segments'] as List).cast<RowData>();
            expect(
              segments.map((s) => s['speaker']).whereType<String>().toSet(),
              hasLength(expectedSpeakers),
            );
          }
          expect(saved['durationMs'], pcm.length ~/ 32000 * 1000);
          return;
        }
        await Future<void>.delayed(const Duration(milliseconds: 100));
      }
      fail('未获取最终稿');
    }
    mic.feed(32000);
    await recorder.mark();
    mic.feed(16000);
    await expectLater(
      recorder.sync(pc.owner!, (path, body) async {
        await pc.post(path, body);
        throw const SocketException('模拟首片已入库但回执丢失');
      }),
      throwsA(isA<SocketException>()),
    );
    expect(recorder.pending, 1);
    await recorder.sync(pc.owner!, pc.post);
    await recorder.preview(pc.owner!, pc.post);
    expect(recorder.live.message, contains('未启用'));
    await recorder.stop();
    await recorder.sync(pc.owner!, pc.post);
    expect(recorder.pending, 0);
    final meetings = await pc.post('/list', {'kind': 'meeting'}) as List;
    final id = meetings.single['id'];
    final detail = await pc.post('/get', {'kind': 'meeting', 'id': id});
    expect(id, meeting['id']);
    expect(detail['context']['participants'], ['小周']);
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
