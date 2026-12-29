import 'dart:async';
import 'dart:convert';
import 'package:flutter/services.dart';
import 'package:flutter/cupertino.dart';
import 'agent_controls.dart';
import 'agent_timeline.dart';
import 'agent_feed.dart';
import 'agent_usage.dart';
import 'desktop.dart';
import 'perch_ui.dart';
export 'agent_feed.dart' show AgentMemory;

String _time(int ms) {
  final d = DateTime.fromMillisecondsSinceEpoch(ms), today = DateTime.now();
  String two(int n) => n.toString().padLeft(2, '0');
  return d.year == today.year && d.month == today.month && d.day == today.day
      ? '${two(d.hour)}:${two(d.minute)}'
      : '${d.month}月${d.day}日';
}

class AgentHubPage extends StatefulWidget {
  const AgentHubPage({
    required this.pc,
    required this.memory,
    required this.onDisconnect,
    super.key,
  });
  final Desktop pc;
  final AgentMemory memory;
  final VoidCallback onDisconnect;
  @override
  State<AgentHubPage> createState() => _AgentHubPageState();
}

class _AgentHubPageState extends State<AgentHubPage>
    with WidgetsBindingObserver {
  late final AgentFeed feed;
  final input = TextEditingController();
  final scroll = ScrollController();
  String? displayed;
  bool away = false;
  ModalRoute<dynamic>? overlay;

  Widget _panel(BuildContext context, Widget child) {
    overlay = ModalRoute.of(context);
    return child;
  }

  void _closePanel() {
    final route = overlay;
    overlay = null;
    if (route == null) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (route.isActive) route.navigator?.removeRoute(route);
    });
  }

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    feed = AgentFeed(widget.pc, widget.memory, widget.onDisconnect)
      ..addListener(_changed);
    scroll.addListener(() {
      final next = scroll.offset > 150;
      if (next != away) setState(() => away = next);
    });
    unawaited(feed.refresh(index: true));
  }

  void _changed() {
    if (feed.denied ||
        !widget.pc.connected ||
        (displayed != null &&
            feed.selected != displayed &&
            overlay?.isCurrent == true)) {
      _closePanel();
    }
    final id = feed.selected;
    final value = feed.memory.drafts[id] ?? '';
    if (id != displayed || input.text != value) {
      displayed = id;
      input.value = TextEditingValue(
        text: value,
        selection: TextSelection.collapsed(offset: value.length),
      );
      if (scroll.hasClients) scroll.jumpTo(0);
    }
    setState(() {});
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    feed.pause(state != AppLifecycleState.resumed);
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _closePanel();
    feed.dispose();
    input.dispose();
    scroll.dispose();
    super.dispose();
  }

  Future<void> _drawer() async {
    FocusScope.of(context).unfocus();
    unawaited(feed.refresh(index: true));
    final chosen = await showGeneralDialog<String>(
      context: context,
      barrierDismissible: true,
      barrierLabel: '收起会话',
      barrierColor: const Color(0x5208111b),
      transitionDuration: PerchMotion.duration(context, 260),
      transitionBuilder: (_, animation, _, child) => SlideTransition(
        position: Tween(
          begin: const Offset(-1, 0),
          end: Offset.zero,
        ).animate(animation.drive(CurveTween(curve: PerchMotion.settle))),
        child: child,
      ),
      pageBuilder: (context, _, _) => _panel(context, _Drawer(feed)),
    );
    if (!mounted || chosen == null || feed.denied) return;
    if (chosen.isEmpty) {
      await _create();
    } else {
      feed.select(chosen);
    }
  }

  Future<void> _create() async {
    if (feed.projects.isEmpty || feed.writing) return;
    FocusScope.of(context).unfocus();
    final draft = await showCupertinoDialog<(String, String)>(
      context: context,
      builder: (context) => _panel(
        context,
        _NewConversation(
          feed.projects,
          feed.conversations
              .where((c) => c['id'] == feed.selected)
              .firstOrNull?['projectId'],
        ),
      ),
    );
    if (mounted && draft != null) await feed.create(draft.$1, draft.$2);
  }

  Future<void> _usage() async {
    FocusScope.of(context).unfocus();
    feed.pause(true);
    await Navigator.push(
      context,
      CupertinoPageRoute<void>(
        builder: (context) => _panel(context, AgentUsagePage(pc: widget.pc)),
      ),
    );
    if (mounted) feed.pause(false);
  }

  Widget _action(IconData icon, String label, VoidCallback? action) =>
      PressFeedback(
        child: CupertinoButton(
          padding: EdgeInsets.zero,
          onPressed: action,
          child: Icon(icon, semanticLabel: label, size: 22),
        ),
      );

  Widget _header() {
    final current = feed.conversations
        .where((c) => c['id'] == feed.selected)
        .firstOrNull;
    final project = feed.projects
        .where((p) => p['id'] == current?['projectId'])
        .firstOrNull;
    final model =
        feed.selection?['label'] ??
        feed.detail?['model'] ??
        feed.detail?['connection'];
    final subtitle = [if (project != null) project['name'], ?model].join(' · ');
    return Padding(
      padding: const EdgeInsets.fromLTRB(6, 6, 8, 8),
      child: Row(
        children: [
          _action(
            CupertinoIcons.sidebar_left,
            '会话列表',
            feed.loaded && !feed.denied && !feed.writing ? _drawer : null,
          ),
          Expanded(
            child: CupertinoButton(
              padding: const EdgeInsets.symmetric(horizontal: 6),
              alignment: Alignment.centerLeft,
              onPressed: feed.loaded && !feed.denied && !feed.writing
                  ? _drawer
                  : null,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    feed.detail?['title'] ?? current?['title'] ?? 'Agent Hub',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 18,
                      height: 1.3,
                      fontWeight: FontWeight.w700,
                      color: PerchInk.ink.resolveFrom(context),
                    ),
                  ),
                  if (subtitle.isNotEmpty)
                    Text(
                      subtitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: 13,
                        height: 1.4,
                        color: PerchInk.muted.resolveFrom(context),
                      ),
                    ),
                ],
              ),
            ),
          ),
          if (feed.enhanced)
            _action(
              CupertinoIcons.ellipsis_circle,
              '管理会话',
              feed.canSend ? () => manageConversation(context, feed) : null,
            ),
          _action(
            CupertinoIcons.chart_bar_alt_fill,
            '用量查询',
            feed.denied ? null : _usage,
          ),
          _action(
            CupertinoIcons.square_pencil,
            '新建会话',
            feed.projects.isEmpty || feed.writing ? null : _create,
          ),
        ],
      ),
    );
  }

  Widget _empty() {
    if (!feed.loaded && feed.error.isEmpty) {
      return Center(
        child: CupertinoActivityIndicator(
          animating: !MediaQuery.disableAnimationsOf(context),
        ),
      );
    }
    final unavailable = feed.error.isNotEmpty;
    final noProjects = feed.projects.isEmpty;
    final canCreate = feed.selected == null && !noProjects;
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.all(26),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            ColorGlyph(
              unavailable
                  ? CupertinoIcons.lock_shield
                  : CupertinoIcons.sparkles,
              PerchInk.accent,
              size: 68,
            ),
            const SizedBox(height: 18),
            Text(
              unavailable
                  ? (feed.denied ? '需要电脑授权' : '连接暂不可用')
                  : noProjects
                  ? '还没有项目'
                  : canCreate
                  ? '开启新会话'
                  : '想问些什么？',
              style: TextStyle(
                fontSize: 21,
                fontWeight: FontWeight.w700,
                color: PerchInk.ink.resolveFrom(context),
              ),
            ),
            const SizedBox(height: 8),
            Text(
              unavailable
                  ? feed.error
                  : noProjects
                  ? '先在电脑的 Agent Hub 添加项目。'
                  : canCreate
                  ? '选择电脑上的项目，即可开始对话。'
                  : '消息会同步到电脑上的同一会话。',
              textAlign: TextAlign.center,
              style: TextStyle(
                color: PerchInk.muted.resolveFrom(context),
                fontSize: 15,
                height: 1.5,
              ),
            ),
            if (unavailable || canCreate || noProjects) ...[
              const SizedBox(height: 20),
              PressFeedback(
                child: CupertinoButton.filled(
                  borderRadius: BorderRadius.circular(16),
                  onPressed: feed.writing
                      ? null
                      : unavailable || noProjects
                      ? () => feed.refresh(index: true)
                      : _create,
                  child: Text(unavailable || noProjects ? '重新检查' : '新建会话'),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _thread() {
    if (feed.detail == null ||
        (feed.messages.isEmpty && !feed.active && !feed.writing)) {
      return Reveal(offset: 6, child: _empty());
    }
    final status = feed.detail?['runStatus'];
    final waiting = status == 'awaiting_permission';
    final last = feed.messages.lastOrNull;
    final finished =
        feed.active &&
        last?['role'] == 'assistant' &&
        last?['runId'] == feed.detail?['runId'];
    RowData? previous;
    final prior = <String, RowData>{};
    for (final m in feed.messages) {
      if (m['role'] == 'assistant') {
        if (previous != null) prior[m['id']] = previous;
        previous = m;
      }
    }
    final tail =
        (feed.active && !finished) ||
        (feed.writing && !feed.active) ||
        ['cancelled', 'failed', 'uncertain'].contains(status) ||
        (!feed.enhanced && feed.detail?['status'] == 'awaiting_plan_approval');
    return Stack(
      children: [
        ListView.builder(
          key: ValueKey(feed.selected),
          controller: scroll,
          reverse: true,
          keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 14),
          itemCount:
              feed.messages.length + (tail ? 1 : 0) + (feed.more ? 1 : 0),
          itemBuilder: (context, i) {
            if (tail && i == 0) {
              final label = feed.writing
                  ? '正在提交…'
                  : waiting
                  ? '等待在电脑上审批'
                  : feed.active
                  ? (feed.liveProgress?['compacting'] == true
                        ? '正在压缩上下文…'
                        : (feed.liveProgress?['activity'] ?? '正在回复…'))
                  : status == 'failed'
                  ? '这次运行失败，请在电脑端查看详情'
                  : status == 'cancelled'
                  ? '已停止'
                  : status == 'uncertain'
                  ? '结果未确认，请在电脑端核对'
                  : '请在电脑端确认计划';
              final busy = (feed.active && !waiting) || feed.writing;
              final tone =
                  (status == 'failed' || status == 'uncertain'
                          ? PerchInk.orange
                          : PerchInk.accent)
                      .resolveFrom(context);
              final notice = Row(
                children: [
                  if (busy && !MediaQuery.disableAnimationsOf(context))
                    CupertinoActivityIndicator(radius: 7, color: tone)
                  else
                    Icon(
                      busy
                          ? CupertinoIcons.ellipsis
                          : CupertinoIcons.info_circle,
                      size: 16,
                      color: tone,
                    ),
                  const SizedBox(width: 7),
                  Expanded(
                    child: Text(
                      label,
                      style: TextStyle(
                        fontSize: 13,
                        fontWeight: FontWeight.w500,
                        color: tone,
                      ),
                    ),
                  ),
                ],
              );
              return Reveal(
                offset: 5,
                child: feed.active
                    ? AgentMessage(
                        feed,
                        {
                          'agentType': feed.detail?['runAgentType'],
                          'model': feed.detail?['runModel'],
                          'modelLabel': feed.detail?['runLabel'],
                          'connection': feed.detail?['runConnection'],
                          'startedAt': feed.detail?['startedAt'],
                          'stage': feed.detail?['stage'],
                          'content': feed.live,
                          ...?feed.liveProgress,
                        },
                        previous: previous,
                        notice: notice,
                        key: ValueKey(feed.detail?['runId']),
                      )
                    : Padding(
                        padding: const EdgeInsets.symmetric(vertical: 10),
                        child: notice,
                      ),
              );
            }
            final pos = feed.messages.length - 1 - i + (tail ? 1 : 0);
            if (pos < 0) {
              return CupertinoButton(
                onPressed: feed.paging ? null : () => feed.refresh(older: true),
                child: Text(feed.paging ? '正在读取…' : '查看更早消息'),
              );
            }
            final m = feed.messages[pos];
            return AgentMessage(
              feed,
              m,
              previous: prior[m['id']],
              latest: pos == feed.messages.length - 1,
              key: ValueKey(m['id']),
            );
          },
        ),
        if (away)
          Positioned(
            right: 16,
            bottom: 12,
            child: Reveal(
              offset: 5,
              child: PerchPanel(
                child: _action(CupertinoIcons.arrow_down, '回到最新消息', () {
                  final duration = PerchMotion.duration(context);
                  if (duration == Duration.zero) {
                    scroll.jumpTo(0);
                  } else {
                    scroll.animateTo(
                      0,
                      duration: duration,
                      curve: PerchMotion.settle,
                    );
                  }
                }),
              ),
            ),
          ),
      ],
    );
  }

  Future<void> _pickFile() async {
    final id = feed.selected;
    FocusScope.of(context).unfocus();
    try {
      final picked = await const MethodChannel(
        'perch/agent-files',
      ).invokeMapMethod<String, dynamic>('pick');
      if (!mounted || picked == null || feed.selected != id) return;
      feed.attach({
        'name': picked['name'],
        'bytes': base64Encode(picked['bytes'] as Uint8List),
      });
    } catch (_) {
      if (mounted && id == feed.selected) {
        setState(() => feed.writeNotice = '无法读取附件，请选择 20 MB 以内的非空文件。');
      }
    }
  }

  Future<void> _overview() async {
    FocusScope.of(context).unfocus();
    await Navigator.push(
      context,
      CupertinoPageRoute<void>(
        builder: (ctx) => _panel(ctx, AgentOverview(feed)),
      ),
    );
  }

  Future<void> _pickModel() async {
    final id = feed.selected;
    FocusScope.of(context).unfocus();
    final choice = await Navigator.push(
      context,
      CupertinoPageRoute<(RowData?, String)>(
        builder: (ctx) => _panel(ctx, AgentPicker(feed)),
      ),
    );
    if (mounted && choice != null && id == feed.selected) {
      feed.choose(choice.$1, choice.$2);
    }
  }

  Widget _composer() => Padding(
    padding: const EdgeInsets.fromLTRB(14, 6, 14, 10),
    child: PerchPanel(
      padding: const EdgeInsets.fromLTRB(8, 5, 6, 5),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (feed.file != null)
            Row(
              children: [
                const Icon(CupertinoIcons.doc, size: 16),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    feed.file!['name'],
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: PerchInk.ink.resolveFrom(context),
                      fontSize: 14,
                    ),
                  ),
                ),
                _action(
                  CupertinoIcons.xmark,
                  '移除附件',
                  feed.writing ? null : () => feed.attach(null),
                ),
              ],
            ),
          if (feed.queue.isNotEmpty)
            ConstrainedBox(
              constraints: const BoxConstraints(maxHeight: 90),
              child: ListView(
                shrinkWrap: true,
                children: [
                  for (final (i, q) in feed.queue.indexed)
                    Row(
                      children: [
                        Expanded(
                          child: Text(
                            "${q['after'] == null ? '待核对' : '排队 ${i + 1}'} · ${q['content']}",
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              fontSize: 13,
                              color: PerchInk.muted.resolveFrom(context),
                            ),
                          ),
                        ),
                        if (i > 0)
                          _action(
                            CupertinoIcons.arrow_up,
                            '上移',
                            () => feed.editQueue(i, up: true),
                          ),
                        _action(
                          CupertinoIcons.pencil,
                          '放回输入框编辑',
                          () => feed.editQueue(i, edit: true),
                        ),
                        _action(
                          CupertinoIcons.xmark,
                          '移除排队消息',
                          () => feed.editQueue(i),
                        ),
                      ],
                    ),
                ],
              ),
            ),
          if (feed.enhanced)
            Row(
              children: [
                Expanded(
                  child: CupertinoButton(
                    sizeStyle: CupertinoButtonSize.small,
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    onPressed: feed.canSend ? _pickModel : null,
                    child: Row(
                      children: [
                        const Icon(
                          CupertinoIcons.slider_horizontal_3,
                          size: 16,
                        ),
                        const SizedBox(width: 6),
                        Flexible(
                          child: Text(
                            [
                              modes[feed.mode] ?? feed.mode,
                              feed.selection?['label'] ??
                                  feed.detail?['model'] ??
                                  '选择模型',
                              if (feed.selection?['fast'] == true ||
                                  feed.selection == null &&
                                      feed.detail?['fast'] == true)
                                'Fast',
                            ].join(' · '),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: const TextStyle(fontSize: 13),
                          ),
                        ),
                        const Icon(CupertinoIcons.chevron_down, size: 12),
                      ],
                    ),
                  ),
                ),
                _action(CupertinoIcons.chart_pie, '会话用量与变更', _overview),
                if (!feed.active)
                  _action(
                    CupertinoIcons.paperclip,
                    '添加附件',
                    feed.canSend ? _pickFile : null,
                  ),
                if (feed.active)
                  _action(
                    CupertinoIcons.stop_circle_fill,
                    '停止生成',
                    feed.writing
                        ? null
                        : () => feed.action('cancel', feed.detail!),
                  ),
              ],
            ),
          Row(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              Expanded(
                child: CupertinoTextField(
                  controller: input,
                  readOnly: feed.writing,
                  placeholder: feed.active && feed.enhanced
                      ? '排队发送下一条消息'
                      : '发消息给 Agent',
                  placeholderStyle: TextStyle(
                    fontSize: 16,
                    color: PerchInk.muted.resolveFrom(context),
                  ),
                  decoration: null,
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 12,
                  ),
                  style: TextStyle(
                    fontSize: 16,
                    color: PerchInk.ink.resolveFrom(context),
                  ),
                  minLines: 1,
                  maxLines: 4,
                  maxLength: 12000,
                  keyboardType: TextInputType.multiline,
                  onChanged: (value) {
                    final id = feed.selected;
                    if (id != null) feed.memory.drafts[id] = value;
                  },
                ),
              ),
              ValueListenableBuilder(
                valueListenable: input,
                builder: (_, value, _) {
                  final ready =
                      (feed.canSend ||
                          (feed.active &&
                              feed.enhanced &&
                              !feed.writing &&
                              feed.queue.length < 10 &&
                              feed.file == null &&
                              feed.error.isEmpty)) &&
                      (value.text.trim().isNotEmpty || feed.file != null);
                  return PressFeedback(
                    child: CupertinoButton(
                      padding: EdgeInsets.zero,
                      onPressed: ready ? () => feed.send(value.text) : null,
                      child: AnimatedScale(
                        duration: PerchMotion.duration(context),
                        curve: PerchMotion.spring,
                        scale: ready ? 1 : .9,
                        child: Icon(
                          feed.active && feed.enhanced
                              ? CupertinoIcons.plus_circle_fill
                              : CupertinoIcons.arrow_up_circle_fill,
                          color: (ready ? PerchInk.accent : PerchInk.muted)
                              .resolveFrom(context),
                          size: 36,
                          semanticLabel: feed.active && feed.enhanced
                              ? '加入队列'
                              : '发送消息',
                        ),
                      ),
                    ),
                  );
                },
              ),
            ],
          ),
        ],
      ),
    ),
  );

  @override
  Widget build(BuildContext context) => Column(
    children: [
      _header(),
      if (feed.writeNotice.isNotEmpty ||
          (feed.error.isNotEmpty && feed.detail != null))
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: Text(
            feed.writeNotice.isNotEmpty ? feed.writeNotice : feed.error,
            style: TextStyle(
              fontSize: 14,
              color: PerchInk.orange.resolveFrom(context),
            ),
          ),
        ),
      Expanded(child: _thread()),
      if (feed.detail != null) _composer(),
    ],
  );
}

class _Drawer extends StatefulWidget {
  const _Drawer(this.feed);
  final AgentFeed feed;
  @override
  State<_Drawer> createState() => _DrawerState();
}

class _DrawerState extends State<_Drawer> {
  String query = '';
  final folded = <String>{};
  Widget _project(RowData project, int count) {
    final id = project['id'] as String;
    final collapsed = folded.contains(id) && query.isEmpty;
    final muted = PerchInk.muted.resolveFrom(context);
    return Semantics(
      key: ValueKey(('project', id)),
      expanded: !collapsed,
      child: PressFeedback(
        child: CupertinoButton(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 10),
          onPressed: () => setState(() {
            if (!folded.remove(id)) folded.add(id);
          }),
          child: Row(
            children: [
              Icon(CupertinoIcons.folder, size: 18, color: muted),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  project['name'],
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: PerchInk.ink.resolveFrom(context),
                    fontSize: 16,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              const SizedBox(width: 6),
              Text(
                '$count',
                style: TextStyle(
                  color: muted,
                  fontSize: 13,
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
              ),
              const SizedBox(width: 8),
              AnimatedRotation(
                turns: collapsed ? 0 : .25,
                duration: PerchMotion.duration(context),
                curve: PerchMotion.spring,
                child: Icon(
                  CupertinoIcons.chevron_right,
                  size: 13,
                  color: muted,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _conversation(RowData item) {
    final selected = item['id'] == widget.feed.selected;
    final accent = PerchInk.accent.resolveFrom(context);
    final muted = PerchInk.muted.resolveFrom(context);
    final active = ['planning', 'implementing'].contains(item['status']);
    return Semantics(
      key: ValueKey(('conversation', item['id'])),
      selected: selected,
      child: PressFeedback(
        child: CupertinoButton(
          color: selected ? accent.withValues(alpha: .12) : null,
          borderRadius: BorderRadius.circular(13),
          padding: const EdgeInsets.fromLTRB(15, 10, 10, 10),
          onPressed: () => Navigator.pop(context, item['id']),
          child: Row(
            children: [
              Icon(
                item['pinned'] == true
                    ? CupertinoIcons.pin_fill
                    : CupertinoIcons.chat_bubble,
                size: 15,
                color: selected ? accent : muted,
              ),
              const SizedBox(width: 9),
              Expanded(
                child: Text(
                  item['title'],
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontSize: 15,
                    color: selected
                        ? accent
                        : PerchInk.ink.resolveFrom(context),
                    fontWeight: selected ? FontWeight.w600 : FontWeight.normal,
                  ),
                ),
              ),
              const SizedBox(width: 6),
              if (active)
                MediaQuery.disableAnimationsOf(context)
                    ? Icon(
                        CupertinoIcons.ellipsis,
                        size: 16,
                        color: accent,
                        semanticLabel: '进行中',
                      )
                    : CupertinoActivityIndicator(radius: 7, color: accent)
              else
                Text(
                  _time(item['updatedAt']),
                  style: TextStyle(
                    color: muted,
                    fontSize: 12,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _sessions() {
    final groups = <String, List<RowData>>{};
    for (final c in widget.feed.conversations) {
      (groups[c['projectId']] ??= []).add(c);
    }
    final body = <Widget>[];
    for (final p in widget.feed.projects) {
      final id = p['id'] as String;
      final visible = (groups[id] ?? [])
          .where(
            (c) => "${p['name']} ${c['title']}".toLowerCase().contains(query),
          )
          .toList();
      if (visible.isEmpty) continue;
      if (body.isNotEmpty) body.add(const SizedBox(height: 8));
      body.add(_project(p, visible.length));
      if (folded.contains(id) && query.isEmpty) continue;
      body.addAll(visible.map(_conversation));
    }
    if (body.isEmpty) {
      return Center(
        child: Text(
          query.isEmpty ? '暂无会话' : '没有匹配的会话',
          style: TextStyle(
            color: PerchInk.muted.resolveFrom(context),
            fontSize: 15,
          ),
        ),
      );
    }
    return ListView(
      padding: EdgeInsets.zero,
      keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
      children: body,
    );
  }

  @override
  Widget build(BuildContext context) {
    final muted = PerchInk.muted.resolveFrom(context);
    final ink = PerchInk.ink.resolveFrom(context);
    final feed = widget.feed;
    return Align(
      alignment: Alignment.centerLeft,
      child: Container(
        width: MediaQuery.sizeOf(context).width * .87,
        constraints: const BoxConstraints(maxWidth: 390),
        decoration: BoxDecoration(
          color: PerchInk.canvas.resolveFrom(context),
          borderRadius: const BorderRadius.horizontal(
            right: Radius.circular(24),
          ),
        ),
        child: SafeArea(
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14),
            child: Column(
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        '会话',
                        style: TextStyle(
                          fontSize: 24,
                          fontWeight: FontWeight.w700,
                          color: ink,
                        ),
                      ),
                    ),
                    PressFeedback(
                      child: CupertinoButton(
                        onPressed: () => Navigator.pop(context),
                        padding: EdgeInsets.zero,
                        child: Icon(
                          CupertinoIcons.xmark_circle_fill,
                          color: muted,
                          semanticLabel: '关闭会话列表',
                        ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                CupertinoSearchTextField(
                  placeholder: '搜索会话或项目',
                  style: TextStyle(color: ink, fontSize: 15),
                  placeholderStyle: TextStyle(color: muted, fontSize: 15),
                  itemColor: muted,
                  backgroundColor: PerchInk.surface.resolveFrom(context),
                  borderRadius: BorderRadius.circular(14),
                  padding: const EdgeInsets.symmetric(
                    vertical: 11,
                    horizontal: 6,
                  ),
                  onChanged: (v) =>
                      setState(() => query = v.trim().toLowerCase()),
                ),
                const SizedBox(height: 12),
                Expanded(
                  child: ListenableBuilder(
                    listenable: feed,
                    builder: (_, _) => Column(
                      children: [
                        Expanded(
                          child: PerchPanel(
                            padding: const EdgeInsets.all(6),
                            child: _sessions(),
                          ),
                        ),
                        const SizedBox(height: 12),
                        SizedBox(
                          width: double.infinity,
                          child: PressFeedback(
                            child: CupertinoButton.filled(
                              borderRadius: BorderRadius.circular(16),
                              onPressed: feed.projects.isEmpty
                                  ? null
                                  : () => Navigator.pop(context, ''),
                              child: const Text('新建会话'),
                            ),
                          ),
                        ),
                        const SizedBox(height: 10),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _NewConversation extends StatefulWidget {
  const _NewConversation(this.projects, this.current);
  final List<RowData> projects;
  final String? current;
  @override
  State<_NewConversation> createState() => _NewConversationState();
}

class _NewConversationState extends State<_NewConversation> {
  late String selected = widget.current ?? widget.projects.first['id'];
  String title = '';
  @override
  Widget build(BuildContext context) => CupertinoAlertDialog(
    title: const Text('新建会话'),
    content: Column(
      children: [
        const SizedBox(height: 12),
        CupertinoTextField(
          placeholder: '会话标题',
          maxLength: 100,
          onChanged: (v) => title = v.trim(),
        ),
        const SizedBox(height: 12),
        const Align(alignment: Alignment.centerLeft, child: Text('选择项目')),
        for (final p in widget.projects)
          CupertinoButton(
            padding: EdgeInsets.zero,
            onPressed: () => setState(() => selected = p['id']),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    p['name'],
                    textAlign: TextAlign.left,
                    overflow: TextOverflow.ellipsis,
                    maxLines: 2,
                    style: const TextStyle(fontSize: 15),
                  ),
                ),
                if (p['id'] == selected)
                  const Icon(CupertinoIcons.check_mark_circled_solid, size: 18),
              ],
            ),
          ),
        const Text('使用电脑上的默认 Agent 和模型。'),
      ],
    ),
    actions: [
      CupertinoDialogAction(
        onPressed: () => Navigator.pop(context),
        child: const Text('取消'),
      ),
      CupertinoDialogAction(
        isDefaultAction: true,
        onPressed: () => Navigator.pop(context, (selected, title)),
        child: const Text('创建'),
      ),
    ],
  );
}
