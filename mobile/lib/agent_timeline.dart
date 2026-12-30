import 'dart:convert';
import 'package:crypto/crypto.dart';
import 'package:flutter/cupertino.dart';
import 'package:flutter/services.dart';
import 'agent_attachment.dart';
import 'agent_controls.dart';
import 'agent_feed.dart';
import 'agent_markdown.dart';
import 'agent_provider.dart';
import 'desktop.dart';
import 'perch_ui.dart';

String _tokens(num n) {
  if (n < 1000) return '$n';
  final million = n >= 999950;
  return (n / (million ? 1000000 : 1000))
          .toStringAsFixed(1)
          .replaceFirst(RegExp(r'\.0$'), '') +
      (million ? 'M' : 'k');
}

String _duration(int ms) {
  if (ms <= 0) return '';
  if (ms < 1000) return '不到 1 秒';
  final s = (ms / 1000).round();
  if (s < 60) return '$s 秒';
  return s % 60 == 0 ? '${s ~/ 60} 分钟' : '${s ~/ 60} 分 ${s % 60} 秒';
}

String _timestamp(int? ms) {
  if (ms == null || ms <= 0) return '';
  final d = DateTime.fromMillisecondsSinceEpoch(ms);
  String pad(int n) => n.toString().padLeft(2, '0');
  final year = d.year == DateTime.now().year ? '' : '${d.year}年';
  return '$year${d.month}月${d.day}日 ${pad(d.hour)}:${pad(d.minute)}';
}

String? _model(RowData message) => [message['modelLabel'], message['model']]
    .whereType<String>()
    .map((s) => s.trim())
    .where((s) => s.isNotEmpty)
    .firstOrNull;

class AgentMessage extends StatelessWidget {
  const AgentMessage(
    this.feed,
    this.data, {
    this.previous,
    this.notice,
    this.latest = false,
    super.key,
  });
  final AgentFeed feed;
  final RowData data;
  final RowData? previous;
  final Widget? notice;
  final bool latest;
  String get content => data['content'] ?? '';
  bool get user => data['role'] == 'user';
  bool get live => notice != null;

  Widget _markdown() => AgentMarkdown(
    content,
    imageBuilder: (src, alt) =>
        _AgentImage(feed, data, src, alt, key: ValueKey(src)),
  );

  Widget? _handoff(BuildContext context) {
    final from = previous;
    if (from == null) return null;
    bool changed(String field) =>
        from[field] != null &&
        data[field] != null &&
        from[field] != data[field];
    if (!changed('connection') && !changed('model')) return null;
    String label(RowData m) => _model(m) ?? agentName(m['agentType']);
    if (from['agentType'] == data['agentType'] &&
        label(from).toLowerCase() == label(data).toLowerCase()) {
      return null;
    }
    final version = data['handoffPlanVersion'] as int?;
    final reason =
        (from['kind'] == 'plan' || from['stage'] == 'planning') &&
            data['stage'] == 'implementing'
        ? (version != null && version > 0 ? '协作实现 · 已附带批准方案 v$version' : '协作实现')
        : '跨模型接力 · 已同步上下文';
    return Padding(
      padding: const EdgeInsets.only(bottom: 10),
      child: Wrap(
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: 4,
        children: [
          Icon(
            CupertinoIcons.arrow_right_arrow_left,
            size: 14,
            color: PerchInk.accent.resolveFrom(context),
          ),
          Text(
            '已从 ${label(from)} 交接至 ${label(data)}（$reason）',
            style: TextStyle(
              fontSize: 12,
              height: 1.5,
              color: PerchInk.muted.resolveFrom(context),
            ),
          ),
        ],
      ),
    );
  }

  Widget _actions(BuildContext context) {
    final muted = PerchInk.muted.resolveFrom(context);
    final time = _timestamp(data['createdAt']);
    final usage = data['usage'] as RowData?;
    final header = [
      agentName(data['agentType']),
      if (time.isNotEmpty) time,
    ].join(' · ');
    final pinned = List<RowData>.from(
      feed.detail?['constraints'] ?? [],
    ).where((p) => p['sourceMsgId'] == data['id']).firstOrNull;
    Widget button(IconData icon, String label, VoidCallback? action) =>
        CupertinoButton(
          minimumSize: const Size(36, 36),
          padding: EdgeInsets.zero,
          onPressed: action,
          child: Icon(icon, color: muted, size: 16, semanticLabel: label),
        );
    return Wrap(
      alignment: user ? WrapAlignment.end : WrapAlignment.start,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        AgentCopyButton(content, user ? '复制消息' : '复制回复'),
        if (user && feed.enhanced)
          button(
            pinned == null ? CupertinoIcons.pin : CupertinoIcons.pin_fill,
            pinned == null ? '钉选为硬约束' : '取消钉选',
            !feed.canSend
                ? null
                : () async {
                    final c = feed.detail!;
                    if (pinned != null) {
                      await feed.action('unpinConstraint', c, {
                        'constraintId': pinned['id'],
                      });
                    } else if (await agentMenu(context, '跨工具接力时会带上这条消息', {
                              'pin': '钉选为硬约束',
                            }) !=
                            null &&
                        context.mounted) {
                      await feed.action('pinConstraint', c, {
                        'messageId': data['id'],
                      });
                    }
                  },
          ),
        if (!user) ...[
          button(
            CupertinoIcons.reply,
            '引用回复',
            feed.writing
                ? null
                : () {
                    final lines = content
                        .trim()
                        .split('\n')
                        .take(3)
                        .map(
                          (s) => '> ${String.fromCharCodes(s.runes.take(120))}',
                        )
                        .join('\n');
                    final draft = feed.memory.drafts[feed.selected] ?? '';
                    feed.insertDraft(
                      '${draft.trim().isEmpty ? '' : '$draft\n\n'}$lines\n\n',
                    );
                  },
          ),
          AgentCopyButton('### $header\n\n$content', '分享回复', share: true),
        ],
        if (time.isNotEmpty)
          Text(time, style: TextStyle(color: muted, fontSize: 12)),
        if (usage != null)
          _UsageButton(usage, user: user)
        else if (!user && data['estimatedTokens'] != null)
          _UsageButton(
            {'total': data['estimatedTokens']},
            user: false,
            estimated: true,
          ),
      ],
    );
  }

  Widget _plan(BuildContext context) {
    final d = feed.detail!;
    final approved =
        d['approvedPlan'] ==
        sha256.convert(utf8.encode(content.trim())).toString();
    final implementingAt = d['latestImplementingAt'] as int?;
    final executed = d.containsKey('latestImplementingAt')
        ? implementingAt != null && implementingAt >= data['createdAt']
        : (d['stage'] == 'implementing' &&
                  (d['startedAt'] ?? 0) >= data['createdAt']) ||
              feed.messages.any(
                (m) => m['seq'] > data['seq'] && m['stage'] == 'implementing',
              );
    final target =
        feed.selection?['label'] ?? d['execModel'] ?? d['model'] ?? '执行模型';
    if (executed || !latest || !feed.canSend || !feed.enhanced) {
      if (!executed && !approved) return const SizedBox.shrink();
      return Align(
        alignment: Alignment.centerLeft,
        child: Padding(
          padding: const EdgeInsets.only(top: 8),
          child: _Badge(executed ? '已批准并交接执行' : '已批准方案', done: true),
        ),
      );
    }
    return Wrap(
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        CupertinoButton(
          sizeStyle: CupertinoButtonSize.small,
          onPressed: () async {
            final ok = await agentMenu(context, '将调用电脑上的 $target，可能修改项目文件。', {
              'run': '确认执行',
            });
            if (ok != null &&
                context.mounted &&
                feed.detail?['revision'] == d['revision']) {
              await feed.approve(data, execute: true, approved: approved);
            }
          },
          child: Text(approved ? '交由 $target 执行' : '批准并交由 $target 执行'),
        ),
        if (!approved)
          CupertinoButton(
            sizeStyle: CupertinoButtonSize.small,
            onPressed: () =>
                feed.approve(data, execute: false, approved: false),
            child: const Text('仅批准方案'),
          )
        else
          const _Badge('已批准方案', done: true),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final ink = PerchInk.ink.resolveFrom(context),
        muted = PerchInk.muted.resolveFrom(context);
    if (data['role'] == 'system') {
      if (data['kind'] == 'compaction') {
        final pre = data['preTokens'], post = data['postTokens'];
        return _Disclosure(
          '上下文已压缩 · ${data['ruleLabel'] ?? '上下文压缩'}${pre != null && post != null ? '  ${_tokens(pre)} → ${_tokens(post)}' : ''}',
          [_markdown()],
        );
      }
      return Padding(
        padding: const EdgeInsets.symmetric(vertical: 12),
        child: _markdown(),
      );
    }
    if (user) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          Container(
            constraints: BoxConstraints(
              maxWidth: MediaQuery.sizeOf(context).width * .84,
            ),
            decoration: BoxDecoration(
              color: PerchInk.accent
                  .resolveFrom(context)
                  .withValues(alpha: PerchInk.dark(context) ? .18 : .11),
              borderRadius: BorderRadius.circular(17),
            ),
            padding: const EdgeInsets.symmetric(horizontal: 15, vertical: 11),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                for (final a in List<RowData>.from(data['attachments'] ?? []))
                  if (a['isImage'] == true)
                    _AgentImage(
                      feed,
                      data,
                      '',
                      a['name'],
                      attachment: a['id'],
                      fallback: AgentFileButton(feed, data, a),
                      key: ValueKey(a['id']),
                    )
                  else
                    AgentFileButton(feed, data, a, key: ValueKey(a['id'])),
                Text(
                  content,
                  style: TextStyle(color: ink, fontSize: 16, height: 1.48),
                ),
              ],
            ),
          ),
          _actions(context),
        ],
      );
    }
    final model = _model(data);
    final start = data['startedAt'] as int?;
    final end = data['endedAt'] as int?;
    final elapsed = start == null || start <= 0
        ? ''
        : _duration(
            live
                ? (feed.detail?['elapsedMs'] ??
                      DateTime.now().millisecondsSinceEpoch - start)
                : (end ?? start) - start,
          );
    final planning =
        data['kind'] == 'plan' || (live && data['stage'] == 'planning');
    final implementing =
        data['stage'] == 'implementing' && feed.detail?['mode'] != 'direct';
    final progress = data['progress'] as RowData?;
    final steps = List<RowData>.from(progress?['steps'] ?? []);
    final thinking = (data['thinking'] as String? ?? '').trim();
    final qs = latest && !live && feed.canSend
        ? _questions(progress, content)
        : const <RowData>[];
    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ?_handoff(context),
          PerchPanel(
            padding: const EdgeInsets.fromLTRB(14, 12, 14, 8),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                _Disclosure(
                  [
                    elapsed.isEmpty
                        ? agentName(data['agentType'])
                        : '工作了 $elapsed',
                    if (steps.isNotEmpty)
                      '${steps.length} 步'
                    else if (thinking.isNotEmpty)
                      '思考过程',
                  ].join(' · '),
                  [
                    if (thinking.isNotEmpty)
                      Text(
                        thinking,
                        style: TextStyle(
                          color: muted,
                          fontSize: 14,
                          height: 1.45,
                        ),
                      ),
                    for (final step in steps) _Step(step, live: live),
                  ],
                  leading: Semantics(
                    label: agentName(data['agentType']),
                    child: SizedBox.square(
                      dimension: 26,
                      child: FittedBox(child: AgentIcon(data['agentType'])),
                    ),
                  ),
                  trailing: [
                    if (model != null || live)
                      Text(
                        model ?? '正在确认模型',
                        style: TextStyle(fontSize: 13, color: muted),
                      ),
                    if (planning)
                      const _Badge('规划方案', planning: true)
                    else if (implementing)
                      const _Badge('协作实现'),
                    if (progress?['compacted'] == true)
                      const _Badge('已自动压缩', done: true),
                  ],
                ),
                if (content.isNotEmpty) ...[
                  const SizedBox(height: 10),
                  _markdown(),
                ],
                if (notice != null) ...[const SizedBox(height: 10), notice!],
                if (data['kind'] == 'plan') _plan(context),
                if (!live) _actions(context),
              ],
            ),
          ),
          if (qs.isNotEmpty) _Choices(qs, feed, key: ValueKey(data['id'])),
        ],
      ),
    );
  }
}

class _UsageButton extends StatelessWidget {
  const _UsageButton(this.usage, {required this.user, this.estimated = false});
  final RowData usage;
  final bool user, estimated;

  @override
  Widget build(BuildContext context) {
    final input = usage['input'] as num? ?? 0;
    final total = usage['total'] as num? ?? 0;
    final cached = usage['cached'] as num?;
    if ((user ? input : total) <= 0) return const SizedBox.shrink();
    final hit = cached == null || input <= 0
        ? null
        : (cached * 100 / input).round().clamp(0, 100);
    final summary = user
        ? '输入 ${_tokens(input)} · 缓存 ${hit == null ? '未知' : '${_tokens(cached!)} ($hit%)'}'
        : '${estimated ? '约 ' : ''}${_tokens(total)} tokens';
    final cost = usage['cost'] as num?;
    return CupertinoButton(
      minimumSize: const Size(0, 34),
      padding: const EdgeInsets.symmetric(horizontal: 4),
      onPressed: () => showCupertinoDialog<void>(
        context: context,
        builder: (ctx) => CupertinoAlertDialog(
          title: const Text('本轮用量'),
          content: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (input > 0) Text('输入 $input tokens'),
              if (cached != null)
                Text('缓存读取 $cached tokens${hit == null ? '' : '（命中 $hit%）'}')
              else if (input > 0)
                const Text('未上报缓存明细'),
              for (final item in const {
                'cacheWrite': '缓存写入',
                'output': '输出',
                'thought': '思考',
              }.entries)
                if ((usage[item.key] ?? 0) > 0)
                  Text('${item.value} ${usage[item.key]} tokens'),
              if (estimated)
                Text('未收到 Agent 用量统计，按回复与思考内容估算约 $total tokens。')
              else if (total > 0)
                Text('合计 $total tokens'),
              if (cost != null) Text('费用 \$${cost.toStringAsFixed(4)}'),
              if (user) const Text('输入包含历史上下文、系统提示和工具调用。'),
            ],
          ),
          actions: [
            CupertinoDialogAction(
              onPressed: () => Navigator.pop(ctx),
              child: const Text('完成'),
            ),
          ],
        ),
      ),
      child: Text(
        summary,
        semanticsLabel: '$summary，查看本轮用量',
        style: TextStyle(
          color: PerchInk.muted.resolveFrom(context),
          fontSize: 12,
        ),
      ),
    );
  }
}

class _Badge extends StatelessWidget {
  const _Badge(this.text, {this.planning = false, this.done = false});
  final String text;
  final bool planning, done;

  @override
  Widget build(BuildContext context) {
    final tone =
        (done
                ? PerchInk.accent
                : planning
                ? PerchInk.blue
                : PerchInk.teal)
            .resolveFrom(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(16),
        color: tone.withValues(alpha: .09),
        border: Border.all(color: tone.withValues(alpha: .2)),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (done) ...[
            Icon(CupertinoIcons.checkmark_circle, size: 14, color: tone),
            const SizedBox(width: 4),
          ],
          Flexible(
            child: Text(
              text,
              style: TextStyle(
                fontSize: 12,
                color: tone,
                fontWeight: FontWeight.w500,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _Step extends StatelessWidget {
  const _Step(this.step, {required this.live});
  final bool live;
  final RowData step;
  @override
  Widget build(BuildContext context) {
    final failed = step['phase'] == 'failed',
        done = step['phase'] == 'completed';
    final color =
        (failed
                ? PerchInk.orange
                : done
                ? PerchInk.teal
                : PerchInk.accent)
            .resolveFrom(context);
    final summary = step['summary'];
    final duration = step['endedAt'] == null || step['startedAt'] == null
        ? ''
        : _duration(step['endedAt'] - step['startedAt']);
    return Row(
      children: [
        Icon(
          failed
              ? CupertinoIcons.exclamationmark_circle
              : done
              ? CupertinoIcons.checkmark_circle
              : CupertinoIcons.ellipsis_circle,
          color: color,
          size: 16,
        ),
        const SizedBox(width: 6),
        Expanded(
          child: summary == null
              ? Text(
                  step['name'],
                  style: TextStyle(color: color, fontSize: 14, height: 1.9),
                )
              : _Disclosure(step['name'], [
                  Text(
                    summary,
                    style: TextStyle(
                      fontSize: 13,
                      color: PerchInk.muted.resolveFrom(context),
                    ),
                  ),
                ]),
        ),
        const SizedBox(width: 5),
        ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 94),
          child: Text(
            failed
                ? '失败'
                : done
                ? (duration.isEmpty ? '完成' : duration)
                : live
                ? '进行中'
                : '未记录结果',
            style: TextStyle(color: color, fontSize: 12),
          ),
        ),
      ],
    );
  }
}

class _Disclosure extends StatefulWidget {
  const _Disclosure(
    this.title,
    this.children, {
    this.leading,
    this.trailing = const [],
  });
  final Widget? leading;
  final List<Widget> trailing;
  final String title;
  final List<Widget> children;
  @override
  State<_Disclosure> createState() => _DisclosureState();
}

class _DisclosureState extends State<_Disclosure> {
  bool open = false;
  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Wrap(
        spacing: 7,
        runSpacing: 4,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          ?widget.leading,
          if (widget.children.isEmpty)
            Text(
              widget.title,
              style: TextStyle(
                color: PerchInk.muted.resolveFrom(context),
                fontSize: 13,
              ),
            )
          else
            Semantics(
              expanded: open,
              child: CupertinoButton(
                padding: EdgeInsets.zero,
                minimumSize: const Size(0, 36),
                onPressed: () => setState(() => open = !open),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Flexible(
                      child: Text(
                        widget.title,
                        style: TextStyle(
                          color: PerchInk.muted.resolveFrom(context),
                          fontSize: 13,
                        ),
                      ),
                    ),
                    const SizedBox(width: 5),
                    Icon(
                      open
                          ? CupertinoIcons.chevron_down
                          : CupertinoIcons.chevron_right,
                      size: 12,
                    ),
                  ],
                ),
              ),
            ),
          ...widget.trailing,
        ],
      ),
      if (open && widget.children.isNotEmpty)
        Container(
          decoration: BoxDecoration(
            color: PerchInk.canvas.resolveFrom(context),
            borderRadius: BorderRadius.circular(12),
          ),
          padding: const EdgeInsets.all(10),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: widget.children,
          ),
        ),
    ],
  );
}

List<RowData> _questions(RowData? progress, String content) {
  final tool = List<RowData>.from(progress?['questions'] ?? []);
  if (tool.isNotEmpty) return tool;
  final result = <RowData>[];
  final intent = RegExp(
    r'请选择|请确认|哪种方案|哪个方案|哪一种|哪一项|更倾向|你希望|采用哪|回复编号|回复选项|选择.*(?:方式|方案|选项|一项|几项)|choose|which option|pick one|select one|select all',
    caseSensitive: false,
  );
  final option = RegExp(r'^(?:[-*]\s+)?(?:方案\s*)?([A-H1-8])[.、)）:：]\s*(.+)$');
  final numberedQuestion = RegExp(r'^\d+[.、)）]\s*.+[?？]');
  bool code = false;
  for (final raw in content.split('\n')) {
    final line = raw.trim();
    if (line.startsWith('```') || line.startsWith('~~~')) {
      code = !code;
      continue;
    }
    if (code || line.isEmpty || line.length > 500) continue;
    final plain = line.replaceAll('**', '');
    final isQuestion = numberedQuestion.hasMatch(plain);
    final m = isQuestion ? null : option.firstMatch(plain);
    if (m != null && result.isNotEmpty && result.last['options'].length < 8) {
      result.last['options'].add(<String, dynamic>{
        'label': '${m[1]}. ${m[2]}',
      });
    } else if ((isQuestion || intent.hasMatch(plain)) && result.length < 6) {
      result.add({
        'title': plain,
        'multi': RegExp('多选|select all', caseSensitive: false).hasMatch(line),
        'options': <RowData>[],
      });
    }
  }
  return result.where((q) => q['options'].length >= 2).toList();
}

class _Choices extends StatefulWidget {
  const _Choices(this.questions, this.feed, {super.key});
  final List<RowData> questions;
  final AgentFeed feed;
  @override
  State<_Choices> createState() => _ChoicesState();
}

class _ChoicesState extends State<_Choices> {
  final picks = <int, Set<String>>{};
  final custom = <int, String>{};
  bool dismissed = false;
  @override
  Widget build(BuildContext context) {
    if (dismissed) return const SizedBox.shrink();
    final qs = widget.questions;
    final answers = <String>[];
    for (final (i, q) in qs.indexed) {
      final values = [
        ...?picks[i],
        if (custom[i]?.isNotEmpty == true) custom[i]!,
      ];
      if (values.isEmpty) continue;
      answers.add(
        qs.length > 1
            ? '${i + 1}. ${q['title']}：${values.join('；')}'
            : values.length > 1
            ? '我选择以下几项：\n- ${values.join('\n- ')}'
            : (picks[i]?.isEmpty ?? true)
            ? values.first
            : '我选择：${values.first}',
      );
    }
    return Padding(
      padding: const EdgeInsets.only(top: 8),
      child: PerchPanel(
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (final (i, q) in qs.indexed) ...[
              Text(
                q['title'],
                style: TextStyle(
                  fontSize: 15,
                  fontWeight: FontWeight.w600,
                  color: PerchInk.ink.resolveFrom(context),
                ),
              ),
              for (final option in List<RowData>.from(q['options']))
                CupertinoButton(
                  padding: EdgeInsets.zero,
                  onPressed: () => setState(() {
                    final set = picks[i] ??= <String>{};
                    final label = option['label'] as String;
                    if (!set.remove(label)) {
                      if (q['multi'] != true) set.clear();
                      set.add(label);
                    }
                  }),
                  child: Row(
                    children: [
                      Icon(
                        picks[i]?.contains(option['label']) == true
                            ? CupertinoIcons.checkmark_circle_fill
                            : CupertinoIcons.circle,
                        size: 18,
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              option['label'],
                              style: const TextStyle(fontSize: 14),
                            ),
                            if (option['recommended'] == true)
                              Text(
                                '推荐',
                                style: TextStyle(
                                  fontSize: 12,
                                  color: PerchInk.teal.resolveFrom(context),
                                ),
                              ),
                            if ((option['description'] as String?)
                                    ?.isNotEmpty ==
                                true)
                              Text(
                                option['description'],
                                style: TextStyle(
                                  fontSize: 13,
                                  color: PerchInk.muted.resolveFrom(context),
                                ),
                              ),
                          ],
                        ),
                      ),
                    ],
                  ),
                ),
              CupertinoTextField(
                placeholder: '其他回答或补充说明',
                maxLines: 2,
                minLines: 1,
                onChanged: (s) => setState(() => custom[i] = s.trim()),
              ),
              const SizedBox(height: 10),
            ],
            Row(
              mainAxisAlignment: MainAxisAlignment.end,
              children: [
                CupertinoButton(
                  onPressed: () => setState(() => dismissed = true),
                  child: const Text('收起'),
                ),
                CupertinoButton.filled(
                  sizeStyle: CupertinoButtonSize.small,
                  onPressed: answers.isEmpty
                      ? null
                      : () => widget.feed.send(
                          answers.join('\n'),
                          fromComposer: false,
                        ),
                  child: const Text('提交回答'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

class _AgentImage extends StatefulWidget {
  const _AgentImage(
    this.feed,
    this.message,
    this.source,
    this.alt, {
    this.attachment,
    this.fallback,
    super.key,
  });
  final AgentFeed feed;
  final RowData message;
  final String source;
  final String? alt, attachment;
  final Widget? fallback;
  @override
  State<_AgentImage> createState() => _AgentImageState();
}

class _AgentImageState extends State<_AgentImage> {
  late final id = widget.feed.selected;
  Future<Uint8List> _load() async {
    if (widget.source.startsWith('data:image/') &&
        widget.source.length < 8000000) {
      return UriData.parse(widget.source).contentAsBytes();
    }
    final response = await widget.feed.pc.post('/agent/image', {
      'id': id,
      'messageId': widget.message['id'],
      if (widget.attachment != null)
        'attachment': widget.attachment
      else
        'source': widget.source,
    });
    return base64Decode(response['bytes']);
  }

  late final image = _load();
  @override
  Widget build(BuildContext context) {
    final alt = widget.alt;
    final placeholder =
        widget.fallback ??
        Text(alt == null || alt.isEmpty ? '[图片]' : '[图片 · $alt]');
    if (!widget.feed.enhanced ||
        widget.message['id'] == null ||
        widget.source.startsWith('//') ||
        (Uri.tryParse(widget.source)?.hasScheme == true &&
            !widget.source.startsWith('data:image/') &&
            !widget.source.startsWith('file:'))) {
      return placeholder;
    }
    return FutureBuilder(
      future: image,
      builder: (context, s) {
        if (s.hasError) return placeholder;
        if (!s.hasData) return const CupertinoActivityIndicator();
        return CupertinoButton(
          padding: EdgeInsets.zero,
          onPressed: () => showCupertinoModalPopup<void>(
            context: context,
            builder: (ctx) => SafeArea(
              child: Stack(
                alignment: Alignment.center,
                children: [
                  Positioned.fill(
                    child: InteractiveViewer(
                      maxScale: 5,
                      child: Image.memory(
                        s.data!,
                        fit: BoxFit.contain,
                        cacheWidth: 1800,
                      ),
                    ),
                  ),
                  Positioned(
                    right: 12,
                    top: 12,
                    child: CupertinoButton(
                      onPressed: () => Navigator.pop(ctx),
                      child: const Icon(
                        CupertinoIcons.xmark_circle_fill,
                        size: 32,
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
          child: ClipRRect(
            borderRadius: BorderRadius.circular(10),
            child: Image.memory(
              s.data!,
              cacheWidth: 720,
              height: 160,
              fit: BoxFit.contain,
              semanticLabel: alt,
              errorBuilder: (_, _, _) => placeholder,
            ),
          ),
        );
      },
    );
  }
}
