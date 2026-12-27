part of 'main.dart';

RowData blank(int k) {
  final now = DateTime.now().millisecondsSinceEpoch;
  return {
    'id': newId(),
    'title': '',
    ...switch (k) {
      1 => {
        'revision': 0,
        'createdAt': now,
        'updatedAt': now,
        'durationMs': 0,
        'audioChunks': 0,
        'segments': [],
        'speakerNames': {},
        'markers': [],
        'context': {
          'participants': [],
          'background': '',
          'notes': '',
          'glossary': [],
          'summaryStyle': 'standard',
        },
      },
      2 => {
        'source': 'local',
        'steps': '',
        'priority': 3,
        'severity': 3,
        'bugType': 'codeerror',
        'status': 'active',
      },
      3 => {
        'source': 'local',
        'notes': '',
        'priority': 'normal',
        'status': 'todo',
        'sortOrder': 0,
      },
      _ => {
        'revision': 0,
        'description': '',
        'attachments': [],
        'priority': 'normal',
      },
    },
  };
}

class Editor extends StatefulWidget {
  const Editor({
    super.key,
    required this.pc,
    required this.k,
    this.item,
    this.recording = false,
  });
  final bool recording;
  final Desktop pc;
  final int k;
  final RowData? item;
  @override
  State<Editor> createState() => _EditorState();
}

class _EditorState extends State<Editor> {
  late final RowData row = {...widget.item ?? blank(widget.k)};
  late final String? owner;
  late final String originalPeople;
  bool uncertain = false;
  bool busy = false;
  String error = '';
  final title = TextEditingController(),
      body = TextEditingController(),
      people = TextEditingController();
  int get k => widget.k;
  String get field => ['', 'notes', 'steps', 'notes', 'description'][k];
  bool get remote =>
      row['source'] == 'zentao' || (k == 2 && row['source'] != 'local');
  bool get locked => row['readOnly'] == true;
  @override
  void initState() {
    super.initState();
    owner = widget.pc.owner;
    title.text = row['title'] ?? '';
    final source = k == 1 ? (row['context'] ?? {}) : row;
    body.text = source[field] ?? '';
    originalPeople =
        (row['context']?['participants'] as List?)?.join('、') ?? '';
    people.text = originalPeople;
  }

  @override
  void dispose() {
    title.dispose();
    body.dispose();
    people.dispose();
    super.dispose();
  }

  bool get unavailable => busy || uncertain;
  bool get sameDesktop =>
      owner != null && widget.pc.connected && owner == widget.pc.owner;
  RowData get identity => {'id': row['id'], 'revision': row['revision']};

  // 既有记录仅回传编辑字段，保留桌面富文本、附件、转录及未展示的会议资料。
  RowData changes() {
    final old = widget.item;
    final result = <String, dynamic>{};
    if (old == null || title.text != old['title']) {
      result['title'] = title.text.trim();
    }
    if (k == 1) {
      final contextPatch = <String, dynamic>{
        if (body.text != (old?['context']?['notes'] ?? '')) 'notes': body.text,
        if (people.text != originalPeople)
          'participants': people.text
              .split(RegExp('[,，、]'))
              .map((x) => x.trim())
              .where((x) => x.isNotEmpty)
              .toList(),
      };
      if (contextPatch.isNotEmpty) result['context'] = contextPatch;
    } else if (body.text != (old?[field] ?? '')) {
      result[field] = body.text;
    }
    for (final key in [
      'priority',
      'severity',
      'status',
      'schedule',
      'speakerNames',
    ]) {
      if (row[key] != old?[key]) result[key] = row[key];
    }
    return result;
  }

  bool canWrite() {
    if (unavailable) return false;
    if (!sameDesktop) {
      setState(() => error = '电脑已离线或已切换，请返回刷新后操作');
      return false;
    }
    return true;
  }

  bool readyForAction() {
    if (!canWrite()) return false;
    if (changes().isNotEmpty) {
      setState(() => error = '请先保存编辑内容，再执行此操作');
      return false;
    }
    return true;
  }

  Future<void> write(String path, RowData request) async {
    if (!mounted || !canWrite()) return;
    setState(() {
      busy = true;
      error = '';
    });
    try {
      final result = await widget.pc.post(path, request);
      final expected = request['item']['id'];
      final localBug =
          request['kind'] == 'bug' && widget.item == null && !remote;
      final valid =
          result is Map &&
          (path == '/delete'
              ? result['ok'] == true
              : result['id'] == (localBug ? 'local-bug-$expected' : expected) &&
                    result['revision'] is int &&
                    result['revision'] > 0);
      if (!sameDesktop || !valid) throw const FormatException();
      if (mounted && ModalRoute.of(context)?.isCurrent == true) {
        Navigator.pop(context, true);
      }
    } catch (_) {
      if (mounted) {
        setState(() {
          busy = false;
          uncertain = remote;
          error = '未能确认提交结果，请返回刷新并核对，避免重复操作。';
        });
      }
    }
  }

  Future<void> commit(bool remove) async {
    if (!canWrite() || (remove ? !canDelete : locked)) return;
    if (!remove && title.text.trim().isEmpty) {
      setState(() => error = '请输入标题');
      return;
    }
    if ((remove || remote) &&
        !await confirm(
          context,
          remove ? '确认删除？' : '提交到禅道？',
          '${remove ? widget.item!["title"] : title.text} · ${remote ? "将同步远端" : "删除后无法恢复"}',
        )) {
      return;
    }
    if (!mounted) return;
    final item = remove
        ? identity
        : <String, dynamic>{
            if (widget.item == null) ...row else ...identity,
            ...changes(),
          };
    await write(remove ? '/delete' : '/save', {'kind': kinds[k], 'item': item});
  }

  bool get uploading => k == 1 && row['mobileUpload']?['finished'] == false;

  bool get canDelete =>
      widget.item != null &&
      !uploading &&
      (k == 2 && remote ? row['canDelete'] == true : !locked);

  Widget input(String name, TextEditingController c, {int lines = 1}) =>
      Padding(
        padding: const EdgeInsets.only(top: 14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              name,
              style: const TextStyle(
                color: CupertinoColors.secondaryLabel,
                fontSize: 14,
              ),
            ),
            const SizedBox(height: 6),
            CupertinoTextField(
              controller: c,
              readOnly: locked || unavailable,
              padding: const EdgeInsets.all(13),
              minLines: lines,
              maxLines: lines == 1 ? 1 : null,
              placeholder: name,
            ),
          ],
        ),
      );
  Widget choice(String key, Map<Object, String> options) => Padding(
    padding: const EdgeInsets.only(top: 16),
    child: CupertinoSlidingSegmentedControl<Object>(
      groupValue: options.containsKey(row[key]) ? row[key] : null,
      children: options.map((k, v) => MapEntry(k, Text(v))),
      onValueChanged: (v) {
        if (!locked && !unavailable && v != null) setState(() => row[key] = v);
      },
    ),
  );
  Future<void> submit(String label, RowData request) async {
    if (!readyForAction() ||
        !await confirm(context, label, title.text) ||
        !mounted) {
      return;
    }
    await write('/save', request);
  }

  Future<String?> pick(String label, Map<String, String> options) =>
      showCupertinoModalPopup<String>(
        context: context,
        builder: (c) => CupertinoActionSheet(
          title: Text(label),
          actions: [
            for (final entry in options.entries)
              CupertinoActionSheetAction(
                onPressed: () => Navigator.pop(c, entry.key),
                child: Text(entry.value),
              ),
          ],
          cancelButton: CupertinoActionSheetAction(
            onPressed: () => Navigator.pop(c),
            child: const Text('取消'),
          ),
        ),
      );
  Future<void> transition(String action, String label) async {
    if (!readyForAction()) return;
    final payload = <String, dynamic>{};
    if (action == 'assign' || action == 'activate') {
      setState(() => busy = true);
      try {
        final users =
            await widget.pc.post('/bug-assignees', {'id': row['id']}) as List;
        if (!mounted) return;
        if (!sameDesktop ||
            users.isEmpty ||
            ModalRoute.of(context)?.isCurrent != true) {
          throw StateError('人员不可用');
        }
        setState(() => busy = false);
        final account = await pick('指派给', {
          for (final u in users) u['account']: u['realname'] ?? u['account'],
        });
        if (account == null) return;
        payload['assignedTo'] = account;
      } catch (_) {
        if (mounted) setState(() => error = '无法读取可指派成员');
        return;
      } finally {
        if (mounted) setState(() => busy = false);
      }
    }
    if (action == 'resolve') {
      payload.addAll({'resolution': 'fixed', 'resolvedBuild': 'trunk'});
    }
    if (mounted) {
      await submit(label, {
        'kind': 'bug',
        'item': identity,
        'action': action,
        'payload': payload,
      });
    }
  }

  Future<void> schedule() async {
    final start = DateTime.tryParse(row['schedule']?['start'] ?? '');
    var candidate = start == null
        ? DateTime.now()
        : DateTime(start.year, start.month, start.day);
    final selected = await showCupertinoModalPopup<DateTime>(
      context: context,
      builder: (c) => CupertinoPopupSurface(
        child: SizedBox(
          height: 340,
          child: SafeArea(
            child: Column(
              children: [
                CupertinoButton(
                  onPressed: () {
                    Navigator.pop(c, candidate);
                  },
                  child: const Text('确定全天日期'),
                ),
                Expanded(
                  child: CupertinoDatePicker(
                    mode: CupertinoDatePickerMode.date,
                    initialDateTime: candidate,
                    onDateTimeChanged: (v) => candidate = v,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
    if (selected != null && mounted) {
      final d = DateTime.utc(selected.year, selected.month, selected.day);
      final existing = row['schedule'];
      final end = DateTime.tryParse(existing?['end'] ?? '');
      final days =
          existing?['kind'] == 'all_day' && start != null && end != null
          ? DateTime.utc(end.year, end.month, end.day)
                .difference(DateTime.utc(start.year, start.month, start.day))
                .inDays
          : 1;
      if (existing?['kind'] == 'all_day' && start == selected) return;
      setState(
        () => row['schedule'] = {
          'kind': 'all_day',
          'timezone': row['schedule']?['timezone'] ?? 'Asia/Shanghai',
          'start': d.toIso8601String().substring(0, 10),
          if (existing == null || end != null || remote)
            'end': d
                .add(Duration(days: days > 0 ? days : 1))
                .toIso8601String()
                .substring(0, 10),
        },
      );
    }
  }

  @override
  Widget build(BuildContext context) => CupertinoPageScaffold(
    navigationBar: CupertinoNavigationBar(
      middle: Text('${widget.item == null ? "新建" : ""}${labels[k]}'),
      trailing: locked
          ? null
          : CupertinoButton(
              padding: EdgeInsets.zero,
              onPressed: unavailable ? null : () => commit(false),
              child: const Text('保存'),
            ),
    ),
    child: SafeArea(
      child: ListView(
        padding: const EdgeInsets.all(18),
        children: [
          if (remote) const Text('禅道'),
          if (uploading) const Text('录音上传中，完成后可删除会议。'),
          if (busy) const CupertinoActivityIndicator(),
          if (error.isNotEmpty)
            Text(
              error,
              style: const TextStyle(color: CupertinoColors.systemRed),
            ),
          input('标题', title),
          if (k == 1 && !widget.recording && (row['durationMs'] ?? 0) > 0)
            Playback(widget.pc, row),
          if (k == 3 && !locked)
            CupertinoButton(
              onPressed: unavailable ? null : schedule,
              child: Text('全天排期 · ${row['schedule']?['start'] ?? '选择日期'}'),
            ),
          if (k == 4 &&
              widget.item != null &&
              !locked &&
              row['taskId'] == null &&
              row['convertedAt'] == null)
            CupertinoButton(
              onPressed: unavailable
                  ? null
                  : () => submit('按已保存内容转为本地任务？', {
                      'kind': 'task',
                      'item': {
                        ...blank(3),
                        'id': row['id'],
                        'title': widget.item!['title'],
                        'notes': widget.item!['description'],
                        'priority': widget.item!['priority'],
                        'requirementOrigin': {'revision': row['revision']},
                      },
                    }),
              child: const Text('转为我的任务'),
            ),
          if (k == 2 && remote && !locked)
            Wrap(
              children: [
                for (final entry in <String, String>{
                  if (row['status'] == 'active' && row['confirmed'] == false)
                    'confirm': '确认 BUG',
                  if (row['status'] != 'closed') 'assign': '指派',
                  if (row['status'] == 'active') 'resolve': '已修复 · trunk',
                  if (row['status'] == 'resolved') 'close': '关闭',
                  if (row['status'] != 'active') 'activate': '激活',
                }.entries)
                  CupertinoButton(
                    onPressed: unavailable
                        ? null
                        : () => transition(entry.key, entry.value),
                    child: Text(entry.value),
                  ),
              ],
            ),
          if (k == 1)
            for (final speaker in <String>{
              for (final seg in row['segments'] ?? [])
                if (seg['speaker'] is String) seg['speaker'],
            })
              CupertinoButton(
                onPressed: unavailable || locked
                    ? null
                    : () async {
                        final name = await pick('对应参会人', {
                          for (final person in people.text.split(
                            RegExp('[、,，]'),
                          ))
                            if (person.trim().isNotEmpty)
                              person.trim(): person.trim(),
                        });
                        if (name != null && mounted) {
                          setState(
                            () => row['speakerNames'] = {
                              ...row['speakerNames'] ?? {},
                              speaker: name,
                            },
                          );
                        }
                      },
                child: Text(
                  '$speaker · ${row['speakerNames']?[speaker] ?? "选择参会人"}',
                ),
              ),

          if (k == 1) input('参会人（用顿号分隔）', people),
          if (k == 3)
            choice('status', const {
              'todo': '待办',
              'doing': '进行中',
              'suspended': '暂停',
              'done': '完成',
            }),
          if (k >= 3)
            choice('priority', const {'low': '低', 'normal': '普通', 'high': '高'}),
          if (k == 2) ...[
            if (!remote && widget.item != null)
              choice('status', const {
                'active': '待解决',
                'resolved': '已解决',
                'closed': '已关闭',
              }),
            for (final key in ['priority', 'severity']) ...[
              const SizedBox(height: 12),
              Text(key == 'priority' ? '优先级' : '严重程度'),
              choice(key, const {1: '1', 2: '2', 3: '3', 4: '4'}),
            ],
          ],
          input(['', '会议笔记', '复现步骤', '任务备注', '需求描述'][k], body, lines: 5),
          if (row['analysis'] != null) ...[
            const SizedBox(height: 18),
            const Text('会议纪要'),
            Text(row['analysis']['summary'] ?? ''),
            for (final a in row['analysis']['actionItems'] ?? [])
              Text('• ${a["task"]}'),
          ],
          if (k == 1)
            for (final s in row['segments'] ?? [])
              Padding(
                padding: const EdgeInsets.only(top: 12),
                child: Text(
                  '${clock((s["startMs"] ?? 0) ~/ 1000)}  ${s["speaker"] ?? ""}\n${s["text"]}',
                ),
              ),
          if (canDelete)
            CupertinoButton(
              onPressed: unavailable ? null : () => commit(true),
              child: Text(
                '删除${labels[k]}',
                style: const TextStyle(color: CupertinoColors.systemRed),
              ),
            ),
        ],
      ),
    ),
  );
}
