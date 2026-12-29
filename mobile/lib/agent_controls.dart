import 'package:flutter/cupertino.dart';
import 'agent_feed.dart';
import 'agent_provider.dart';
import 'desktop.dart';
import 'perch_ui.dart';

const modes = {
  'direct': '直接执行',
  'plan_only': '先规划',
  'plan_and_implement': '规划并实现',
};
const _permissions = {
  'plan': '只读规划',
  'default': '请求批准',
  'acceptEdits': '替我批准',
  'bypassPermissions': '完全访问',
};

class AgentPicker extends StatefulWidget {
  const AgentPicker(this.feed, {super.key});
  final AgentFeed feed;
  @override
  State<AgentPicker> createState() => _AgentPickerState();
}

class _AgentPickerState extends State<AgentPicker> {
  late final models = widget.feed.pc.post('/agent/models', {});
  late final current = widget.feed.detail ?? const <String, dynamic>{};
  late String mode = widget.feed.mode;
  late RowData? selected = widget.feed.selection;
  String query = '';
  @override
  Widget build(BuildContext context) {
    final accent = PerchInk.accent.resolveFrom(context);
    final muted = PerchInk.muted.resolveFrom(context);
    final ink = PerchInk.ink.resolveFrom(context);
    final levels = List<String>.from(selected?['efforts'] ?? []);
    return CupertinoPageScaffold(
      backgroundColor: PerchInk.canvas.resolveFrom(context),
      navigationBar: CupertinoNavigationBar(
        middle: const Text('智能体与模型'),
        trailing: CupertinoButton(
          padding: EdgeInsets.zero,
          onPressed: () => Navigator.pop(context, (selected, mode)),
          child: const Text('完成'),
        ),
      ),
      child: SafeArea(
        child: Padding(
          padding: const EdgeInsets.all(14),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              CupertinoSlidingSegmentedControl<String>(
                groupValue: mode,
                children: {
                  for (final entry in modes.entries)
                    entry.key: Padding(
                      padding: const EdgeInsets.symmetric(vertical: 6),
                      child: Text(
                        entry.value,
                        style: TextStyle(color: ink, fontSize: 13),
                      ),
                    ),
                },
                onValueChanged: (value) {
                  if (value != null) setState(() => mode = value);
                },
              ),
              const SizedBox(height: 12),
              CupertinoSearchTextField(
                placeholder: '搜索 Agent 或模型',
                style: TextStyle(color: ink),
                onChanged: (s) =>
                    setState(() => query = s.trim().toLowerCase()),
              ),
              const SizedBox(height: 12),
              Expanded(
                child: FutureBuilder(
                  future: models,
                  builder: (_, state) {
                    if (state.hasError) {
                      return const Center(child: Text('无法读取模型，请检查电脑连接后重试'));
                    }
                    if (!state.hasData) {
                      return const Center(child: CupertinoActivityIndicator());
                    }
                    final all = List<RowData>.from(state.data as List);
                    final rows = all
                        .where(
                          (m) =>
                              "${agentName(m['agentType'])} ${m['label']} ${m['model']}"
                                  .toLowerCase()
                                  .contains(query),
                        )
                        .toList();
                    if (rows.isEmpty) {
                      return Center(
                        child: Text(
                          all.isEmpty ? '请先在电脑端刷新可用模型' : '没有匹配的模型',
                          style: TextStyle(color: muted),
                        ),
                      );
                    }
                    return ListView.builder(
                      key: ValueKey(query),
                      keyboardDismissBehavior:
                          ScrollViewKeyboardDismissBehavior.onDrag,
                      itemCount: rows.length,
                      itemBuilder: (_, i) {
                        final m = rows[i], source = selected ?? current;
                        final match =
                            source['connection'] == m['connection'] &&
                            source['model'] == m['model'];
                        final efforts = List<String>.from(m['efforts'] ?? []);
                        return CupertinoButton(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 10,
                            vertical: 9,
                          ),
                          color: match ? accent.withValues(alpha: .1) : null,
                          onPressed: () => setState(() {
                            FocusScope.of(context).unfocus();
                            selected = {
                              ...m,
                              'effort': efforts.contains(source['effort'])
                                  ? source['effort']
                                  : efforts.length > 1
                                  ? efforts[1]
                                  : efforts.firstOrNull,
                              'fast':
                                  m['supportsFast'] == true &&
                                  source['fast'] == true,
                            };
                          }),
                          child: Row(
                            children: [
                              AgentIcon(m['agentType']),
                              const SizedBox(width: 10),
                              Expanded(
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    Text(
                                      m['label'] ?? m['model'],
                                      style: TextStyle(
                                        color: ink,
                                        fontSize: 16,
                                        fontWeight: FontWeight.w600,
                                      ),
                                    ),
                                    Text(
                                      agentName(m['agentType']),
                                      style: TextStyle(
                                        color: muted,
                                        fontSize: 13,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                              if (match)
                                Icon(
                                  CupertinoIcons.check_mark_circled_solid,
                                  color: accent,
                                  size: 19,
                                ),
                            ],
                          ),
                        );
                      },
                    );
                  },
                ),
              ),
              if (MediaQuery.viewInsetsOf(context).bottom == 0 &&
                  (levels.isNotEmpty || selected?['supportsFast'] == true))
                PerchPanel(
                  padding: const EdgeInsets.all(12),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      if (levels.isNotEmpty)
                        Text(
                          '推理强度 · ${selected!['effort']}',
                          style: TextStyle(color: ink, fontSize: 14),
                        ),
                      if (levels.length > 1)
                        CupertinoSlider(
                          value: levels
                              .indexOf(selected!['effort'])
                              .clamp(0, levels.length - 1)
                              .toDouble(),
                          max: levels.length - 1.0,
                          divisions: levels.length - 1,
                          onChanged: (v) => setState(
                            () => selected = {
                              ...selected!,
                              'effort': levels[v.round()],
                            },
                          ),
                        ),
                      if (selected?['supportsFast'] == true)
                        Row(
                          children: [
                            Expanded(
                              child: Text('快速模式', style: TextStyle(color: ink)),
                            ),
                            CupertinoSwitch(
                              value: selected!['fast'] == true,
                              onChanged: (v) => setState(
                                () => selected = {...selected!, 'fast': v},
                              ),
                            ),
                          ],
                        ),
                    ],
                  ),
                ),
              const SizedBox(height: 8),
              Text(
                '下次发送时生效 · 电脑权限「${_permissions[current['permissionMode']] ?? '沿用电脑'}」',
                textAlign: TextAlign.center,
                style: TextStyle(fontSize: 12, color: muted),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

Future<String?> agentMenu(
  BuildContext context,
  String title,
  Map<String, String> options, {
  String? destructive,
}) => showCupertinoModalPopup<String>(
  context: context,
  builder: (ctx) => CupertinoActionSheet(
    title: Text(title),
    actions: [
      for (final entry in options.entries)
        CupertinoActionSheetAction(
          isDestructiveAction: entry.key == destructive,
          onPressed: () => Navigator.pop(ctx, entry.key),
          child: Text(entry.value),
        ),
    ],
    cancelButton: CupertinoActionSheetAction(
      onPressed: () => Navigator.pop(ctx),
      child: const Text('取消'),
    ),
  ),
);

Future<void> manageConversation(BuildContext context, AgentFeed feed) async {
  final c = feed.detail!;
  final others = feed.projects.where(
    (p) =>
        p['id'] !=
        feed.conversations
            .where((e) => e['id'] == c['id'])
            .firstOrNull?['projectId'],
  );
  final constraints = List<RowData>.from(c['constraints'] ?? []);
  final op = await agentMenu(context, c['title'], {
    'rename': '重命名',
    'pin': c['pinned'] == true ? '取消置顶' : '置顶会话',
    if (others.isNotEmpty) 'move': '移动到其他项目',
    if (constraints.isNotEmpty)
      'unpinConstraint': '管理硬约束（${constraints.length}）',
    'archive': '归档会话',
  }, destructive: 'archive');
  if (!context.mounted || op == null || c['id'] != feed.selected) return;
  final args = <String, dynamic>{};
  switch (op) {
    case 'rename':
      var title = c['title'] as String;
      final result = await showCupertinoDialog<String>(
        context: context,
        builder: (ctx) => CupertinoAlertDialog(
          title: const Text('重命名会话'),
          content: Padding(
            padding: const EdgeInsets.only(top: 12),
            child: CupertinoTextFormFieldRow(
              initialValue: title,
              autofocus: true,
              maxLength: 100,
              padding: EdgeInsets.zero,
              onChanged: (s) => title = s.trim(),
            ),
          ),
          actions: [
            CupertinoDialogAction(
              onPressed: () => Navigator.pop(ctx),
              child: const Text('取消'),
            ),
            CupertinoDialogAction(
              onPressed: () => Navigator.pop(ctx, title),
              child: const Text('保存'),
            ),
          ],
        ),
      );
      if (result == null || result.isEmpty || result == c['title']) return;
      args['title'] = result;
    case 'pin':
      args['pinned'] = c['pinned'] != true;
    case 'move':
      final id = await agentMenu(context, '将切换会话的工作目录', {
        for (final p in others) p['id']: p['name'],
      });
      if (id == null) return;
      args['projectId'] = id;
    case 'archive':
      if (await agentMenu(context, '归档后可在电脑端恢复', {
            'archive': '确认归档',
          }, destructive: 'archive') ==
          null) {
        return;
      }
    case 'unpinConstraint':
      final id = await agentMenu(context, '选择要取消钉选的约束', {
        for (final p in constraints) p['id']: p['text'],
      });
      if (id == null) return;
      args['constraintId'] = id;
  }
  if (context.mounted) await feed.action(op, c, args);
}

class AgentOverview extends StatefulWidget {
  const AgentOverview(this.feed, {super.key});
  final AgentFeed feed;
  @override
  State<AgentOverview> createState() => _AgentOverviewState();
}

class _AgentOverviewState extends State<AgentOverview> {
  late final result = widget.feed.pc.post('/agent/overview', {
    'id': widget.feed.selected,
  });
  @override
  Widget build(BuildContext context) {
    final ink = PerchInk.ink.resolveFrom(context),
        muted = PerchInk.muted.resolveFrom(context);
    Widget heading(String text) => Padding(
      padding: const EdgeInsets.symmetric(vertical: 12),
      child: Text(
        text,
        style: TextStyle(fontSize: 18, color: ink, fontWeight: FontWeight.bold),
      ),
    );
    Widget line(String text) =>
        Text(text, style: TextStyle(fontSize: 14, color: muted, height: 1.5));
    return CupertinoPageScaffold(
      navigationBar: const CupertinoNavigationBar(middle: Text('会话用量与变更')),
      backgroundColor: PerchInk.canvas.resolveFrom(context),
      child: SafeArea(
        child: FutureBuilder(
          future: result,
          builder: (_, s) {
            if (s.hasError) return const Center(child: Text('暂时无法读取会话详情'));
            if (!s.hasData) {
              return const Center(child: CupertinoActivityIndicator());
            }
            final stats = s.data['stats'], files = s.data['files'];
            final agents = List<RowData>.from(stats['byAgent']);
            final estimated = agents.any((a) => a['source'] == 'estimated');
            const sources = {
              'native_session': '原生会话',
              'run_usage': '运行记录',
              'estimated': '估算',
            };
            return ListView(
              padding: const EdgeInsets.all(16),
              children: [
                heading(
                  '会话用量 · ${stats['totalTokens']} tokens${estimated ? '（含估算）' : ''}',
                ),
                line(
                  "输入 ${stats['totalInputTokens']} · 输出 ${stats['totalOutputTokens']}",
                ),
                if (stats['totalCachedTokens'] != null)
                  line('缓存读取 ${stats['totalCachedTokens']}'),
                line(
                  '当前上下文 ${stats['activeContextTokens']} · 接力开销约 ${stats['handoffOverheadTokens']}',
                ),
                for (final a in agents)
                  Padding(
                    padding: const EdgeInsets.only(top: 10),
                    child: PerchPanel(
                      padding: const EdgeInsets.all(14),
                      child: Row(
                        children: [
                          AgentIcon(a['agentType']),
                          const SizedBox(width: 10),
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  a['displayName'],
                                  style: TextStyle(
                                    color: ink,
                                    fontWeight: FontWeight.w600,
                                  ),
                                ),
                                line(
                                  "${a['runCount']} 轮 · ${a['totalTokens']} tokens · ${sources[a['source']] ?? '来源未知'}",
                                ),
                              ],
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                heading('Git 变更'),
                if (s.data['isGit'] != true)
                  line('当前项目未检测到 Git 仓库')
                else ...[
                  line(
                    "${s.data['branch'] ?? ''} · ${files.length} 个文件   +${s.data['additions']}  −${s.data['deletions']}",
                  ),
                  for (final f in files)
                    Padding(
                      padding: const EdgeInsets.only(top: 12),
                      child: Row(
                        children: [
                          Expanded(
                            child: Text(
                              f['path'],
                              style: TextStyle(fontSize: 14, color: ink),
                            ),
                          ),
                          const SizedBox(width: 8),
                          if (f['binary'] == true)
                            line('二进制文件')
                          else ...[
                            Text(
                              "+${f['additions']}",
                              style: TextStyle(
                                fontSize: 13,
                                color: PerchInk.teal.resolveFrom(context),
                              ),
                            ),
                            Text(
                              "  −${f['deletions']}",
                              style: TextStyle(
                                fontSize: 13,
                                color: PerchInk.orange.resolveFrom(context),
                              ),
                            ),
                          ],
                        ],
                      ),
                    ),
                ],
              ],
            );
          },
        ),
      ),
    );
  }
}
