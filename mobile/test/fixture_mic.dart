import 'dart:async';
import 'dart:typed_data';
import 'package:flutter_test/flutter_test.dart';
import 'package:record/record.dart';

class TestMic implements AudioRecorder {
  bool failStart = false;
  final stream = StreamController<Uint8List>.broadcast(sync: true);
  final state = StreamController<RecordState>.broadcast(sync: true);
  @override
  Future<bool> hasPermission({bool request = true}) async => true;
  @override
  Future<Stream<Uint8List>> startStream(RecordConfig config) async {
    if (failStart) throw StateError("音频引擎启动失败");
    expect(config.encoder, AudioEncoder.pcm16bits);
    expect(config.numChannels, 1);
    expect(config.sampleRate, 16000);
    return stream.stream;
  }

  @override
  Stream<RecordState> onStateChanged() => state.stream;
  @override
  Future<void> pause() async => state.add(RecordState.pause);
  @override
  Future<void> resume() async => state.add(RecordState.record);
  bool failStop = false;
  @override
  Future<String?> stop() async {
    if (failStop) throw StateError('麦克风已断开');
    return null;
  }

  @override
  Future<void> dispose() async {}
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
  void feed(int bytes, [int value = 75]) =>
      stream.add(Uint8List(bytes)..fillRange(0, bytes, value));
}
