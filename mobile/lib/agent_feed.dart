import 'dart:async';
import 'package:flutter/foundation.dart';
import 'desktop.dart';

/// 仅保留当前配对期间的界面选择和未发送的草稿。消息始终从电脑取。
class AgentMemory {
  String? selected;
  final drafts = <String, String>{};
  final _sending = <String, String>{};
  void clear() {
    selected = null;
    drafts.clear();
    _sending.clear();
  }
}

class AgentFeed extends ChangeNotifier {
  AgentFeed(this.pc, this.memory, this.onDisconnect);
  final Desktop pc;
  final AgentMemory memory;
  final VoidCallback onDisconnect;
  List<RowData> projects = [], conversations = [];
  final messages = <RowData>[];
  RowData? detail;
  String? get selected => memory.selected;
  String live = '', error = '', writeNotice = '';
  bool more = false,
      denied = false,
      loaded = false,
      writing = false,
      paging = false;
  bool get active => detail?['runId'] != null;
  bool get canSend =>
      detail != null &&
      !writing &&
      !memory._sending.containsKey(selected) &&
      !active &&
      !denied &&
      error.isEmpty &&
      pc.connected;
  bool _disposed = false, _paused = false;
  int _epoch = 0;
  Timer? _timer;
  DateTime? _lastIndex;

  void pause(bool value) {
    _paused = value;
    _timer?.cancel();
    if (!value && !_disposed) unawaited(refresh(index: true));
  }

  void _reset(String? id) {
    memory.selected = id;
    messages.clear();
    detail = null;
    live = writeNotice = '';
    more = paging = false;
  }

  void select(String id) {
    if (writing || selected == id) return;
    _reset(id);
    notifyListeners();
    unawaited(refresh());
  }

  bool _valid(int version) => !_disposed && version == _epoch;

  void _fail(Object failure) {
    if (!pc.connected) {
      messages.clear();
      projects = [];
      conversations = [];
      detail = null;
      live = '';
      if (pc.revoked) memory.clear();
      onDisconnect();
      return;
    }
    final code = failure is AgentRequestError ? failure.status : 0;
    if (code == 403) {
      denied = true;
      memory.clear();
      _reset(null);
      projects = [];
      conversations = [];
      error = '在电脑「移动端连接」的已配对手机中，为这台手机开启 Agent。';
    } else {
      error = code == 409 && !loaded
          ? '请将电脑端更新到支持 Agent 的版本。'
          : '暂时无法同步会话，请稍后重试。';
    }
  }

  // 只轮询当前会话的新消息。切换会话、提交和离开页面都会使迟到的响应失效。
  Future<void> refresh({bool index = false, bool older = false}) async {
    if (_disposed || _paused || writing) return;
    _timer?.cancel();
    final version = ++_epoch;
    paging = older;
    if (older) notifyListeners();
    try {
      if (index ||
          !loaded ||
          denied ||
          _lastIndex == null ||
          DateTime.now().difference(_lastIndex!).inSeconds >= 5) {
        final result = await pc.post('/agent/index', {}) as RowData;
        if (!_valid(version)) return;
        projects = List<RowData>.from(result['projects']);
        conversations = List<RowData>.from(result['conversations']);
        _lastIndex = DateTime.now();
        loaded = true;
        denied = false;
        if ((selected != null || conversations.isNotEmpty) &&
            !conversations.any((c) => c['id'] == selected)) {
          _reset(conversations.firstOrNull?['id']);
        }
      }
      final id = selected;
      if (id != null) {
        final data =
            await pc.post('/agent/chat', {
                  'id': id,
                  if (messages.isNotEmpty) ...{
                    if (older)
                      'before': messages.first['seq']
                    else
                      'after': messages.last['seq'],
                  },
                  if (detail != null) 'stamp': detail!['stamp'],
                })
                as RowData;
        if (!_valid(version)) return;
        if (data['id'] != id) throw const FormatException();
        final batch = List<RowData>.from(data['messages']);
        if (older) {
          messages.insertAll(0, batch);
          more = data['more'] == true;
        } else {
          // 久离后台时可能跨过一整页，回到最新页，之前的记录可向上翻取。
          if (messages.isEmpty || data['more'] == true) {
            messages.clear();
            more = data['more'] == true;
          }
          messages.addAll(batch);
          detail = data;
          if (data['liveText'] is String) live = data['liveText'];
          if (!active || messages.lastOrNull?['runId'] == data['runId']) {
            live = '';
          }
        }
      }
      error = '';
    } catch (e) {
      if (!_valid(version)) return;
      _lastIndex = null;
      _fail(e);
    } finally {
      if (_valid(version)) {
        paging = false;
        notifyListeners();
        if (!_paused && pc.connected) {
          _timer = Timer(
            Duration(
              milliseconds: denied
                  ? 5000
                  : active
                  ? 650
                  : 1800,
            ),
            refresh,
          );
        }
      }
    }
  }

  Future<void> create(String project, String title) async {
    await _write('/agent/create', {'projectId': project, 'title': title});
  }

  Future<void> send(String text) async {
    if (!canSend || text.trim().isEmpty) return;
    await _write('/agent/send', {
      'id': selected,
      'revision': detail!['revision'],
      'content': text.trim(),
      'requestId': newId(),
    });
  }

  Future<void> _write(String path, RowData body) async {
    if (writing || _disposed || denied) return;
    _timer?.cancel();
    _epoch++;
    // 离开底栏再回来时旧页面可能还在等回执，不能让同一草稿再次提交。
    final id = body['id'] as String?;
    if (id != null) memory._sending[id] = body['requestId'];
    writing = true;
    writeNotice = '';
    notifyListeners();
    try {
      final result = await pc.post(path, body) as RowData;
      if (id == null) {
        if (!_disposed) _reset(result['id'] as String);
      } else if (memory._sending[id] == body['requestId']) {
        if (result['runId'] is! String) throw const FormatException();
        if (memory.drafts[id]?.trim() == body['content']) {
          memory.drafts.remove(id);
        }
        if (!_disposed) detail?['runId'] = result['runId'];
      }
    } catch (e) {
      if (_disposed) return;
      // 写入结果未知时只读取电脑状态，不自动重发。
      if (e is AgentRequestError && e.status == 403) {
        _fail(e);
      } else {
        writeNotice = e is AgentRequestError && e.status == 422
            ? '电脑上没有可用的 Agent，请检查电脑端的连接。'
            : '操作未确认，请先核对电脑上的会话。';
        if (!pc.connected) _fail(e);
      }
    } finally {
      if (id != null && memory._sending[id] == body['requestId']) {
        memory._sending.remove(id);
      }
      if (!_disposed) {
        writing = false;
        notifyListeners();
        if (pc.connected) await refresh(index: true);
      }
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _timer?.cancel();
    super.dispose();
  }
}
