import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data' show BytesBuilder;

import 'package:cryptography/cryptography.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:path_provider/path_provider.dart';
import 'package:record/record.dart';
import 'live_transcript.dart';

typedef RecorderPost =
    Future<dynamic> Function(String path, Map<String, dynamic> body);

// 网络等待不占用录音控制或磁盘队列。单个操作失败不会毒化后续操作。
class _Serial {
  Future<void> tail = Future.value();
  Future<T> run<T>(Future<T> Function() work) {
    final result = tail.then((_) => work());
    tail = result.then<void>((_) {}, onError: (Object _) {});
    return result;
  }
}

final _random = Random.secure();
String _id() {
  final bytes = List.generate(16, (_) => _random.nextInt(256));
  bytes[6] = (bytes[6] & 15) | 64;
  bytes[8] = (bytes[8] & 63) | 128;
  final h = bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
  return '${h.substring(0, 8)}-${h.substring(8, 12)}-${h.substring(12, 16)}-${h.substring(16, 20)}-${h.substring(20)}';
}

class _Session {
  _Session(this.id, this.owner, this.generation);
  final String id;
  String? owner;
  int? startedAt;
  String generation;
  Map<String, dynamic>? meeting;
  String? meetingOwner;
  bool get linked => meeting?['id'] != null && meetingOwner == owner;
  String get remoteId => linked ? meeting!['id'] as String : id;
  int count = 0, next = 0;
  bool uploadFailed = false;
  final marks = <int>[];
  bool closed = false;
  Map<String, dynamic> get data => {
    'owner': owner,
    if (startedAt != null) 'startedAt': startedAt,
    'generation': generation,
    if (meeting != null) 'hasMeeting': true,
    if (meetingOwner != null) 'meetingOwner': meetingOwner,
    'count': count,
    'next': next,
    'marks': marks,
    'closed': closed,
  };
}

enum RecordingIssue {
  permission('麦克风权限未开启', '请在系统设置中允许栖点使用麦克风，返回后点「重新开始」。'),
  storage('无法保存录音', '请检查手机剩余空间和安全存储是否可用。请勿卸载应用，以免丢失待传录音。'),
  service('后台录音服务未启动', '请保持应用在前台，检查麦克风和后台运行权限后重试。'),
  capture('麦克风未启动', '请检查音频输入设备后重试。');

  const RecordingIssue(this.title, this.hint);
  final String title, hint;
}

class RecordingStartError extends StateError {
  RecordingStartError(this.issue, [this.detail]) : super(issue.title);
  final String? detail;
  final RecordingIssue issue;
}

class Recorder extends ChangeNotifier {
  Recorder()
    : _platform = Platform.isAndroid
          ? TargetPlatform.android
          : Platform.isIOS
          ? TargetPlatform.iOS
          : null;
  final TargetPlatform? _platform;
  bool get _android => _platform == TargetPlatform.android;
  bool get _ios => _platform == TargetPlatform.iOS;
  bool? _lockControls;
  bool? get lockControls => _lockControls;

  @visibleForTesting
  Recorder.testing(
    Directory directory,
    SecretKey key,
    AudioRecorder mic, {
    TargetPlatform? platform,
  }) : _platform = platform {
    _root = directory;
    _key = key;
    _mic = mic;
  }

  static const _channel = MethodChannel('perch/recorder');
  static const _storage = FlutterSecureStorage(
    iOptions: IOSOptions(
      accessibility: KeychainAccessibility.first_unlock_this_device,
    ),
  );
  static const _keyName = 'perch.recorder.v1';
  final _cipher = AesGcm.with256bits();
  final _control = _Serial(), _disk = _Serial();
  final _sessions = <_Session>[];
  Directory? _root;
  SecretKey? _key;
  AudioRecorder? _mic;
  bool _nativeInput = false;
  StreamSubscription<Uint8List>? _audio;
  StreamSubscription<RecordState>? _states;
  Future<void>? _startup, _upload;
  Completer<void>? _cancelUpload;
  int _damaged = 0;
  _Session? _current;
  final live = LiveTranscript();
  String get meetingTitle => _current?.meeting?['title'] ?? '手机会议';
  String? get meetingId => _current?.remoteId;
  String _legacyGeneration = '';
  String? _pairingId;
  String get _generation => _pairingId ?? _legacyGeneration;
  String? _target;
  int _epoch = 0, _bytes = 0;
  bool _disposed = false, _stopping = false, _failed = false;
  final _buffer = BytesBuilder(copy: false);
  bool get active => _current != null;
  int get markCount => _current?.marks.length ?? 0;

  // UI 只读近期音量，不保存额外的录音内容，不触发工作台整页重建。
  final _levels = ValueNotifier<List<double>>(const []);
  ValueListenable<List<double>> get levels => _levels;
  int _peak = 0;
  void _measure(Uint8List data) {
    if (_disposed || data.length < 2) return;
    final samples = ByteData.sublistView(data);
    for (int i = _bytes.isEven ? 0 : 1; i + 1 < data.length; i += 16) {
      _peak = max(_peak, samples.getInt16(i, Endian.little).abs());
    }
    // PCM 16 kHz 单声道，每 80 ms 最多发布一次。
    if ((_bytes + data.length) ~/ 2560 == _bytes ~/ 2560) return;
    final old = _levels.value;
    _levels.value = [...old.skip(max(0, old.length - 47)), sqrt(_peak / 32768)];
    _peak = 0;
  }

  bool paused = false;
  int get seconds => _bytes ~/ 32000;
  String status = '准备录音';
  int get pending => _sessions.length + _damaged;
  bool get needsConsent => _sessions.any(
    (s) =>
        s.owner == null ||
        s.generation != _generation ||
        (_target != null && s.owner != _target),
  );

  void _notify() {
    if (!_disposed) notifyListeners();
  }

  File _file(String name) => File('${_root!.path}/$name');
  Future<void> _save(String name, List<int> bytes) async {
    final box = await _cipher.encrypt(
      bytes,
      secretKey: _key!,
      aad: utf8.encode(name),
    );
    final tmp = _file('$name.tmp');
    await tmp.writeAsBytes(box.concatenation(), flush: true);
    await tmp.rename(_file(name).path);
  }

  Future<List<int>> _read(String name) async {
    final box = SecretBox.fromConcatenation(
      await _file(name).readAsBytes(),
      nonceLength: 12,
      macLength: 16,
    );
    return _cipher.decrypt(box, secretKey: _key!, aad: utf8.encode(name));
  }

  Future<void> _saveMeta(_Session s) =>
      _save('${s.id}/meta', utf8.encode(jsonEncode(s.data)));

  Future<void> init() => _startup ??= _open().catchError((Object e) {
    _startup = null;
    status = '录音队列暂不可用，原文件已保留';
    _notify();
    throw StateError(status);
  });

  Future<void> _open() async {
    _root ??= Directory(
      '${(await getApplicationSupportDirectory()).path}/recordings-v1',
    );
    await _root!.create(recursive: true);
    if (_key == null) {
      var raw = await _storage.read(key: _keyName);
      if (raw == null) {
        if (!await _root!.list().isEmpty) throw StateError('录音密钥不可用');
        raw = base64Encode(await (await _cipher.newSecretKey()).extractBytes());
        await _storage.write(key: _keyName, value: raw);
        if (await _storage.read(key: _keyName) != raw) {
          throw StateError('录音密钥未保存');
        }
      }
      _key = SecretKey(base64Decode(raw));
    }
    if (_pairingId == null) {
      if (await _file('binding').exists()) {
        _legacyGeneration = utf8.decode(await _read('binding'));
      } else {
        _legacyGeneration = _id();
        await _save('binding', utf8.encode(_legacyGeneration));
      }
    }
    _sessions.clear();
    _damaged = 0;
    await for (final dir in _root!.list(followLinks: false)) {
      if (dir is! Directory) continue;
      final id = dir.path.split('/').last;
      if (RegExp(r'^[0-9a-f-]{36}\.done$').hasMatch(id)) {
        unawaited(_cleanConfirmed(dir));
        continue;
      }
      if (!RegExp(r'^[0-9a-f-]{36}$').hasMatch(id) ||
          !await _file('$id/meta').exists()) {
        continue;
      }
      try {
        final s = await _recover(id);
        if (s != null) _sessions.add(s);
      } on SecretBoxAuthenticationError {
        _damaged++;
      } on ArgumentError {
        _damaged++;
      } on FormatException {
        _damaged++;
      } on FileSystemException {
        _damaged++;
      }
    }
    if (_damaged > 0) status = '有 $_damaged 场录音无法恢复，原文件已保留';
    if (!_disposed && (_ios || _android)) {
      // 排队后再核对会话，避免上一场残留的锁屏按钮结束下一场。
      _channel.setMethodCallHandler((call) async {
        // 首帧到达时 start 仍持有控制队列，音频不能排在 start 后面。
        final current = _current;
        if (current == null) return;
        if (_nativeInput && call.method == 'pcm') {
          final args = call.arguments;
          if (args is List &&
              args.length == 2 &&
              args.first == current.id &&
              args.last is Uint8List &&
              !_stopping) {
            _receive(current, args.last as Uint8List);
          }
          return;
        }
        if (call.arguments != current.id) return;
        if (_nativeInput && call.method == 'pcmEnded') {
          _interrupt(current);
          return;
        }
        await _control.run(() async {
          if (_current != current) return;
          switch (call.method) {
            case 'pause':
              await _pause();
            case 'resume':
              await _resume();
            case 'mark':
              await _mark();
            case 'stop':
              await _end();
          }
        });
      });
      await _show('reset');
    }
    _notify();
  }

  Future<_Session?> _recover(String id) async {
    final m =
        jsonDecode(utf8.decode(await _read('$id/meta')))
            as Map<String, dynamic>;
    final s = _Session(id, m['owner'], m['generation'])
      ..meeting = m['hasMeeting'] == true
          ? jsonDecode(utf8.decode(await _read('$id/meeting')))
          : null
      ..meetingOwner = m['meetingOwner']
      ..startedAt = m['startedAt'] as int?
      ..next = m['next']
      ..count = m['count']
      ..marks.addAll(List<int>.from(m['marks']));
    // 进程退出时，最后一片可能已写完但还没有改名或更新元数据。
    if (m['closed'] != true) {
      while (await _file('$id/${s.count}').exists()) {
        s.count++;
      }
      final name = '$id/${s.count}';
      final tmp = _file('$name.tmp');
      if (await tmp.exists()) {
        // 临时文件可能只写入一部分。认证失败的尾片绝不能覆盖或阻断此前已确认的音频。
        try {
          final box = SecretBox.fromConcatenation(
            await tmp.readAsBytes(),
            nonceLength: 12,
            macLength: 16,
          );
          await _cipher.decrypt(box, secretKey: _key!, aad: utf8.encode(name));
          await tmp.rename(_file(name).path);
          s.count++;
        } on SecretBoxAuthenticationError {
          await tmp.rename(_file('$id.partial').path);
        } on ArgumentError {
          await tmp.rename(_file('$id.partial').path);
        }
      }
      if (s.count == 0) return null;
      // 旧版先存标记再存尾音。仅在恢复旧录音时校准超出实际录音的标记。
      if (s.startedAt == null && s.marks.isNotEmpty) {
        var duration = 0;
        for (var i = 0; i < s.count && duration < s.marks.last; i++) {
          duration += (await _read('$id/$i')).length ~/ 32;
        }
        for (var i = 0; i < s.marks.length; i++) {
          s.marks[i] = min(duration, s.marks[i]);
        }
      }
      status = '已恢复中断录音，等待补传';
    }
    s.closed = true;
    if (m['closed'] != true) await _saveMeta(s);
    return s.count > 0 ? s : null;
  }

  // 完成回执与目录改名已提交，清理大录音不阻塞下一场的落盘。
  Future<void> _cleanConfirmed(Directory dir) async {
    try {
      await dir.delete(recursive: true);
    } on FileSystemException {
      // 下次启动仅重试清理，不重新上传。
    }
  }

  Future<void> _show(String action) async {
    if (!_android && !_ios) return;
    final id = _current?.id;
    final control = action == 'start' || action == 'update';
    try {
      final result = await _channel
          .invokeMethod<Object?>(action, {
            'id': id,
            'seconds': seconds,
            'paused': paused,
            'marks': markCount,
          })
          .timeout(Duration(seconds: action == 'prepare' ? 60 : 4));
      if (control && result is bool && id == _current?.id) {
        _lockControls = result;
      }
    } on Exception {
      // Android 前台服务必须已启动，iOS 实时活动与后台采集相互独立。
      if (_android && (action == 'start' || action == 'prepare')) rethrow;
      if (control && id == _current?.id) _lockControls = false;
    }
  }

  Future<bool> openRecordingSettings() async {
    try {
      return await _channel.invokeMethod<bool>('settings') == true;
    } on Exception {
      return false;
    }
  }

  Future<({bool allowed, bool native})> _requestMicrophone() async {
    if (_ios) {
      // 直接向正在运行的宿主请求音频权限。旧原生桥仍可由录音插件处理。
      try {
        final mode = await _channel
            .invokeMethod<Object>('microphone')
            .timeout(const Duration(seconds: 60));
        if (mode != null) {
          return (
            allowed: mode == true || mode == 'pcm',
            native: mode == 'pcm',
          );
        }
      } on MissingPluginException {
        // 使用插件的系统授权流程。
      }
    }
    return (
      allowed: await (_mic ??= AudioRecorder()).hasPermission(request: true),
      native: false,
    );
  }

  Future<void> start(String? owner, {Map<String, dynamic>? meeting}) {
    final epoch = _epoch;
    return _control.run(() async {
      if (active || _disposed) return;
      var phase = RecordingIssue.capture;
      try {
        final access = await _requestMicrophone();
        if (!access.allowed) {
          throw RecordingStartError(RecordingIssue.permission);
        }
        if (_disposed) return;
        phase = RecordingIssue.storage;
        await init();
        if (_disposed) return;
        final s =
            _Session(
                _id(),
                epoch == _epoch && owner != '' ? owner : null,
                _generation,
              )
              ..meetingOwner = owner
              ..meeting = meeting == null
                  ? null
                  : {
                      if (meeting['id'] != null) 'id': meeting['id'],
                      if (meeting['revision'] != null)
                        'revision': meeting['revision'],
                      'title': meeting['title'],
                      if (meeting['context'] != null)
                        'context': meeting['context'],
                    };
        await _disk.run(() async {
          await Directory('${_root!.path}/${s.id}').create();
          // 会议资料可能有长笔记，只加密写入一次，不跟随每秒的进度反复重写。
          if (s.meeting != null) {
            await _save('${s.id}/meeting', utf8.encode(jsonEncode(s.meeting)));
          }
          await _saveMeta(s);
          _sessions.add(s);
        });
        _current = s;
        live.reset();
        _bytes = 0;
        _peak = 0;
        if (!_disposed) _levels.value = const [];
        _buffer.clear();
        _failed = _stopping = paused = false;
        status = '录音中';
        _lockControls = null;
        if (_android) {
          phase = RecordingIssue.service;
          await _show('prepare');
          // 先确认系统已接管麦克风前台服务，用户此后可直接锁屏。
          await _show('start');
        }
        // 权限弹窗可能停留很久。只在开始实际采集时取时间，补传时不再重算。
        phase = RecordingIssue.storage;
        s.startedAt = DateTime.now().millisecondsSinceEpoch;
        await _disk.run(() => _saveMeta(s));
        phase = RecordingIssue.capture;
        if (access.native) {
          await _startNative(s);
        } else {
          await _startInput(_mic ??= AudioRecorder(), s);
        }
        if (_ios) await _show('start');
        _notify();
      } catch (error) {
        if (active) await _end();
        final failure = error is RecordingStartError
            ? error
            : RecordingStartError(phase);
        status = failure.issue.title;
        _notify();
        throw failure;
      }
    });
  }

  Future<void> _startInput(AudioRecorder mic, _Session s) async {
    try {
      final stream = await mic.startStream(
        const RecordConfig(
          encoder: AudioEncoder.pcm16bits,
          sampleRate: 16000,
          numChannels: 1,
          androidConfig: AndroidRecordConfig(manageBluetooth: false),
        ),
      );
      _audio = stream.listen(
        (data) => _receive(s, data),
        onError: (Object _) => _interrupt(s),
        onDone: () => _interrupt(s),
      );
      _states = mic.onStateChanged().listen((state) {
        if (_current != s || _stopping) return;
        if (state == RecordState.pause && !paused) {
          paused = true;
          _flush(s);
          status = '录音已暂停';
          unawaited(_show('update'));
          _notify();
        } else if (state == RecordState.record && paused) {
          paused = false;
          status = '录音中';
          unawaited(_show('update'));
          _notify();
        } else if (state == RecordState.stop) {
          _interrupt(s);
        }
      }, onError: (Object _) => _interrupt(s));
    } catch (_) {
      if (!_ios || _bytes != 0) rethrow;
      // 仅在系统授权成功且尚未产生音频时切换，避免双路采集。
      await _states?.cancel();
      await _audio?.cancel();
      _states = null;
      _audio = null;
      try {
        await mic.stop().timeout(const Duration(seconds: 3));
      } on PlatformException {
        // 插件未能创建音频引擎时也可能没有可停止的实例。
      }
      await _startNative(s);
    }
  }

  Future<void> _startNative(_Session s) async {
    _nativeInput = true;
    try {
      if (await _channel
              .invokeMethod<bool>('pcmStart', s.id)
              .timeout(const Duration(seconds: 7)) !=
          true) {
        throw RecordingStartError(RecordingIssue.capture, '原生音频输入未就绪');
      }
    } on TimeoutException {
      throw RecordingStartError(
        RecordingIssue.capture,
        '等待 iOS 音频输入超时，已取消本次录音',
      );
    } on PlatformException catch (error) {
      final stage = switch (error.code) {
        'category' => '配置录音模式失败',
        'activate' => '无法激活音频会话',
        'input' => '系统没有可用的麦克风',
        'queue' => '创建音频队列失败',
        'buffer' => '分配音频缓冲区失败',
        'timeout' => '未收到麦克风音频',
        'interrupted' => '录音被系统中断',
        _ => '原生录音启动失败',
      };
      final code = error.details;
      throw RecordingStartError(
        RecordingIssue.capture,
        code is int && code != 0 ? '$stage（iOS $code）' : stage,
      );
    }
  }

  Future<void> _inputControl(String action) async {
    if (await _channel
            .invokeMethod<bool>(action, _current!.id)
            .timeout(const Duration(seconds: 3)) !=
        true) {
      throw StateError('录音控制失败');
    }
  }

  void _interrupt(_Session s) {
    if (_stopping || _current != s) return;
    unawaited(
      _control.run(() async {
        if (_current == s) {
          await _end();
          status = _failed ? '存储失败，请检查剩余空间' : '录音中断，已保留完整分片';
          _notify();
        }
      }),
    );
  }

  void _receive(_Session s, Uint8List data) {
    if (_current != s || _failed || paused) return;
    _measure(data);
    final before = seconds;
    _bytes += data.length;
    var offset = 0;
    while (offset < data.length) {
      final end = min(data.length, offset + 32000 - _buffer.length);
      _buffer.add(Uint8List.sublistView(data, offset, end));
      offset = end;
      if (_buffer.length == 32000) _flush(s);
    }
    if (_android && !_stopping && before ~/ 120 != seconds ~/ 120) {
      unawaited(_show('heartbeat'));
    }
    if (before != seconds) _notify();
  }

  void _flush(_Session s) {
    if (_buffer.isEmpty) return;
    final pcm = _buffer.takeBytes();
    // 每毫秒 32 字节。只对暂停/结束的最后一个不完整毫秒补零。
    final aligned = Uint8List((pcm.length + 31) ~/ 32 * 32)..setAll(0, pcm);
    _bytes += aligned.length - pcm.length;
    unawaited(
      _disk
          .run(() async {
            if (_failed) return;
            await _save('${s.id}/${s.count}', aligned);
            s.count++;
            await _saveMeta(s);
          })
          .catchError((Object _) {
            _failed = true;
            _interrupt(s);
          }),
    );
  }

  Future<void> pause() => _control.run(_pause);
  Future<void> _pause() async {
    final s = _current;
    if (s == null || paused) return;
    await (_nativeInput ? _inputControl('pcmPause') : _mic!.pause());
    paused = true;
    _flush(s);
    await _disk.tail;
    status = '录音已暂停';
    await _show('update');
    _notify();
  }

  Future<void> resume() => _control.run(_resume);
  Future<void> _resume() async {
    if (!active || !paused) return;
    await (_nativeInput ? _inputControl('pcmResume') : _mic!.resume());
    paused = false;
    status = '录音中';
    await _show('update');
    _notify();
  }

  Future<void> mark() => _control.run(_mark);
  Future<void> _mark() async {
    final s = _current;
    if (s == null) return;
    final time = _bytes ~/ 32;
    if (s.marks.lastOrNull == time) return;
    if (s.marks.length >= 500) {
      status = '本场重点标记已达 500 条，录音继续';
      _notify();
      return;
    }
    // 先持久化标记所在的尾片，避免断电后标记时间超过桌面已收到的音频。
    _flush(s);
    await _disk.run(() async {
      if (_failed) throw StateError('录音片段未保存');
      s.marks.add(time);
      try {
        await _saveMeta(s);
      } catch (_) {
        s.marks.removeLast();
        rethrow;
      }
    });
    status = '已标记重点';
    unawaited(_show('update'));
    _notify();
  }

  Future<void> stop() => _control.run(_end);
  Future<void> _end() async {
    final s = _current;
    if (s == null) return;
    _stopping = true;
    live.interrupt();
    // 锁屏点结束时，在释放音频会话之前向系统申请完成尾片写入的时间。
    if (_ios) await _show('finalizing');
    // 麦克风异常不代表磁盘写入失败。无论原生停止是否成功，都要保存已收到的 PCM。
    var inputError = false;
    try {
      if (_nativeInput) {
        await _inputControl('pcmStop');
      } else {
        await _mic!.stop().timeout(const Duration(seconds: 5));
      }
    } catch (_) {
      inputError = true;
    }
    try {
      await Future.wait([
        if (_states != null) _states!.cancel(),
        if (_audio != null) _audio!.cancel(),
      ]).timeout(const Duration(seconds: 2));
    } catch (_) {
      inputError = true;
    }
    _nativeInput = false;
    _states = null;
    _audio = null;
    _flush(s);
    if (inputError) {
      final mic = _mic;
      _mic = null;
      if (mic != null) {
        unawaited(mic.dispose().catchError((Object _) {}));
      }
    }
    await _disk.run(() async {
      s.closed = true;
      if (s.count == 0) {
        _sessions.remove(s);
      } else {
        try {
          await _saveMeta(s);
        } catch (_) {
          _failed = true;
        }
      }
    });
    await _show('stop');
    _lockControls = null;
    _current = null;
    paused = false;
    status = _failed
        ? '录音未完整保存，请检查存储空间'
        : s.count == 0
        ? '未采集到音频'
        : inputError
        ? '麦克风异常，已保存收到的音频'
        : '已保存到本机';
    _notify();
  }

  void _invalidateUploads() {
    live.reset();
    _epoch++;
    _cancelUpload?.complete();
    _cancelUpload = null;
    _upload = null;
  }

  // 每次新授权产生独立标识，与电脑凭据一起持久化。即使同一台电脑重新
  // 配对，也不得自动接收旧录音。解绑本身不能依赖录音密钥或磁盘队列。
  void usePairing(String? pairingId) {
    if (_pairingId == pairingId) return;
    _invalidateUploads();
    _target = null;
    _pairingId = pairingId;
    _notify();
  }

  void unbind() => usePairing(_id());

  // 只读取当前绑定、当前会议已确认上传的音频。预览超时不阻塞下一次上传。
  Future<void> preview(String owner, RecorderPost post) async {
    final s = _current;
    if (s == null || _disposed || _stopping || s.closed || _target != owner) {
      return;
    }
    if (s.owner != owner || s.generation != _generation) {
      live.interrupt('仅在本机录音 · 请先确认转交');
      return;
    }
    if (s.uploadFailed) {
      live.interrupt('电脑未接收音频 · 录音保存在手机');
      return;
    }
    if (s.next == 0) return;
    await live.poll(s.remoteId, (body) => post('/live-transcript', body));
  }

  Future<void> sync(String owner, RecorderPost post, {bool confirm = false}) {
    if (owner.trim().isEmpty || _disposed) return Future.value();
    if (_target != owner) {
      if (_target != null) _invalidateUploads();
      _target = owner;
    } else if (!confirm && _upload != null) {
      return _upload!;
    }
    final epoch = _epoch;
    final previous = _upload;
    // 仅授权用户点击确认时已有的录音，排队期间新增的无归属会议仍冻结。
    final cancel = _cancelUpload ??= Completer<void>();
    final work = (() async {
      await init();
      if (epoch != _epoch || _disposed) return;
      final consent = confirm ? _sessions.toSet() : <_Session>{};
      if (previous != null) {
        try {
          await previous;
        } catch (_) {
          /* 上次未确认的片段保持原序号 */
        }
      }
      if (epoch != _epoch || _disposed) return;
      await _disk.tail;
      try {
        Object? firstError;
        StackTrace? firstStack;
        final current = _current;
        final queue = _sessions.toList();
        if (current != null && queue.remove(current)) queue.insert(0, current);
        for (final s in queue) {
          if (epoch != _epoch || !_sessions.contains(s)) return;
          try {
            await _sendSession(s, owner, post, epoch, consent.contains(s));
            if (epoch == _epoch) s.uploadFailed = false;
          } on SocketException {
            rethrow;
          } on TimeoutException {
            rethrow;
          } on HttpException {
            rethrow;
          } catch (e, stack) {
            if (epoch == _epoch) s.uploadFailed = true;
            // 单场密文损坏或桌面拒绝该场时，仍尝试发送其他会议。
            firstError ??= e;
            firstStack ??= stack;
          }
        }
        if (firstError != null) {
          Error.throwWithStackTrace(firstError, firstStack!);
        }
        if (!active &&
            epoch == _epoch &&
            pending == 0 &&
            !_failed &&
            status != '准备录音') {
          status = '已同步';
        }
      } catch (_) {
        if (!active && epoch == _epoch) status = '同步中断，等待补传';
        rethrow;
      } finally {
        _notify();
      }
    })();
    // 解绑立即释放轮询；旧请求即使稍后成功，也不能推进新绑定的进度。
    late final Future<void> result;
    result = Future.any<void>([work, cancel.future]).whenComplete(() {
      if (identical(result, _upload)) {
        _upload = null;
        _cancelUpload = null;
      }
    });
    _upload = result;
    return result;
  }

  Future<void> _sendSession(
    _Session s,
    String owner,
    RecorderPost post,
    int epoch,
    bool confirm,
  ) async {
    if (s.owner != owner || s.generation != _generation) {
      if (!confirm) return;
      await _disk.run(() async {
        if (epoch != _epoch) return;
        // 同意、归属与上传位置要同时生效。写盘失败时保持旧绑定冻结。
        final next = s.owner == owner ? s.next : 0;
        await _save(
          '${s.id}/meta',
          utf8.encode(
            jsonEncode({
              ...s.data,
              'owner': owner,
              'generation': _generation,
              'next': next,
            }),
          ),
        );
        s.owner = owner;
        s.generation = _generation;
        s.next = next;
      });
    }
    // 只发送本轮已持久化的快照，下一次调用继续追赶新增分片。
    final limit = s.count;
    while (s.next < limit && epoch == _epoch) {
      // 历史补传让出队列，防止上一场长会积压时本次会议一直收不到字幕。
      if (_current != null &&
          _current != s &&
          _current!.next < _current!.count) {
        return;
      }
      final seq = s.next;
      final pcm = await _read('${s.id}/$seq');
      if (epoch != _epoch) return;
      await post('/chunk', {
        'id': s.remoteId,
        if (s.linked) 'capture': s.id,
        if (seq == 0 && s.linked) 'meetingRevision': s.meeting!['revision'],
        if (seq == 0 && !s.linked && s.meeting != null) ...{
          'title': s.meeting!['title'],
          if (s.meeting!['context'] != null) 'context': s.meeting!['context'],
        },
        'seq': seq,
        if (seq == 0 && s.startedAt != null) 'startedAt': s.startedAt,
        'wav': base64Encode(_wav(pcm)),
      });
      await _disk.run(() async {
        if (epoch != _epoch) return;
        s.next = seq + 1;
        await _saveMeta(s);
      });
    }
    if (epoch != _epoch) return;
    if (!s.closed || s.count == 0 || s.next != s.count) return;
    await post('/finish', {
      'id': s.remoteId,
      if (s.linked) 'capture': s.id,
      'count': s.count,
      'marks': s.marks.toList(),
    });
    final confirmed = await _disk.run<Directory?>(() async {
      if (epoch != _epoch) return null;
      // 最终确认前保留所有密文，换到另一工作空间后可从第 0 片补齐。
      final dir = await Directory(
        '${_root!.path}/${s.id}',
      ).rename('${_root!.path}/${s.id}.done');
      _sessions.remove(s);
      return dir;
    });
    if (confirmed != null) await _cleanConfirmed(confirmed);
  }

  Uint8List _wav(List<int> pcm) {
    final bytes = Uint8List(44 + pcm.length)
      ..setAll(0, ascii.encode('RIFF'))
      ..setAll(8, ascii.encode('WAVEfmt '))
      ..setAll(36, ascii.encode('data'))
      ..setAll(44, pcm);
    ByteData.sublistView(bytes)
      ..setUint32(4, 36 + pcm.length, Endian.little)
      ..setUint32(16, 16, Endian.little)
      ..setUint16(20, 1, Endian.little)
      ..setUint16(22, 1, Endian.little)
      ..setUint32(24, 16000, Endian.little)
      ..setUint32(28, 32000, Endian.little)
      ..setUint16(32, 2, Endian.little)
      ..setUint16(34, 16, Endian.little)
      ..setUint32(40, pcm.length, Endian.little);
    return bytes;
  }

  @override
  void dispose() {
    _disposed = true;
    live.dispose();
    _levels.dispose();
    _invalidateUploads();
    if (_android || _ios) {
      _channel.setMethodCallHandler(null);
    }
    unawaited(stop().whenComplete(() => _mic?.dispose()));
    super.dispose();
  }
}
