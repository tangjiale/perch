import 'dart:collection';
import 'package:flutter/foundation.dart';

class CaptionRevealStep {
  const CaptionRevealStep({
    required this.text,
    required this.budget,
    required this.done,
  });
  final String text;
  final double budget;
  final bool done;
}

/// 与电脑端一致的会议实时字幕自适应打字机步进函数（按 Unicode runes 安全切分）。
CaptionRevealStep stepCaptionReveal(
  String current,
  String target,
  double elapsedMs,
  double budget,
) {
  if (target.isEmpty) {
    return const CaptionRevealStep(text: '', budget: 0, done: true);
  }
  if (current == target) {
    return CaptionRevealStep(text: target, budget: 0, done: true);
  }
  final curRunes = current.runes.toList(growable: false);
  final tgtRunes = target.runes.toList(growable: false);
  final minLen = curRunes.length < tgtRunes.length
      ? curRunes.length
      : tgtRunes.length;
  var common = 0;
  while (common < minLen && curRunes[common] == tgtRunes[common]) {
    common++;
  }
  final baseLen = common < curRunes.length
      ? (curRunes.length < tgtRunes.length ? curRunes.length : tgtRunes.length)
      : curRunes.length;
  if (baseLen >= tgtRunes.length) {
    return CaptionRevealStep(text: target, budget: 0, done: true);
  }
  final backlog = tgtRunes.length - baseLen;
  final dt = elapsedMs.clamp(0.0, 120.0) / 1000.0;
  final charsPerSec = (backlog / 0.28) > 22.0 ? (backlog / 0.28) : 22.0;
  final nextBudget = budget + dt * charsPerSec;
  final step = nextBudget.floor();
  if (step <= 0) {
    final aligned = common < curRunes.length
        ? String.fromCharCodes(tgtRunes.sublist(0, baseLen))
        : current;
    return CaptionRevealStep(text: aligned, budget: nextBudget, done: false);
  }
  final nextLen = (baseLen + step) < tgtRunes.length
      ? (baseLen + step)
      : tgtRunes.length;
  final done = nextLen >= tgtRunes.length;
  return CaptionRevealStep(
    text: String.fromCharCodes(tgtRunes.sublist(0, nextLen)),
    budget: done ? 0 : nextBudget - step,
    done: done,
  );
}

class CaptionLine {
  const CaptionLine(
    this.startMs,
    this.text, {
    this.partial = false,
    this.speaker,
    this.speakerName,
    this.speakerCandidate,
    this.speakerStatus = 'unknown',
  });
  final int startMs;
  final String text;
  final bool partial;
  final String? speaker, speakerName, speakerCandidate;
  final String speakerStatus;

  CaptionLine named(String? name) => name == speakerName
      ? this
      : CaptionLine(
          startMs,
          text,
          partial: partial,
          speaker: speaker,
          speakerCandidate: speakerCandidate,
          speakerName: name,
          speakerStatus: speakerStatus,
        );

  factory CaptionLine.parse(dynamic raw, {bool partial = false}) {
    final ms = raw['startMs'], text = raw['text'];
    if (ms is! int || ms < 0 || text is! String || text.isEmpty) {
      throw const FormatException();
    }
    return CaptionLine(
      ms,
      text,
      partial: partial || raw['partial'] == true,
      speaker: raw['speaker'],
      speakerCandidate: raw['speakerCandidate'],
      speakerStatus: raw['speakerStatus'] ?? 'unknown',
    );
  }
}

/// 游标按电脑原始段落推进。换人可能把一段切成多行，因此单独记录手机稳定行数。
class LiveTranscript extends ChangeNotifier {
  final _lines = <CaptionLine>[];
  List<CaptionLine> get lines => UnmodifiableListView(_lines);
  String message = '等待音频';
  String _stream = '';
  int _after = 0, _stable = 0, _streamStart = 0;
  Map<String, String> _names = const {};
  // 重新加载模型后，电脑从 1 重新编号。为新会话分配独立编号，避免串用旧姓名。
  final _speakerIds = <String, String>{};
  int _lastSpeaker = 0;
  String? _speaker(String? id) {
    if (id == null) return null;
    return _speakerIds.putIfAbsent(id, () {
      final number = int.tryParse(id.replaceFirst('local-speaker:', ''));
      final next = _streamStart == 0 && number != null && number > 0
          ? number
          : _lastSpeaker + 1;
      if (next > _lastSpeaker) _lastSpeaker = next;
      return 'local-speaker:$next';
    });
  }

  Object? _request;
  bool _disposed = false;

  void reset() {
    if (_disposed) return;
    _request = null;
    _stream = '';
    _after = _stable = _streamStart = _lastSpeaker = 0;
    _speakerIds.clear();
    _names = const {};
    _lines.clear();
    message = '等待音频';
    notifyListeners();
  }

  void interrupt([String status = '等待电脑返回文字']) {
    if (_disposed) return;
    _request = null;
    message = status;
    notifyListeners();
  }

  Future<void> poll(
    String id,
    Future<dynamic> Function(Map<String, dynamic>) fetch,
  ) async {
    if (_request != null || _disposed) return;
    final token = _request = Object();
    try {
      final result = await fetch({
        'id': id,
        'stream': _stream,
        'after': _after,
        'speakers': true,
      });
      if (_request != token) return;
      if (result['id'] != id) throw const FormatException();
      switch (result['status']) {
        case 'notConfigured':
          message = '电脑未启用本机转录 · 仅录音';
        case 'unavailable':
          message = '请检查电脑语音模型 · 录音继续';
        case 'loading':
          // 重连时先保留前一段字幕，等电脑恢复识别再切换到新的时间窗口。
          message = '电脑正在加载语音模型';
        case 'listening':
          _merge(result);
          message = result['more'] == true ? '正在同步转录' : '实时转录中';
        default:
          throw const FormatException();
      }
    } catch (_) {
      if (_request == token) message = '实时转录暂不可用 · 录音继续';
    } finally {
      if (_request == token) {
        _request = null;
        notifyListeners();
      }
    }
  }

  void _merge(Map<String, dynamic> result) {
    final stream = result['stream'],
        from = result['from'],
        base = result['baseMs'];
    if (stream is! String ||
        stream.isEmpty ||
        from is! int ||
        base is! int ||
        base < 0 ||
        from != (stream == _stream ? _after : 0)) {
      throw const FormatException();
    }
    // 先完整校验再修改显示，坏响应不能抹掉已经收到的文字。
    final lines = (result['lines'] as List).map(CaptionLine.parse).toList();
    final partial = result['partial'] == null
        ? null
        : CaptionLine.parse(result['partial'], partial: true);
    final next = result['next'] ?? from + lines.length;
    final fixed = result['stableLines'] ?? lines.length;
    if (next is! int ||
        next < from ||
        fixed is! int ||
        fixed < 0 ||
        fixed > lines.length) {
      throw const FormatException();
    }
    final rawNames = Map<String, String>.from(
      result['speakerNames'] ?? const {},
    );
    if (stream != _stream) {
      while (_lines.isNotEmpty &&
          (_lines.last.partial || _lines.last.startMs >= base)) {
        _lines.removeLast();
      }
      _streamStart = _stable = _lines.length;
      _speakerIds.clear();
      _names = const {};
      _stream = stream;
    }
    _lines.length = _stable;
    final names = {
      for (final entry in rawNames.entries) _speaker(entry.key)!: entry.value,
    };
    if (!mapEquals(names, _names)) {
      for (var i = _streamStart; i < _stable; i++) {
        final line = _lines[i];
        _lines[i] = line.named(names[line.speaker ?? line.speakerCandidate]);
      }
      _names = names;
    }
    _after = next;
    _stable += fixed;
    for (final line in [...lines, ?partial]) {
      final speaker = _speaker(line.speaker);
      final candidate = _speaker(line.speakerCandidate);
      _lines.add(
        CaptionLine(
          line.startMs,
          line.text,
          partial: line.partial,
          speaker: speaker,
          speakerCandidate: candidate,
          speakerStatus: line.speakerStatus,
          speakerName: names[speaker ?? candidate],
        ),
      );
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _request = null;
    _lines.clear();
    super.dispose();
  }
}
