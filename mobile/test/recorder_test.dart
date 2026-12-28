import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:cryptography/cryptography.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/recorder.dart';
import 'package:record/record.dart';

import 'fixture_mic.dart';

void main() {
  late Directory tmp;
  late TestMic mic;
  late Recorder r;
  late SecretKey key;
  late List<Map<String, dynamic>> log;
  Future<dynamic> post(String path, Map<String, dynamic> body) async {
    log.add({'path': path, ...body});
  }

  Recorder reopen() => Recorder.testing(tmp, key, TestMic());
  setUp(() async {
    tmp = await Directory.systemTemp.createTemp('perch-recorder-');
    key = await AesGcm.with256bits().newSecretKey();
    mic = TestMic();
    r = Recorder.testing(tmp, key, mic);
    log = [];
  });
  tearDown(() async {
    await r.stop();
    r.dispose();
    await tmp.delete(recursive: true);
  });

  test('预先创建的会议沿用同一标识，录音完成后忽略迟到的文字', () async {
    await r.start(
      'A',
      meeting: {'title': '评审会', 'id': 'remote-id', 'revision': 4},
    );
    expect(r.meetingTitle, '评审会');
    await r.preview('A', post);
    expect(log, isEmpty);
    mic.feed(32000);
    await r.sync('A', post);
    expect(log.single['meetingRevision'], 4);
    expect(log.single['id'], 'remote-id');
    expect(log.single['capture'], isNotNull);
    await r.preview('B', post);
    expect(log, hasLength(1));
    final delayed = Completer<dynamic>();
    final preview = r.preview('A', (path, body) {
      expect(path, '/live-transcript');
      expect(body['id'], 'remote-id');
      return delayed.future;
    });
    mic.feed(16000);
    await r.stop();
    delayed.complete({'id': 'remote-id', 'status': 'notConfigured'});
    await preview;
    expect(r.live.message, isNot(contains('未启用')));
    await r.sync('A', post);
    expect(log.map((e) => e['path']), ['/chunk', '/chunk', '/finish']);
    expect(log.map((e) => e['id']).toSet(), {'remote-id'});
    expect(log.map((e) => e['capture']).toSet(), {log.first['capture']});
  });

  test('离线会议资料加密恢复，转交新电脑不沿用原电脑会议标识', () async {
    for (final linked in [false, true]) {
      log.clear();
      await r.start(
        'A',
        meeting: {
          if (linked) ...{'id': 'remote-id', 'revision': 2},
          'title': 'confidential',
          'context': {
            'participants': ['李明'],
          },
        },
      );
      mic.feed(64000);
      await r.stop();
      final dir = await tmp.list().firstWhere(
        (f) => f is Directory && !f.path.endsWith('.done'),
      );
      expect(
        latin1.decode(await File('${dir.path}/meeting').readAsBytes()),
        isNot(contains('confidential')),
      );
      final restored = reopen();
      final owner = linked ? 'B' : 'A';
      await restored.sync(owner, post);
      if (linked) {
        expect(log, isEmpty);
        await restored.sync(owner, post, confirm: true);
      }
      expect(log.first['id'], isNot('remote-id'));
      expect(log.first['title'], 'confidential');
      expect(log.first['context']['participants'], ['李明']);
      expect(log.last.containsKey('capture'), isFalse);
      expect(log[1].containsKey('context'), isFalse);
      restored.dispose();
    }
  });

  test('暂停续录同一场；解密后是规范 WAV，尾片补齐整毫秒，标记按采集时长', () async {
    await Future.wait([r.start('host'), r.start('host')]);
    mic.feed(32000);
    await r.mark();
    await r.pause();
    expect(r.paused, true);
    await r.resume();
    mic.feed(32202);
    await Future.wait([r.stop(), r.stop()]);
    expect(r.seconds, 2);
    expect(r.pending, 1);
    final dir = await tmp.list().firstWhere((f) => f is Directory);
    expect(
      await File('${dir.path}/0').readAsBytes(),
      isNot(equals(Uint8List(32000)..fillRange(0, 32000, 75))),
    );
    expect(
      latin1.decode(await File('${dir.path}/meta').readAsBytes()),
      isNot(contains('host')),
    );
    await Future.wait([r.sync('host', post), r.sync('host', post)]);
    expect(log.map((b) => b['id']).toSet(), hasLength(1));
    expect(log.map((b) => b['seq']), [0, 1, 2, null]);
    final wav = base64Decode(log[2]['wav']);
    final header = ByteData.sublistView(wav);
    expect(ascii.decode(wav.sublist(0, 4)), 'RIFF');
    expect(header.getUint32(24, Endian.little), 16000);
    expect(header.getUint16(22, Endian.little), 1);
    expect(header.getUint16(34, Endian.little), 16);
    expect(header.getUint32(40, Endian.little), 224);
    expect(wav[245], 75);
    expect(wav[246], 0);
    expect(log.last['path'], '/finish');
    expect(log.last['marks'], [1000]);
    expect(log.last['count'], 3);
    expect(r.pending, 0);
  });

  test('断网重启从首个未确认片重试，结束确认丢失仅补 finish', () async {
    await r.start('A');
    mic.feed(64000);
    await r.stop();
    await expectLater(
      r.sync('A', (path, body) async {
        if (body['seq'] == 1) throw const SocketException('offline');
        await post(path, body);
      }),
      throwsA(isA<SocketException>()),
    );
    final again = reopen();
    await expectLater(
      again.sync('A', (path, body) async {
        if (path == '/finish') throw TimeoutException('lost');
        await post(path, body);
      }),
      throwsA(isA<TimeoutException>()),
    );
    expect(again.pending, 1);
    final last = reopen();
    await last.sync('A', post);
    expect(log.map((b) => b['seq']), [0, 1, null]);
    expect(last.pending, 0);
    again.dispose();
    last.dispose();
  });

  test('离线无归属录音先冻结，明确转交后发送', () async {
    await r.start(null);
    mic.feed(128);
    await r.stop();
    await r.sync('B', post);
    expect(log, isEmpty);
    expect(r.needsConsent, true);
    await r.sync('B', post, confirm: true);
    expect(log, hasLength(2));
  });

  test('重启沿用配对标识自动补传，新配对保留同一电脑的旧录音等待确认', () async {
    r.usePairing('first-pair');
    await r.start('A');
    mic.feed(32000);
    await r.stop();
    final restored = reopen()..usePairing('first-pair');
    await restored.init();
    expect(restored.needsConsent, isFalse);
    restored.unbind();
    restored.dispose();
    final fresh = reopen()..usePairing('second-pair');
    await fresh.sync('A', post);
    expect(log, isEmpty);
    expect(fresh.needsConsent, isTrue);
    await fresh.sync('A', post, confirm: true);
    expect(log.map((row) => row['path']), ['/chunk', '/finish']);
    expect(fresh.pending, 0);
    fresh.dispose();
  });

  test('解绑不等待在途网络，旧确认无效；重启后同电脑仍需同意，换绑从零开始', () async {
    await r.start('A');
    mic.feed(64000);
    await r.stop();
    final started = Completer<void>(), release = Completer<void>();
    final old = r.sync('A', (path, body) async {
      await post(path, body);
      if (body['seq'] == 1) {
        started.complete();
        await release.future;
      }
    });
    await started.future;
    r.unbind();
    release.complete();
    await old;
    final again = reopen()..usePairing('new-pairing');
    await again.sync('A', post);
    await again.sync('B', post);
    expect(log, hasLength(2));
    expect(again.needsConsent, true);
    await again.sync('B', post, confirm: true);
    expect(log.map((b) => b['seq']), [0, 1, 0, 1, null]);
    again.dispose();
  });

  test('录音中同步只传完整片；重启恢复持久化片，完成后才清理', () async {
    await r.start('A');
    mic.feed(32160);
    await r.sync('A', post);
    expect(log.single['seq'], 0);
    await r.pause();
    final snapshot = await Directory('${tmp.path}/snapshot').create();
    for (final f in await tmp.list(recursive: true).toList()) {
      if (f is! File) continue;
      final copy = File('${snapshot.path}${f.path.substring(tmp.path.length)}');
      await copy.parent.create(recursive: true);
      await f.copy(copy.path);
    }
    final crash = Recorder.testing(snapshot, key, TestMic());
    await crash.sync('A', post);
    expect(log.map((b) => b['seq']), [0, 1, null]);
    expect(log.last['count'], 2);
    crash.dispose();
  });

  test('密文被调换时中止，不发送错误录音', () async {
    await r.start('A');
    mic.feed(64000);
    await r.stop();
    final dir = await tmp.list().firstWhere((e) => e is Directory);
    await File('${dir.path}/1').copy('${dir.path}/0');
    await expectLater(
      r.sync('A', post),
      throwsA(isA<SecretBoxAuthenticationError>()),
    );
    expect(r.pending, 1);
    expect(log, isEmpty);
  });

  test('单场上传拒绝不会堵住后续会议，重试只发送被拒绝的一场', () async {
    for (var i = 0; i < 2; i++) {
      await r.start('A');
      mic.feed(160);
      await r.stop();
    }
    String? blocked;
    await expectLater(
      r.sync('A', (path, body) async {
        blocked ??= body['id'];
        if (body['id'] == blocked) throw StateError('未确认');
        return post(path, body);
      }),
      throwsStateError,
    );
    expect(r.pending, 1);
    expect(log.map((e) => e['path']), ['/chunk', '/finish']);
    log.clear();
    await r.sync('A', post);
    expect(log.map((e) => e['id']), [blocked, blocked]);
    expect(r.pending, 0);
  });

  test('麦克风停止报错仍会保存最后不足一秒的 PCM', () async {
    await r.start('A');
    mic.feed(16000);
    mic.failStop = true;
    await r.stop();
    expect(r.active, isFalse);
    await r.sync('A', post);
    expect(log.map((e) => e['path']), ['/chunk', '/finish']);
    expect(base64Decode(log.first['wav']).length, 16044);
  });

  test('打点成功后立即进程中断，恢复时标记不超出已提交音频', () async {
    await r.start('A');
    mic.feed(48000);
    await r.mark();
    final restarted = reopen();
    await expectLater(
      restarted.sync('A', (path, body) async {
        if (path == '/finish') throw TimeoutException('测试不清理原始文件');
        await post(path, body);
      }),
      throwsA(isA<TimeoutException>()),
    );
    expect(
      log.fold<int>(0, (n, b) => n + base64Decode(b['wav']).length - 44),
      48000,
    );
    restarted.dispose();
  });

  test('单场元数据损坏不阻止加载、续传其他录音或开始新录音', () async {
    await r.start('A');
    mic.feed(32000);
    await r.stop();
    final broken = await tmp.list().firstWhere((f) => f is Directory);
    final meta = File('${broken.path}/meta');
    await meta.writeAsBytes([1, 2, 3], flush: true);
    await r.start('A');
    mic.feed(640);
    await r.stop();
    final rec = reopen();
    await rec.init();
    await rec.sync('A', post);
    expect(log.map((e) => e['path']), ['/chunk', '/finish']);
    expect(await meta.readAsBytes(), [1, 2, 3]);
    await rec.start('A');
    expect(rec.active, isTrue);
    await rec.stop();
    rec.dispose();
  });

  test('转交只覆盖确认时的录音，等待网络期间新增的离线录音继续冻结', () async {
    await r.start('A');
    mic.feed(320);
    await r.stop();
    await r.start(null);
    mic.feed(640);
    await r.stop();
    final sent = Completer<void>(), release = Completer<void>();
    final old = r.sync('A', (path, body) async {
      if (path == '/chunk') {
        sent.complete();
        await release.future;
      }
      await post(path, body);
    });
    await sent.future;
    final transfer = r.sync('A', post, confirm: true);
    await r.start(null);
    mic.feed(960);
    await r.stop();
    release.complete();
    await Future.wait([old, transfer]);
    expect(log.where((e) => e['path'] == '/finish'), hasLength(2));
    expect(r.pending, 1);
    expect(r.needsConsent, true);
  });

  test('失联的上传在解绑后立即释放调用方，迟到的确认不能删除另一绑定的文件', () async {
    await r.start('A');
    mic.feed(320);
    await r.stop();
    final sent = Completer<void>(), release = Completer<void>();
    final old = r.sync('A', (path, body) async {
      if (path == '/finish') {
        sent.complete();
        await release.future;
      }
    });
    await sent.future;
    r.unbind();
    try {
      await old.timeout(const Duration(milliseconds: 300));
      expect(r.pending, 1);
      await r.sync('B', post);
      expect(log, isEmpty);
    } finally {
      release.complete();
      await old;
    }
    expect(r.pending, 1);
  });

  test('暂停后迟到的音频不计入录音，系统恢复后可以继续采集', () async {
    await r.start('A');
    mic.feed(32000);
    await r.pause();
    mic.feed(32000, 55);
    expect(r.seconds, 1);
    mic.state.add(RecordState.record);
    expect(r.paused, false);
    mic.feed(32000, 44);
    await r.stop();
    await r.sync('A', post);
    expect(log.last['count'], 2);
    expect(base64Decode(log[1]['wav'])[44], 44);
  });

  test('离线首片和重启后重传始终使用实际开始时间；后续片、结束请求不携带', () async {
    final before = DateTime.now().millisecondsSinceEpoch;
    await r.start('A');
    final after = DateTime.now().millisecondsSinceEpoch;
    mic.feed(64000);
    await r.stop();
    await expectLater(
      r.sync('A', (path, body) async {
        await post(path, body);
        throw TimeoutException('首片失联');
      }),
      throwsA(isA<TimeoutException>()),
    );
    final startedAt = log.single['startedAt'];
    expect(startedAt, inInclusiveRange(before, after));
    final restored = reopen();
    await restored.sync('A', post);
    expect(log[1]['startedAt'], startedAt);
    expect(log.map((e) => e['seq']), [0, 0, 1, null]);
    expect(log.skip(2).any((e) => e.containsKey('startedAt')), false);
    restored.dispose();
  });

  test('兼容没有 startedAt 的旧队列，恢复未改名的完整尾片，校准越界旧标记', () async {
    await r.start('A');
    mic.feed(48000);
    await r.stop();
    final dir = await tmp.list().firstWhere((e) => e is Directory);
    final id = dir.path.split('/').last;
    final meta = File('${dir.path}/meta');
    final cipher = AesGcm.with256bits();
    final aad = utf8.encode('$id/meta');
    final old =
        jsonDecode(
              utf8.decode(
                await cipher.decrypt(
                  SecretBox.fromConcatenation(
                    await meta.readAsBytes(),
                    nonceLength: 12,
                    macLength: 16,
                  ),
                  secretKey: key,
                  aad: aad,
                ),
              ),
            )
            as Map<String, dynamic>;
    old.remove('startedAt');
    old['closed'] = false;
    old['count'] = 1;
    old['marks'] = [100, 1600];
    await meta.writeAsBytes(
      (await cipher.encrypt(
        utf8.encode(jsonEncode(old)),
        secretKey: key,
        aad: aad,
      )).concatenation(),
    );
    await File('${dir.path}/1').rename('${dir.path}/1.tmp');
    final restored = reopen();
    await restored.sync('A', post);
    expect(log.map((e) => e['seq']), [0, 1, null]);
    expect(log.any((e) => e.containsKey('startedAt')), false);
    expect(log.last['marks'], [100, 1500]);
    restored.dispose();
  });

  test('转交确认写盘失败后仍冻结，不允许下一轮无确认上传', () async {
    await r.start('A');
    mic.feed(16000);
    await r.stop();
    final dir = await tmp.list().firstWhere((e) => e is Directory);
    final collision = await Directory('${dir.path}/meta.tmp').create();
    await expectLater(
      r.sync('B', post, confirm: true),
      throwsA(isA<FileSystemException>()),
    );
    await collision.delete();
    await r.sync('B', post);
    expect(log, isEmpty);
    expect(r.needsConsent, true);
  });

  test('冷启动直接确认转交包含磁盘已有录音', () async {
    await r.start(null);
    mic.feed(16000);
    await r.stop();
    final restored = reopen();
    await restored.sync('B', post, confirm: true);
    expect(log.map((b) => b['path']), ['/chunk', '/finish']);
    expect(restored.pending, 0);
    restored.dispose();
  });

  test('进程被终止时临时片仅写入部分字节，仍可恢复此前完整片', () async {
    await r.start('A');
    mic.feed(32000);
    await r.pause();
    final snapshot = await Directory('${tmp.path}/snapshot').create();
    for (final f in await tmp.list(recursive: true).toList()) {
      if (f is! File) continue;
      final copy = File('${snapshot.path}${f.path.substring(tmp.path.length)}');
      await copy.parent.create(recursive: true);
      await f.copy(copy.path);
    }
    final dir = await snapshot.list().firstWhere((f) => f is Directory);
    await File('${dir.path}/1.tmp').writeAsBytes([1, 2, 3]);
    final restored = Recorder.testing(snapshot, key, TestMic());
    await restored.sync('A', post);
    expect(log.map((b) => b['seq']), [0, null]);
    expect(log.last['count'], 1);
    restored.dispose();
  });
}
