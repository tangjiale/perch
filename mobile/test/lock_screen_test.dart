import 'dart:async';
import 'dart:io';
import 'dart:ui' show AppLifecycleState;

import 'package:cryptography/cryptography.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/recorder.dart';

import 'fixture_mic.dart';

void main() {
  final binding = TestWidgetsFlutterBinding.ensureInitialized();
  final messenger = binding.defaultBinaryMessenger;
  const channel = MethodChannel('perch/recorder');
  late TestMic mic;
  late Recorder recorder;
  late Directory dir;
  late List<MethodCall> calls;

  Future<void> setup(TargetPlatform platform) async {
    dir = await Directory.systemTemp.createTemp('perch-lock-');
    calls = [];
    mic = TestMic();
    recorder = Recorder.testing(
      dir,
      await AesGcm.with256bits().newSecretKey(),
      mic,
      platform: platform,
    );
    addTearDown(() async {
      await recorder.stop();
      recorder.dispose();
      messenger.setMockMethodCallHandler(channel, null);
      await dir.delete(recursive: true);
    });
  }

  Future<void> control(String action, Object id) async {
    final reply = await messenger.handlePlatformMessage(
      channel.name,
      channel.codec.encodeMethodCall(MethodCall(action, id)),
      null,
    );
    channel.codec.decodeEnvelope(reply!);
  }

  for (final platform in [TargetPlatform.android, TargetPlatform.iOS]) {
    test('$platform 息屏期间持续写片，锁屏暂停、续录和结束只控制当前场次', () async {
      await setup(platform);
      final android = platform == TargetPlatform.android;
      messenger.setMockMethodCallHandler(channel, (call) async {
        calls.add(call);
        if (call.method == 'start') {
          // Android 前台服务先行，iOS 在麦克风就绪后显示实时活动。
          expect(mic.stream.hasListener, !android);
          return true;
        }
        if (call.method == 'finalizing') expect(mic.stream.hasListener, isTrue);
        if (call.method == 'stop') expect(mic.stream.hasListener, isFalse);
        return null;
      });
      await recorder.start('pc');
      expect(recorder.lockControls, isTrue);
      final id =
          calls.singleWhere((c) => c.method == 'start').arguments['id']
              as String;
      mic.feed(32000);
      expect(recorder.levels.value.last, greaterThan(0));
      binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
      mic.feed(32000);
      await control('pause', id);
      expect(recorder.paused, isTrue);
      expect(await File('${dir.path}/$id/1').exists(), isTrue);
      mic.feed(32000);
      expect(recorder.seconds, 2);
      await control('resume', id);
      mic.feed(16000);
      await control('mark', id);
      expect(recorder.markCount, 1);
      final markUpdate = calls.lastWhere((c) => c.method == 'update');
      expect(markUpdate.arguments['marks'], 1);
      await control('stop', 'stale-id');
      expect(recorder.active, isTrue);
      await control('stop', id);
      expect(recorder.active, isFalse);
      expect(recorder.pending, 1);
      expect(await File('${dir.path}/$id/2').exists(), isTrue);
      expect(
        calls.map((c) => c.method),
        containsAllInOrder([
          'start',
          'update',
          'update',
          'update',
          if (!android) 'finalizing',
          'stop',
        ]),
      );
      binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    });
  }
  test('iOS 拒绝权限不启动采集，授权后可重试原会议', () async {
    await setup(TargetPlatform.iOS);
    var granted = false;
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      return call.method == 'microphone' ? granted : true;
    });
    final meeting = {'id': 'original', 'title': '测试会议', 'revision': 1};
    await expectLater(
      recorder.start('pc', meeting: meeting),
      throwsA(
        isA<RecordingStartError>().having(
          (e) => e.issue,
          'issue',
          RecordingIssue.permission,
        ),
      ),
    );
    expect(calls.single.method, 'microphone');
    expect(recorder.active, isFalse);
    expect(recorder.pending, 0);
    expect(mic.stream.hasListener, isFalse);
    expect(await recorder.openRecordingSettings(), isTrue);
    granted = true;
    await recorder.start('pc', meeting: meeting);
    expect(recorder.meetingId, 'original');
    mic.feed(32000);
    expect(recorder.seconds, 1);
    expect(calls.map((c) => c.method), [
      'microphone',
      'settings',
      'microphone',
      'reset',
      'start',
    ]);
  });

  test('LiveContainer 授权后直接使用原生队列，不启动录音插件', () async {
    await setup(TargetPlatform.iOS);
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      if (call.method == 'microphone') return 'pcm';
      if (call.method == 'pcmStart') {
        await control('pcm', [call.arguments, Uint8List(32000)]);
      }
      return call.method != 'start';
    });
    await recorder.start('pc');
    expect(mic.stream.hasListener, isFalse);
    expect(recorder.seconds, 1);
    expect(recorder.lockControls, isFalse);
    await recorder.stop();
    expect(recorder.pending, 1);
    expect(
      calls.map((c) => c.method),
      containsAllInOrder(['microphone', 'pcmStart', 'pcmStop']),
    );
  });

  test('iOS 插件无法启动时原生首帧、暂停、恢复及结束沿用同一会议', () async {
    await setup(TargetPlatform.iOS);
    mic.failStart = true;
    late String id;
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      if (call.method == 'pcmStart') {
        id = call.arguments as String;
        await control('pcm', [id, Uint8List(32000)]);
      }
      return true;
    });
    await recorder.start(
      'pc',
      meeting: {'id': 'remote', 'revision': 1, 'title': '会议'},
    );
    expect(recorder.seconds, 1);
    expect(recorder.meetingId, 'remote');
    await control('pause', id);
    await control('pcm', [id, Uint8List(32000)]);
    await control('resume', id);
    await control('pcm', ['stale', Uint8List(32000)]);
    await control('pcm', [id, Uint8List(32000)]);
    await control('stop', id);
    expect(recorder.seconds, 2);
    expect(recorder.pending, 1);
    expect(
      calls.map((c) => c.method),
      containsAllInOrder([
        'pcmStart',
        'start',
        'pcmPause',
        'pcmResume',
        'pcmStop',
        'stop',
      ]),
    );
  });

  test('原生会话激活失败时只展示阶段和错误码并释放队列', () async {
    await setup(TargetPlatform.iOS);
    mic.failStart = true;
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      if (call.method == 'pcmStart') {
        throw PlatformException(
          code: 'activate',
          message: '不应展示',
          details: -50,
        );
      }
      return true;
    });
    await expectLater(
      recorder.start(null),
      throwsA(
        isA<RecordingStartError>().having(
          (e) => e.detail,
          'detail',
          '无法激活音频会话（iOS -50）',
        ),
      ),
    );
    expect(recorder.active, isFalse);
    expect(recorder.pending, 0);
    expect(calls.map((c) => c.method), contains('pcmStop'));
  });

  test('Android 服务未就绪不能开始采集，启动失败时关闭服务', () async {
    await setup(TargetPlatform.android);
    final ready = Completer<bool>();
    final requested = Completer<void>();
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      if (call.method == 'start') {
        requested.complete();
        return ready.future;
      }
      return null;
    });
    final result = expectLater(recorder.start(null), throwsStateError);
    await requested.future;
    expect(mic.stream.hasListener, isFalse);
    ready.completeError(PlatformException(code: 'foreground'));
    await result;
    expect(recorder.active, isFalse);
    expect(calls.last.method, 'stop');
  });

  test('禁用通知不影响实际录音，Android 按已采集时长续期', () async {
    await setup(TargetPlatform.android);
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      return false;
    });
    await recorder.start(null);
    expect(recorder.lockControls, isFalse);
    mic.feed(32000 * 120);
    await recorder.stop();
    expect(recorder.seconds, 120);
    expect(calls.where((c) => c.method == 'heartbeat'), hasLength(1));
    expect(calls.last.method, 'stop');
  });

  test('实时活动不可用时 iOS 仍可离线采集并保留尾片', () async {
    await setup(TargetPlatform.iOS);
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      if (call.method == 'start') throw PlatformException(code: 'unavailable');
      return null;
    });
    await recorder.start(null);
    expect(recorder.lockControls, isFalse);
    mic.feed(17000);
    await recorder.stop();
    expect(recorder.pending, 1);
    expect(
      calls.map((c) => c.method),
      containsAllInOrder(['start', 'finalizing', 'stop']),
    );
  });
}
