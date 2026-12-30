part of 'main.dart';

Widget _detailGroup(BuildContext context, List<Widget> rows) => PerchPanel(
  child: Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      for (var i = 0; i < rows.length; i++) ...[
        if (i > 0)
          Container(
            margin: const EdgeInsets.only(left: 52),
            height: 1 / MediaQuery.devicePixelRatioOf(context),
            color: PerchInk.rule.resolveFrom(context),
          ),
        rows[i],
      ],
    ],
  ),
);

Widget _detailLabel(
  BuildContext context,
  String label,
  IconData icon,
  CupertinoDynamicColor tone,
) => Row(
  children: [
    ColorGlyph(icon, tone, size: 28),
    const SizedBox(width: 10),
    Expanded(
      child: Text(
        label,
        style: TextStyle(
          color: PerchInk.ink.resolveFrom(context),
          fontSize: 15,
          fontWeight: FontWeight.w600,
        ),
      ),
    ),
  ],
);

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
        'sortOrder': now,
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
    this.requirement,
    this.recording = false,
    this.onStartMeeting,
    this.onAgentDraft,
  }) : assert(requirement == null || (k == 3 && item == null));
  final void Function(String id, String draft)? onAgentDraft;
  final VoidCallback? onStartMeeting;
  final bool recording;
  final Desktop pc;
  final int k;
  final RowData? item;
  final RowData? requirement;
  @override
  State<Editor> createState() => _EditorState();
}

class _EditorState extends State<Editor> {
  late final RowData row = {...widget.item ?? blank(widget.k)};
  late final String? owner;
  late final String originalPeople;
  late final TaskPlan plan;
  List<RowData> projects = [];
  bool projectError = false, loadingProjects = true;
  final scroll = ScrollController();
  void updateTask(VoidCallback change) => setState(() {
    if (!uncertain) error = '';
    change();
  });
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
    if (k == 3) {
      plan = TaskPlan(row['schedule'], remote: remote);
      if (widget.requirement case final source?) {
        // 继续走新建任务流程，原需求版本仅用于转换校验，附件由电脑端按版本补齐。
        row.addAll({
          'id': source['id'],
          'revision': 0,
          'requirementOrigin': {'revision': source['revision']},
          'title': source['title'],
          'notes': source['description'] ?? '',
          'priority': source['priority'] ?? 'normal',
          if (source['projectId'] != null) 'projectId': source['projectId'],
        });
        if (source['estimatedStart'] case final String start) {
          // 预计开始是当地日历时间，与手动选时一样在保存时按所选时区换算。
          plan.start = DateTime.tryParse('${start}Z');
        }
      }
      if (row['schedule'] == null) unawaited(localZone());
      unawaited(loadProjects());
    }
    title.text = row['title'] ?? '';
    final source = k == 1 ? (row['context'] ?? {}) : row;
    body.text = source[field] ?? '';
    originalPeople =
        (row['context']?['participants'] as List?)?.join('、') ?? '';
    people.text = originalPeople;
  }

  @override
  void dispose() {
    scroll.dispose();
    title.dispose();
    body.dispose();
    people.dispose();
    super.dispose();
  }

  bool get unavailable => busy || uncertain;
  bool get sameDesktop =>
      owner != null && widget.pc.connected && owner == widget.pc.owner;
  RowData get identity => {'id': row['id'], 'revision': row['revision']};
  bool get includeSchedule =>
      plan.edited || (widget.item == null && plan.start != null);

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
    } else if (body.text != ((old ?? row)[field] ?? '')) {
      result[field] = body.text;
      if (k == 2 && !remote && containsRichText(body.text)) {
        result['stepsFormat'] = 'html';
      }
    }
    for (final key in [
      'priority',
      'severity',
      'status',
      if (k == 3) ...['projectId', 'reminder', 'closedWithoutCompletion'],
      'speakerNames',
    ]) {
      if (row[key] != old?[key]) result[key] = row[key];
    }
    if (k == 3 && includeSchedule) {
      result['schedule'] = plan.serialize(
        requireBoth: requireExecutionDates,
        remind: remind,
      );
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
              : (result['id'] ==
                            (localBug ? 'local-bug-$expected' : expected) ||
                        (creatingExecution &&
                            result['draftId'] == expected &&
                            result['id'] is String &&
                            result['id'].isNotEmpty)) &&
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
          uncertain = remote || creatingExecution || widget.requirement != null;
          error = '未能确认提交结果，请返回刷新并核对，避免重复操作。';
        });
      }
    }
  }

  Future<void> commit(bool remove) async {
    if (!canWrite() || (remove ? !canDelete : locked)) return;
    if (!remove && title.text.trim().isEmpty) {
      setState(() => error = k == 3 ? '请填写任务名称' : '请输入标题');
      if (scroll.hasClients) scroll.jumpTo(0);
      return;
    }
    if (k == 3 && !remove) {
      try {
        if (title.text.trim().length > 160) {
          throw const FormatException('任务名称不能超过 160 个字符');
        }
        if (widget.requirement != null &&
            row['projectId'] != null &&
            project == null) {
          throw const FormatException('请等项目加载完成，或重新选择所属项目');
        }
        if (creatingExecution &&
            widget.requirement == null &&
            body.text.toLowerCase().contains('data:image/')) {
          throw const FormatException('创建禅道执行前请先移除本地图片');
        }
        if (includeSchedule ||
            creatingExecution ||
            (remind && row['reminder'] != widget.item?['reminder'])) {
          plan.serialize(requireBoth: requireExecutionDates, remind: remind);
        }
      } on FormatException catch (e) {
        setState(() => error = e.message);
        if (scroll.hasClients) scroll.jumpTo(0);
        return;
      }
    }
    if ((remove || remote || creatingExecution) &&
        !await confirm(
          context,
          remove
              ? '确认删除？'
              : creatingExecution
              ? '在禅道创建执行？'
              : '提交到禅道？',
          creatingExecution
              ? '将在「${project?["name"]}」中创建待做执行「${title.text.trim()}」'
              : '${remove ? widget.item!["title"] : title.text} · ${remote ? "将同步远端" : "删除后无法恢复"}',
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
    await write(remove ? '/delete' : '/save', {
      'kind': kinds[k],
      if (creatingExecution) 'action': 'createExecution',
      'item': {...item, if (creatingExecution) 'revision': 0},
    });
  }

  bool get uploading => k == 1 && row['mobileUpload']?['finished'] == false;

  bool get canDelete =>
      widget.item != null &&
      !uploading &&
      (k == 2 && remote ? row['canDelete'] == true : !locked);

  Widget input(String name, TextEditingController c, {int lines = 1}) {
    final isTitle = c == title;
    final tone = PerchInk.module(k);
    final field = CupertinoTextField(
      controller: c,
      readOnly: locked || unavailable,
      decoration: null,
      padding: const EdgeInsets.symmetric(vertical: 8),
      minLines: lines,
      maxLines: lines == 1 ? 1 : null,
      placeholder: name,
      placeholderStyle: TextStyle(
        color: PerchInk.muted.resolveFrom(context),
        fontSize: isTitle ? 18 : 16,
      ),
      style: TextStyle(
        color: PerchInk.ink.resolveFrom(context),
        fontSize: isTitle ? 19 : 16,
        fontWeight: isTitle ? FontWeight.w600 : FontWeight.w400,
        height: isTitle ? 1.25 : 1.45,
      ),
    );
    return PerchPanel(
      padding: EdgeInsets.symmetric(horizontal: 14, vertical: isTitle ? 9 : 12),
      child: isTitle
          ? Row(
              children: [
                ColorGlyph(
                  switch (k) {
                    1 => CupertinoIcons.mic_fill,
                    2 => CupertinoIcons.exclamationmark_circle_fill,
                    3 => CupertinoIcons.checkmark_square_fill,
                    _ => CupertinoIcons.lightbulb_fill,
                  },
                  tone,
                  size: 36,
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Semantics(label: name, child: field),
                ),
              ],
            )
          : Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                _detailLabel(
                  context,
                  name,
                  c == people
                      ? CupertinoIcons.person_2_fill
                      : CupertinoIcons.doc_text_fill,
                  tone,
                ),
                field,
              ],
            ),
    );
  }

  Widget choice(String key, Map<Object, String> options) {
    final (name, icon, tone) = switch (key) {
      'priority' => ('优先级', CupertinoIcons.flag_fill, PerchInk.orange),
      'severity' => (
        '严重程度',
        CupertinoIcons.exclamationmark_triangle_fill,
        PerchInk.coral,
      ),
      _ => ('状态', CupertinoIcons.circle_lefthalf_fill, PerchInk.module(k)),
    };
    final heading = _detailLabel(context, name, icon, tone);
    final control = CupertinoSlidingSegmentedControl<Object>(
      groupValue: options.containsKey(row[key]) ? row[key] : null,
      backgroundColor: PerchInk.canvas.resolveFrom(context),
      thumbColor: PerchInk.surface.resolveFrom(context),
      children: options.map(
        (id, text) => MapEntry(
          id,
          Text(
            text,
            style: TextStyle(
              color: (row[key] == id ? tone : PerchInk.muted).resolveFrom(
                context,
              ),
              fontWeight: row[key] == id ? FontWeight.w600 : FontWeight.w400,
              fontSize: 14,
            ),
          ),
        ),
      ),
      onValueChanged: (v) {
        if (!locked && !unavailable && v != null) setState(() => row[key] = v);
      },
    );
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      child: LayoutBuilder(
        builder: (context, constraints) {
          final scale = MediaQuery.textScalerOf(context).scale(14) / 14;
          if (constraints.maxWidth < (key == 'status' ? 315 : 272) * scale) {
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [heading, const SizedBox(height: 8), control],
            );
          }
          return Row(
            children: [
              SizedBox(width: 112.0 * scale.clamp(1.0, 2.0), child: heading),
              Expanded(child: control),
            ],
          );
        },
      ),
    );
  }

  Widget _notice(String message, {bool warning = false}) {
    final tone = (warning ? PerchInk.coral : PerchInk.accent).resolveFrom(
      context,
    );
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Icon(
          warning
              ? CupertinoIcons.exclamationmark_circle_fill
              : CupertinoIcons.cloud_upload_fill,
          color: tone,
          size: 18,
        ),
        const SizedBox(width: 8),
        Expanded(
          child: Text(message, style: TextStyle(fontSize: 14, color: tone)),
        ),
      ],
    );
  }

  Future<void> submit(String label, RowData request) async {
    if (!readyForAction() ||
        !await confirm(context, label, title.text) ||
        !mounted) {
      return;
    }
    await write('/save', request);
  }

  Future<void> convertRequirement() async {
    if (!readyForAction() || _requirementConverted(row)) return;
    final saved = await Navigator.push<bool>(
      context,
      CupertinoPageRoute(
        builder: (_) => Editor(pc: widget.pc, k: 3, requirement: row),
      ),
    );
    if (mounted && saved == true) Navigator.pop(context, true);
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
  Future<void> handOffToAgent() async {
    if (k == 3 && plan.edited) {
      setState(() => error = '请先保存排期，再交给 Agent');
      return;
    }
    if (!readyForAction()) return;
    FocusScope.of(context).unfocus();
    setState(() {
      busy = true;
      error = '';
    });
    bool submitted = false;
    try {
      final index = await widget.pc.post('/agent/index', {});
      if (!mounted || !sameDesktop) return;
      final projects = List<RowData>.from(index['projects']);
      if (projects.isEmpty) {
        setState(() => error = '请先在电脑端的 Agent Hub 添加项目。');
        return;
      }
      setState(() => busy = false);
      final project = await pick('选择项目新建会话，草稿需手动发送', {
        for (final p in projects) p['id']: p['name'],
      });
      if (!mounted || project == null || !readyForAction()) return;
      setState(() => busy = true);
      final number = row['remoteId']?.toString() ?? '';
      final subject =
          '${labels[k]}${number.isEmpty ? '' : ' #$number'} · ${title.text.trim()}';
      final text = workItemText(body.text);
      final draft = [
        k == 2 ? '请分析这个 BUG 的原因、修复方案和验证步骤。' : '请分析以下${labels[k]}，给出实施方案和验收要点。',
        subject,
        if (row['productName'] != null) '产品：${row['productName']}',
        if (text.isNotEmpty) text,
      ].join('\n\n');
      // 只创建共享会话，正文作为手机草稿。用户检查并发送前不运行 Agent。
      submitted = true;
      final result = await widget.pc.post('/agent/create', {
        'projectId': project,
        'title': String.fromCharCodes(subject.runes.take(100)),
      });
      if (!mounted || !sameDesktop) return;
      final id = result['id'] as String;
      if (id.isEmpty) throw const FormatException();
      widget.onAgentDraft!(
        id,
        draft.characters.length <= 12000
            ? draft
            : '${draft.characters.take(11950)}\n（内容过长，已截取部分正文）',
      );
      Navigator.pop(context, false);
    } catch (e) {
      if (!mounted) return;
      setState(() {
        final denied = e is AgentRequestError && e.status == 403;
        uncertain = submitted && !denied;
        error = denied
            ? '请在电脑「移动端连接」中为这台手机开启 Agent。'
            : uncertain
            ? '新建结果未确认，请先在 Agent 会话列表核对。'
            : '无法准备草稿，请检查电脑连接和工作项内容。';
      });
    } finally {
      if (mounted) setState(() => busy = false);
    }
  }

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

  // 只允许为已标注的说话人指定姓名，不把候选或未识别段落改成已确认。
  late final _segments = (row['segments'] as List? ?? const [])
      .whereType<Map>()
      .toList();
  late final _speakerIds = _segments
      .map((s) => _speakerKey(s['speaker']))
      .whereType<String>()
      .toSet();
  late final _speakerBook = _SpeakerBook(
    _segments.map(
      (s) => _speakerKey(s['speaker']) ?? _speakerKey(s['speakerCandidate']),
    ),
  );
  String? _expandedSpeaker;

  Widget _speakerPicker(String id) {
    final selected = _speakerBook.displayName(row['speakerNames']?[id]);
    final person = _speakerBook.describe(speaker: id, name: selected);
    final canEdit = !locked && !unavailable;
    final expanded = canEdit && _expandedSpeaker == id;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CupertinoButton(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
          onPressed: !canEdit
              ? null
              : () => setState(() => _expandedSpeaker = expanded ? null : id),
          child: Row(
            children: [
              Expanded(
                child: _SpeakerHeading(_speakerBook.describe(speaker: id)),
              ),
              if (canEdit || selected != null) ...[
                const SizedBox(width: 8),
                Flexible(
                  child: Text(
                    selected ?? '选择参会人',
                    textAlign: TextAlign.end,
                    style: TextStyle(
                      fontSize: 14,
                      fontWeight: FontWeight.w500,
                      color: (selected == null ? PerchInk.accent : PerchInk.ink)
                          .resolveFrom(context),
                    ),
                  ),
                ),
              ],
              if (canEdit) ...[
                const SizedBox(width: 6),
                Icon(
                  expanded
                      ? CupertinoIcons.chevron_up
                      : CupertinoIcons.chevron_down,
                  size: 14,
                  color: PerchInk.muted.resolveFrom(context),
                ),
              ],
            ],
          ),
        ),
        if (expanded)
          ValueListenableBuilder<TextEditingValue>(
            valueListenable: people,
            builder: (context, value, _) {
              final names = value.text == originalPeople
                  ? (row['context']?['participants'] as List? ?? const [])
                  : value.text.split(RegExp('[、,，]'));
              final choices = names
                  .map(_speakerBook.displayName)
                  .whereType<String>()
                  .toSet();
              return Padding(
                padding: const EdgeInsets.fromLTRB(14, 0, 14, 10),
                child: choices.isEmpty
                    ? Text(
                        '请先填写参会人',
                        style: TextStyle(
                          fontSize: 14,
                          color: PerchInk.muted.resolveFrom(context),
                        ),
                      )
                    : Wrap(
                        spacing: 8,
                        runSpacing: 5,
                        children: [
                          for (final name in choices)
                            CupertinoButton(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 12,
                                vertical: 8,
                              ),
                              minimumSize: const Size(44, 40),
                              borderRadius: BorderRadius.circular(12),
                              color:
                                  (name == selected
                                          ? person.tone
                                          : PerchInk.canvas)
                                      .resolveFrom(context),
                              onPressed: () {
                                if (unavailable || locked) return;
                                setState(() {
                                  if (name != selected) {
                                    row['speakerNames'] = {
                                      ...row['speakerNames'] ?? {},
                                      id: name,
                                    };
                                  }
                                  _expandedSpeaker = null;
                                });
                              },
                              child: Text(
                                name,
                                style: TextStyle(
                                  fontSize: 15,
                                  color:
                                      (name == selected
                                              ? PerchInk.surface
                                              : PerchInk.ink)
                                          .resolveFrom(context),
                                ),
                              ),
                            ),
                        ],
                      ),
              );
            },
          ),
      ],
    );
  }

  Widget _transcriptSegment(Map segment) {
    final id = _speakerKey(segment['speaker']);
    final candidate = _speakerKey(segment['speakerCandidate']);
    final key = id ?? candidate;
    final person = _speakerBook.describe(
      speaker: id,
      candidate: candidate,
      name: key == null ? null : row['speakerNames']?[key],
    );
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _SpeakerHeading(person, startMs: segment['startMs'] ?? 0),
          const SizedBox(height: 4),
          Padding(
            padding: const EdgeInsets.only(left: 35),
            child: Text(
              segment['text'] ?? '',
              style: TextStyle(
                color: PerchInk.ink.resolveFrom(context),
                fontSize: 16,
                height: 1.45,
              ),
            ),
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) => CupertinoPageScaffold(
    backgroundColor: PerchInk.canvas,
    navigationBar: CupertinoNavigationBar(
      backgroundColor: PerchInk.solid(context) ? PerchInk.surface : null,
      middle: Text(
        k == 3 && widget.item != null
            ? '任务详情'
            : '${widget.item == null ? "新建" : ""}${labels[k]}',
      ),
      trailing: locked
          ? null
          : CupertinoButton(
              padding: EdgeInsets.zero,
              onPressed: unavailable ? null : () => commit(false),
              child: const Text(
                '保存',
                style: TextStyle(fontWeight: FontWeight.w600),
              ),
            ),
    ),
    child: SafeArea(
      child: ListView(
        controller: scroll,
        padding: EdgeInsets.fromLTRB(
          MediaQuery.sizeOf(context).width < 360 ? 12 : 16,
          12,
          MediaQuery.sizeOf(context).width < 360 ? 12 : 16,
          20,
        ),
        children: [
          for (final section in <Widget>[
            if (uploading) _notice('录音上传中，完成后可删除会议。'),
            if (busy) const CupertinoActivityIndicator(),
            if (error.isNotEmpty) _notice(error, warning: true),
            if (widget.requirement != null && !busy && !uncertain)
              _notice(
                creatingExecution
                    ? '保存后将创建禅道执行并标记需求已转换。图片和附件仅保存在本地，禅道正文中以文字标注图片。'
                    : '保存任务后，原需求将标记为已转换。返回可取消。',
              ),
            input(k == 3 ? '任务名称' : '标题', title),
            if (k == 1 &&
                widget.onStartMeeting != null &&
                !uploading &&
                !locked &&
                row['mobileUpload'] == null &&
                (row['audioChunks'] ?? 0) == 0 &&
                (row['segments'] as List?)?.isNotEmpty != true)
              CupertinoButton.filled(
                onPressed: unavailable
                    ? null
                    : () {
                        if (!readyForAction()) return;
                        widget.onStartMeeting!();
                        Navigator.pop(context, false);
                      },
                child: const Text('开始实时转录'),
              ),
            if (k == 1 && !widget.recording && (row['durationMs'] ?? 0) > 0)
              Playback(widget.pc, row),
            if (k == 3) taskFields(),
            if (k == 4 &&
                widget.item != null &&
                !locked &&
                !_requirementConverted(row))
              CupertinoButton(
                onPressed: unavailable ? null : convertRequirement,
                padding: const EdgeInsets.symmetric(
                  vertical: 11,
                  horizontal: 14,
                ),
                color: PerchInk.blue
                    .resolveFrom(context)
                    .withValues(alpha: .10),
                borderRadius: BorderRadius.circular(14),
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    Icon(
                      CupertinoIcons.checkmark_square_fill,
                      color: PerchInk.blue.resolveFrom(context),
                      size: 19,
                    ),
                    const SizedBox(width: 8),
                    Flexible(
                      child: Text(
                        '转为我的任务',
                        style: TextStyle(
                          color: PerchInk.blue.resolveFrom(context),
                          fontWeight: FontWeight.w600,
                          fontSize: 15,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            if (k == 2 && remote && !locked)
              Wrap(
                spacing: 8,
                runSpacing: 6,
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
                      padding: const EdgeInsets.symmetric(
                        vertical: 10,
                        horizontal: 14,
                      ),
                      borderRadius: BorderRadius.circular(14),
                      color: PerchInk.surface.resolveFrom(context),
                      child: Text(
                        entry.value,
                        style: TextStyle(
                          color: PerchInk.accent.resolveFrom(context),
                          fontSize: 15,
                          fontWeight: FontWeight.w500,
                        ),
                      ),
                    ),
                ],
              ),
            if (k == 1) input('参会人（用顿号分隔）', people),
            if (k == 1 && _speakerIds.isNotEmpty)
              _detailGroup(context, [
                for (final id in _speakerIds) _speakerPicker(id),
              ]),
            if (k == 4)
              _detailGroup(context, [choice('priority', _priorities)]),
            if (k == 2)
              _detailGroup(context, [
                if (!remote && widget.item != null)
                  choice('status', const {
                    'active': '待解决',
                    'resolved': '已解决',
                    'closed': '已关闭',
                  }),
                for (final key in ['priority', 'severity'])
                  choice(key, const {1: '1', 2: '2', 3: '3', 4: '4'}),
              ]),
            if (k == 1)
              input('会议笔记', body, lines: 5)
            else
              RichBodyField(
                kind: switch (k) {
                  2 => BodyKind.bug,
                  3 => BodyKind.task,
                  _ => BodyKind.requirement,
                },
                pc: widget.pc,
                row: row,
                controller: body,
                readOnly: locked || unavailable,
              ),
            if (row['analysis'] != null)
              PerchPanel(
                padding: const EdgeInsets.all(14),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    _detailLabel(
                      context,
                      '会议纪要',
                      CupertinoIcons.text_badge_checkmark,
                      PerchInk.teal,
                    ),
                    const SizedBox(height: 10),
                    Text(
                      row['analysis']['summary'] ?? '',
                      style: TextStyle(
                        color: PerchInk.ink.resolveFrom(context),
                        fontSize: 16,
                        height: 1.45,
                      ),
                    ),
                    for (final a in row['analysis']['actionItems'] ?? [])
                      Padding(
                        padding: const EdgeInsets.only(top: 8),
                        child: Text(
                          '• ${a["task"]}',
                          style: TextStyle(
                            fontSize: 15,
                            height: 1.4,
                            color: PerchInk.ink.resolveFrom(context),
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            if (k == 1 && _segments.isNotEmpty) ...[
              _detailLabel(
                context,
                '逐字稿',
                CupertinoIcons.captions_bubble_fill,
                PerchInk.teal,
              ),
              for (final segment in _segments.reversed)
                _transcriptSegment(segment),
            ],
            if (widget.onAgentDraft != null && widget.item != null && k >= 2)
              CupertinoButton(
                onPressed: unavailable ? null : handOffToAgent,
                child: const Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    Icon(CupertinoIcons.sparkles, size: 18),
                    SizedBox(width: 7),
                    Flexible(child: Text('交给 Agent Hub')),
                  ],
                ),
              ),
            if (canDelete)
              CupertinoButton(
                onPressed: unavailable ? null : () => commit(true),
                padding: const EdgeInsets.symmetric(vertical: 12),
                color: PerchInk.surface.resolveFrom(context),
                borderRadius: BorderRadius.circular(14),
                child: Text(
                  '删除${labels[k]}',
                  style: TextStyle(
                    fontSize: 16,
                    fontWeight: FontWeight.w500,
                    color: CupertinoColors.systemRed.resolveFrom(context),
                  ),
                ),
              ),
          ])
            Padding(padding: const EdgeInsets.only(bottom: 12), child: section),
        ],
      ),
    ),
  );
}
