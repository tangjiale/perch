import 'dart:async';
import 'package:flutter/foundation.dart';
import 'desktop.dart';

/// 仅保留当前配对期间的界面选择和未发送的草稿。消息始终从电脑取。
class AgentMemory {
  String? selected;
  final drafts = <String, String>{};
  final files = <String, RowData>{};
  final selections = <String, RowData>{};
  final modes = <String, String>{};
  final queues = <String, List<RowData>>{};
  final _sending = <String, String>{};
  void clear() {
    selected = null;
    drafts.clear();
    files.clear();
    selections.clear();
    modes.clear();
    queues.clear();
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
  RowData? liveProgress;
  bool get enhanced => detail?['mobileActions'] == true;
  RowData? get file => memory.files[selected];
  RowData? get selection => memory.selections[selected];
  RowData? get _selectionInput => selection == null
      ? null
      : {
          for (final key in ['connection', 'model', 'effort', 'fast'])
            if (selection!.containsKey(key)) key: selection![key],
        };
  String get mode => memory.modes[selected] ?? detail?['mode'] ?? 'direct';
  List<RowData> get queue => memory.queues[selected] ?? const [];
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
    liveProgress = null;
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
      liveProgress = null;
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

  // 提问可能先于用量到达，翻页也可能拆开问答。旧提问缺少 runId 时只匹配
  // 下一次提问前的首条回复，不能按时间猜测或跨轮借用缓存数据。
  void _linkUsage() {
    final byRun = <String, RowData>{};
    RowData? nextUsage;
    for (var i = messages.length - 1; i >= 0; i--) {
      final row = messages[i];
      final run = row['runId'] as String?;
      if (row['role'] == 'assistant') {
        nextUsage = row['usage'] as RowData?;
        if (run != null && run.isNotEmpty && nextUsage != null) {
          byRun[run] = nextUsage;
        }
      } else if (row['role'] == 'user') {
        final usage = run == null || run.isEmpty ? nextUsage : byRun[run];
        if (row['usage'] == null && usage != null) {
          messages[i] = {...row, 'usage': usage};
        }
        nextUsage = null;
      }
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
                  if (liveProgress != null)
                    'progressStamp': detail?['progressStamp'],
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
          if (detail?['runId'] != data['runId']) {
            liveProgress = null;
            live = '';
          }
          detail = data;
          if (data['liveProgress'] is RowData) {
            liveProgress = data['liveProgress'];
          }
          if (data['liveText'] is String) live = data['liveText'];
          // 用户提问也会带有本轮 runId，只有正式回复可以替换增量。
          if (!active ||
              (messages.lastOrNull?['role'] == 'assistant' &&
                  messages.lastOrNull?['runId'] == data['runId'])) {
            live = '';
            liveProgress = null;
          }
        }
        if (batch.isNotEmpty) _linkUsage();
      }
      error = '';
      if (!older && queue.isNotEmpty && !memory._sending.containsKey(id)) {
        // 停止、失败、等待批准或电脑抢先发言后，不把旧问题交给新一轮。
        final expected = detail?[active ? 'runId' : 'lastRunId'];
        final completed =
            enhanced &&
            detail?['runStatus'] == 'succeeded' &&
            detail?['status'] != 'awaiting_plan_approval';
        for (final item in queue) {
          if (item['after'] != expected || (!active && !completed)) {
            item['after'] = null;
          }
        }
        if (canSend && !_paused && queue.first['after'] != null) {
          unawaited(_send(queue.first, queued: true));
        }
      }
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

  void choose(RowData? model, String mode) {
    if (!canSend || !enhanced) return;
    if (model == null) {
      memory.selections.remove(selected);
    } else {
      memory.selections[selected!] = model;
    }
    memory.modes[selected!] = mode;
    notifyListeners();
  }

  void insertDraft(String text) {
    if (selected == null || writing) return;
    memory.drafts[selected!] = text;
    notifyListeners();
  }

  void editQueue(int index, {bool edit = false, bool up = false}) {
    if (writing ||
        memory._sending.containsKey(selected) ||
        index < 0 ||
        index >= queue.length) {
      return;
    }
    final item = queue.removeAt(index);
    if (up) {
      queue.insert(index > 0 ? index - 1 : 0, item);
    } else if (edit) {
      final draft = memory.drafts[selected] ?? '';
      memory.drafts[selected!] = [
        draft,
        item['content'],
      ].where((s) => s.isNotEmpty).join('\n');
    }
    notifyListeners();
  }

  void attach(RowData? value) {
    if (selected == null || writing || !enhanced) return;
    if (value == null) {
      memory.files.remove(selected);
    } else {
      memory.files[selected!] = value;
    }
    notifyListeners();
  }

  Future<void> send(String text, {bool fromComposer = true}) async {
    if ((text.trim().isEmpty && file == null) || writing || selected == null) {
      return;
    }
    final item = <String, dynamic>{
      'content': text.trim(),
      if (fromComposer && file != null) 'file': file,
      if (enhanced) 'mode': mode,
      if (enhanced && selection != null) 'selection': _selectionInput,
    };
    if (active && enhanced && !denied && error.isEmpty && pc.connected) {
      if (queue.length >= 10 || file != null || !fromComposer) return;
      (memory.queues[selected!] ??= []).add({
        ...item,
        'after': detail!['runId'],
      });
      memory.drafts.remove(selected);
      notifyListeners();
      return;
    }
    if (canSend) await _send(item);
  }

  Future<void> _send(RowData item, {bool queued = false}) async {
    final id = selected!;
    await _write('/agent/send', {
      ...item,
      'id': id,
      'revision': detail!['revision'],
      'requestId': newId(),
    }, queued: queued);
  }

  Future<void> action(
    String op,
    RowData snapshot, [
    RowData args = const {},
  ]) async {
    if (!enhanced ||
        snapshot['id'] != selected ||
        (op != 'cancel' && !canSend)) {
      return;
    }
    if (op == 'cancel') {
      for (final item in queue) {
        item['after'] = null;
      }
    }
    await _write('/agent/action', {
      'id': selected,
      'revision': snapshot['revision'],
      'action': op,
      if (op == 'cancel') 'runId': snapshot['runId'],
      ...args,
    });
  }

  Future<void> approve(
    RowData message, {
    required bool execute,
    required bool approved,
  }) async {
    if (!enhanced || !canSend || messages.lastOrNull?['id'] != message['id']) {
      return;
    }
    final id = selected;
    final confirmed = approved
        ? detail
        : await _write('/agent/action', {
            'id': id,
            'revision': detail!['revision'],
            'action': 'approve',
            'messageId': message['id'],
          });
    if (!execute ||
        _disposed ||
        _paused ||
        !canSend ||
        confirmed == null ||
        selected != id ||
        detail?['revision'] != confirmed['revision']) {
      return;
    }
    await _send({
      'executePlan': true,
      'planVersion': confirmed['planVersion'],
      'mode': 'plan_and_implement',
      if (selection != null) 'selection': _selectionInput,
      'content': '请严格按照上述已批准方案开始实现，并在完成后给出验证结果。',
    });
  }

  Future<RowData?> _write(
    String path,
    RowData body, {
    bool queued = false,
  }) async {
    if (writing || _disposed || denied || !pc.connected) return null;
    _timer?.cancel();
    _epoch++;
    // 离开底栏再回来时旧页面可能还在等回执，不能让同一草稿再次提交。
    final id = body['id'] as String?;
    if (id != null && path == '/agent/send') {
      memory._sending[id] = body['requestId'];
    }
    writing = true;
    writeNotice = '';
    notifyListeners();
    try {
      final result = await pc.post(path, body) as RowData;
      if (id == null) {
        if (!_disposed) _reset(result['id'] as String);
      } else if (path == '/agent/action') {
        if (result['ok'] != true) throw const FormatException();
        if (body['action'] == 'archive') {
          memory.drafts.remove(id);
          memory.files.remove(id);
          memory.queues.remove(id);
          memory.selections.remove(id);
          memory.modes.remove(id);
        }
      } else if (memory._sending[id] == body['requestId']) {
        if (result['runId'] is! String) throw const FormatException();
        if (body['file'] != null && identical(memory.files[id], body['file'])) {
          memory.files.remove(id);
        }
        if (!queued &&
            body['executePlan'] != true &&
            memory.drafts[id]?.trim() == body['content']) {
          memory.drafts.remove(id);
        }
        final pending = memory.queues[id];
        if (queued && pending != null && pending.isNotEmpty) {
          pending.removeAt(0);
          for (final item in pending) {
            if (item['after'] == body['after']) item['after'] = result['runId'];
          }
        }
        memory.modes.remove(id);
        memory.selections.remove(id);
        if (!_disposed) detail?['runId'] = result['runId'];
      }
      return result;
    } catch (e) {
      // 写入结果未知时只读取电脑状态，不自动重发。
      if (queued && id != null && memory._sending[id] == body['requestId']) {
        for (final item in memory.queues[id] ?? const <RowData>[]) {
          item['after'] = null;
        }
      }
      if (_disposed) return null;
      if (e is AgentRequestError && e.status == 403) {
        _fail(e);
      } else {
        writeNotice = e is AgentRequestError && e.status == 422
            ? '电脑上没有可用的 Agent，请检查电脑端的连接。'
            : '操作未确认，请先核对电脑上的会话。';
        if (!pc.connected) _fail(e);
      }
      return null;
    } finally {
      if (path == '/agent/send' &&
          id != null &&
          memory._sending[id] == body['requestId']) {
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
