import 'dart:async';
import 'package:flutter/cupertino.dart';
import 'package:flutter/services.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
import 'package:url_launcher/url_launcher.dart';
import 'agent_feed.dart';
import 'agent_provider.dart';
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
    if (feed.denied || !widget.pc.connected) _closePanel();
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
        position: Tween(begin: const Offset(-1, 0), end: Offset.zero).animate(
          CurvedAnimation(parent: animation, curve: Curves.easeOutCubic),
        ),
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
      CupertinoButton(
        padding: EdgeInsets.zero,
        onPressed: action,
        child: Icon(icon, semanticLabel: label, size: 23),
      );

  Widget _header() {
    final current = feed.conversations
        .where((c) => c['id'] == feed.selected)
        .firstOrNull;
    final project = feed.projects
        .where((p) => p['id'] == current?['projectId'])
        .firstOrNull;
    final model = feed.detail?['model'] ?? feed.detail?['connection'];
    final subtitle = [if (project != null) project['name'], ?model].join(' · ');
    return Padding(
      padding: const EdgeInsets.fromLTRB(6, 6, 8, 10),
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
                      fontSize: 19,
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
                        fontSize: 12,
                        color: PerchInk.muted.resolveFrom(context),
                      ),
                    ),
                ],
              ),
            ),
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
      return const Center(child: CupertinoActivityIndicator());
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
              CupertinoButton.filled(
                onPressed: feed.writing
                    ? null
                    : unavailable || noProjects
                    ? () => feed.refresh(index: true)
                    : _create,
                child: Text(unavailable || noProjects ? '重新检查' : '新建会话'),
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
      return _empty();
    }
    final status = feed.detail?['runStatus'];
    final waiting = status == 'awaiting_permission';
    final tail =
        feed.active ||
        feed.writing ||
        ['cancelled', 'failed', 'uncertain'].contains(status) ||
        feed.detail?['status'] == 'awaiting_plan_approval';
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
                  ? '正在发送…'
                  : waiting
                  ? '等待在电脑上审批'
                  : feed.active
                  ? '正在回复…'
                  : status == 'failed'
                  ? '这次运行失败，请在电脑端查看详情'
                  : status == 'cancelled'
                  ? '已停止'
                  : status == 'uncertain'
                  ? '结果未确认，请在电脑端核对'
                  : '请在电脑端确认计划';
              return Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if (feed.active) ...[
                    _ReplyHeader(
                      type: feed.detail?['runAgentType'],
                      model: feed.detail?['runModel'],
                    ),
                    const SizedBox(height: 7),
                  ],
                  if (feed.live.isNotEmpty) _Answer(feed.live),
                  Padding(
                    padding: const EdgeInsets.symmetric(vertical: 10),
                    child: Row(
                      children: [
                        if (feed.active && !waiting)
                          const CupertinoActivityIndicator(radius: 7)
                        else
                          Icon(
                            CupertinoIcons.info_circle,
                            size: 16,
                            color: PerchInk.accent.resolveFrom(context),
                          ),
                        const SizedBox(width: 7),
                        Expanded(
                          child: Text(
                            label,
                            style: TextStyle(
                              fontSize: 13,
                              color: PerchInk.muted.resolveFrom(context),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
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
            return _Message(m, key: ValueKey(m['id']));
          },
        ),
        if (away)
          Positioned(
            right: 16,
            bottom: 12,
            child: PerchPanel(
              child: _action(
                CupertinoIcons.arrow_down,
                '回到最新消息',
                () => scroll.animateTo(
                  0,
                  duration: const Duration(milliseconds: 220),
                  curve: Curves.easeOutCubic,
                ),
              ),
            ),
          ),
      ],
    );
  }

  Widget _composer() => Padding(
    padding: const EdgeInsets.fromLTRB(14, 6, 14, 10),
    child: PerchPanel(
      padding: const EdgeInsets.fromLTRB(8, 5, 6, 5),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          Expanded(
            child: CupertinoTextField(
              controller: input,
              readOnly: feed.writing,
              placeholder: '发消息给 Agent',
              decoration: null,
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 12),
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
            builder: (_, value, _) => CupertinoButton(
              padding: EdgeInsets.zero,
              onPressed: !feed.canSend || value.text.trim().isEmpty
                  ? null
                  : () => feed.send(value.text),
              child: const Icon(
                CupertinoIcons.arrow_up_circle_fill,
                size: 36,
                semanticLabel: '发送消息',
              ),
            ),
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

class _ReplyHeader extends StatelessWidget {
  const _ReplyHeader({
    required this.type,
    required this.model,
    this.time,
    this.content,
  });
  final String? type, model, time, content;

  @override
  Widget build(BuildContext context) {
    final muted = PerchInk.muted.resolveFrom(context);
    final label = model?.trim() ?? '';
    return Row(
      children: [
        AgentIcon(type),
        const SizedBox(width: 9),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                agentName(type),
                style: TextStyle(
                  fontSize: 15,
                  fontWeight: FontWeight.w600,
                  color: PerchInk.ink.resolveFrom(context),
                ),
              ),
              Text(
                label.isNotEmpty
                    ? label
                    : time == null
                    ? '正在确认模型'
                    : '模型未记录',
                style: TextStyle(fontSize: 12, color: muted, height: 1.35),
              ),
            ],
          ),
        ),
        if (time != null) ...[
          const SizedBox(width: 8),
          Text(time!, style: TextStyle(fontSize: 12, color: muted)),
        ],
        if (content != null)
          CupertinoButton(
            padding: EdgeInsets.zero,
            sizeStyle: CupertinoButtonSize.small,
            onPressed: () => Clipboard.setData(ClipboardData(text: content!)),
            child: const Icon(
              CupertinoIcons.doc_on_doc,
              size: 16,
              semanticLabel: '复制回复',
            ),
          ),
      ],
    );
  }
}

class _Message extends StatelessWidget {
  const _Message(this.data, {super.key});
  final RowData data;
  @override
  Widget build(BuildContext context) {
    final user = data['role'] == 'user';
    final time = _time(data['createdAt']);
    final content = data['content'] as String;
    return Padding(
      padding: const EdgeInsets.only(bottom: 21),
      child: Column(
        crossAxisAlignment: user
            ? CrossAxisAlignment.end
            : CrossAxisAlignment.start,
        children: [
          if (user)
            Text(
              '我  $time',
              style: TextStyle(
                fontSize: 13,
                color: PerchInk.muted.resolveFrom(context),
              ),
            )
          else
            _ReplyHeader(
              type: data['agentType'],
              model: data['model'],
              time: time,
              content: content,
            ),
          const SizedBox(height: 7),
          if (user)
            Container(
              constraints: BoxConstraints(
                maxWidth: MediaQuery.sizeOf(context).width * .80,
              ),
              decoration: BoxDecoration(
                color: PerchInk.accent.resolveFrom(context),
                borderRadius: const BorderRadius.only(
                  topLeft: Radius.circular(18),
                  topRight: Radius.circular(6),
                  bottomLeft: Radius.circular(18),
                  bottomRight: Radius.circular(18),
                ),
              ),
              padding: const EdgeInsets.symmetric(horizontal: 15, vertical: 11),
              child: Text(
                content,
                style: TextStyle(
                  color: PerchInk.surface.resolveFrom(context),
                  fontSize: 16,
                  height: 1.4,
                ),
              ),
            )
          else
            _Answer(content),
        ],
      ),
    );
  }
}

class _Answer extends StatelessWidget {
  const _Answer(this.text);
  final String text;
  @override
  Widget build(BuildContext context) {
    final ink = PerchInk.ink.resolveFrom(context);
    final accent = PerchInk.accent.resolveFrom(context);
    return MarkdownBody(
      data: text,
      styleSheetTheme: MarkdownStyleSheetBaseTheme.cupertino,
      styleSheet: MarkdownStyleSheet(
        p: TextStyle(color: ink, fontSize: 16, height: 1.52),
        strong: TextStyle(color: ink, fontWeight: FontWeight.w700),
        a: TextStyle(color: accent, decoration: TextDecoration.underline),
        code: TextStyle(
          color: ink,
          fontFamily: 'monospace',
          fontSize: 14,
          backgroundColor: PerchInk.surface.resolveFrom(context),
        ),
        codeblockDecoration: BoxDecoration(
          color: PerchInk.surface.resolveFrom(context),
          borderRadius: BorderRadius.circular(12),
        ),
      ),
      imageBuilder: (_, _, alt) =>
          Text(alt?.isNotEmpty == true ? '[图片 · $alt]' : '[图片]'),
      onTapLink: (_, link, _) async {
        final uri = Uri.tryParse(link ?? '');
        if (uri == null ||
            !['https', 'http'].contains(uri.scheme) ||
            uri.host.isEmpty ||
            uri.userInfo.isNotEmpty) {
          return;
        }
        try {
          await launchUrl(uri, mode: LaunchMode.externalApplication);
        } catch (_) {}
      },
    );
  }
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
  @override
  Widget build(BuildContext context) {
    final muted = PerchInk.muted.resolveFrom(context);
    final ink = PerchInk.ink.resolveFrom(context);
    final accent = PerchInk.accent.resolveFrom(context);
    final feed = widget.feed;
    return Align(
      alignment: Alignment.centerLeft,
      child: FractionallySizedBox(
        widthFactor: .87,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 390),
          child: DecoratedBox(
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
                              fontSize: 26,
                              fontWeight: FontWeight.bold,
                              color: ink,
                            ),
                          ),
                        ),
                        CupertinoButton(
                          onPressed: () => Navigator.pop(context),
                          padding: EdgeInsets.zero,
                          child: const Icon(
                            CupertinoIcons.xmark_circle_fill,
                            semanticLabel: '关闭会话列表',
                          ),
                        ),
                      ],
                    ),
                    CupertinoSearchTextField(
                      placeholder: '搜索会话或项目',
                      onChanged: (v) =>
                          setState(() => query = v.trim().toLowerCase()),
                    ),
                    const SizedBox(height: 10),
                    Expanded(
                      child: ListenableBuilder(
                        listenable: feed,
                        builder: (_, _) {
                          final groups = <String, List<RowData>>{};
                          for (final c in feed.conversations) {
                            (groups[c['projectId']] ??= []).add(c);
                          }
                          final body = <Widget>[];
                          for (final p in feed.projects) {
                            final id = p['id'] as String;
                            final visible = (groups[id] ?? [])
                                .where(
                                  (c) => "${p['name']} ${c['title']}"
                                      .toLowerCase()
                                      .contains(query),
                                )
                                .toList();
                            if (visible.isEmpty) continue;
                            final collapsed =
                                folded.contains(id) && query.isEmpty;
                            body.add(
                              CupertinoButton(
                                padding: EdgeInsets.zero,
                                onPressed: () => setState(() {
                                  if (!folded.remove(id)) folded.add(id);
                                }),
                                child: Row(
                                  children: [
                                    Icon(
                                      collapsed
                                          ? CupertinoIcons.chevron_right
                                          : CupertinoIcons.chevron_down,
                                      size: 13,
                                    ),
                                    const SizedBox(width: 6),
                                    const Icon(CupertinoIcons.folder, size: 18),
                                    const SizedBox(width: 6),
                                    Expanded(
                                      child: Text(
                                        p['name'],
                                        maxLines: 1,
                                        overflow: TextOverflow.ellipsis,
                                        style: TextStyle(
                                          color: ink,
                                          fontSize: 15,
                                          fontWeight: FontWeight.w600,
                                        ),
                                      ),
                                    ),
                                    Text(
                                      '${visible.length}',
                                      style: TextStyle(
                                        color: muted,
                                        fontSize: 13,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                            );
                            if (collapsed) continue;
                            for (final c in visible) {
                              final selected = c['id'] == feed.selected;
                              body.add(
                                CupertinoButton(
                                  color: selected
                                      ? accent.withValues(alpha: .12)
                                      : null,
                                  borderRadius: BorderRadius.circular(12),
                                  padding: const EdgeInsets.symmetric(
                                    horizontal: 10,
                                    vertical: 10,
                                  ),
                                  onPressed: () =>
                                      Navigator.pop(context, c['id']),
                                  child: Row(
                                    children: [
                                      Icon(
                                        c['pinned'] == true
                                            ? CupertinoIcons.pin_fill
                                            : CupertinoIcons.chat_bubble,
                                        size: 16,
                                        color: selected ? accent : muted,
                                      ),
                                      const SizedBox(width: 9),
                                      Expanded(
                                        child: Text(
                                          c['title'],
                                          maxLines: 1,
                                          overflow: TextOverflow.ellipsis,
                                          style: TextStyle(
                                            fontSize: 15,
                                            color: selected ? accent : ink,
                                            fontWeight: selected
                                                ? FontWeight.w600
                                                : FontWeight.normal,
                                          ),
                                        ),
                                      ),
                                      const SizedBox(width: 6),
                                      if ([
                                        'planning',
                                        'implementing',
                                      ].contains(c['status']))
                                        const CupertinoActivityIndicator(
                                          radius: 7,
                                        )
                                      else
                                        Text(
                                          _time(c['updatedAt']),
                                          style: TextStyle(
                                            color: muted,
                                            fontSize: 12,
                                          ),
                                        ),
                                    ],
                                  ),
                                ),
                              );
                            }
                          }
                          if (body.isEmpty) {
                            return Center(
                              child: Text(
                                query.isEmpty ? '暂无会话' : '没有匹配的会话',
                                style: TextStyle(color: muted),
                              ),
                            );
                          }
                          return ListView(
                            keyboardDismissBehavior:
                                ScrollViewKeyboardDismissBehavior.onDrag,
                            children: body,
                          );
                        },
                      ),
                    ),
                    SizedBox(
                      width: double.infinity,
                      child: CupertinoButton.filled(
                        onPressed: feed.projects.isEmpty
                            ? null
                            : () => Navigator.pop(context, ''),
                        child: const Text('新建会话'),
                      ),
                    ),
                    const SizedBox(height: 10),
                  ],
                ),
              ),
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
