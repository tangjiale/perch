import 'package:flutter/cupertino.dart';

import 'agent_provider.dart';
import 'desktop.dart';
import 'perch_ui.dart';

class AgentUsagePage extends StatefulWidget {
  const AgentUsagePage({super.key, required this.pc});

  final Desktop pc;

  @override
  State<AgentUsagePage> createState() => _AgentUsagePageState();
}

class _AgentUsagePageState extends State<AgentUsagePage> {
  List<List<RowData>>? _groups;
  bool _busy = false;
  bool _detailed = false, _remaining = false;
  String? _expanded;
  int _request = 0;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void didUpdateWidget(AgentUsagePage oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.pc != oldWidget.pc) {
      _groups = null;
      _expanded = null;
      _load();
    }
  }

  Future<void> _load() async {
    final request = ++_request;
    setState(() => _busy = true);
    List<List<RowData>>? groups;
    try {
      // 只重读电脑快照，不能触发供应商查询或在手机端推算用量。
      groups = _group(await widget.pc.post('/agent/usage', {}));
    } catch (_) {
      // 不展示底层连接错误或响应详情。
      groups = null;
    }
    if (!mounted || request != _request) return;
    setState(() {
      _busy = false;
      _groups = groups;
      if (groups?.any((g) => g.first.text('connectionId') == _expanded) !=
          true) {
        _expanded = null;
      }
    });
  }

  List<List<RowData>> _group(dynamic result) {
    if (result is! List) throw const FormatException();
    final groups = <String, List<RowData>>{};
    for (final row in result) {
      if (row is! RowData ||
          row.text('connectionId').isEmpty ||
          row.text('metricKind').isEmpty) {
        throw const FormatException();
      }
      (groups[row.text('connectionId')] ??= []).add(row);
    }
    // 桌面已校验执行器路径并按连接排序。旧快照仍需按连接判断可用性。
    groups.removeWhere((_, rows) {
      final c = rows.first;
      return c['enabled'] == false ||
          c['visibleInBar'] == false ||
          (c['kind'] == 'executor' &&
              c.containsKey('resolvedPath') &&
              c.text('resolvedPath').isEmpty) ||
          !rows.any((row) => row.usageValue != null);
    });
    // Dart 的 List.sort 不保证同优先级的相对顺序，沿用电脑端顺序打破平局。
    return groups.values.map((rows) {
      final sorted = rows.indexed.toList()
        ..sort((a, b) {
          final order = a.$2.rank.compareTo(b.$2.rank);
          return order == 0 ? a.$1.compareTo(b.$1) : order;
        });
      return sorted.map((e) => e.$2).toList();
    }).toList();
  }

  Widget _options() => Wrap(
    alignment: WrapAlignment.spaceBetween,
    spacing: 8,
    runSpacing: 8,
    children: [
      CupertinoSlidingSegmentedControl<bool>(
        groupValue: _detailed,
        children: const {true: Text('详细'), false: Text('精简')},
        onValueChanged: (value) => setState(() {
          _detailed = value ?? _detailed;
          _expanded = null;
        }),
      ),
      CupertinoSlidingSegmentedControl<bool>(
        groupValue: _remaining,
        children: const {true: Text('剩余'), false: Text('已用')},
        onValueChanged: (value) =>
            setState(() => _remaining = value ?? _remaining),
      ),
    ],
  );

  @override
  Widget build(BuildContext context) {
    final groups = _groups;
    return CupertinoPageScaffold(
      backgroundColor: PerchInk.canvas.resolveFrom(context),
      navigationBar: CupertinoNavigationBar(
        backgroundColor: PerchInk.canvas.resolveFrom(context),
        border: null,
        middle: const Text('智能体用量'),
        trailing: _busy
            ? CupertinoActivityIndicator(
                animating: !MediaQuery.disableAnimationsOf(context),
              )
            : PressFeedback(
                child: CupertinoButton(
                  padding: EdgeInsets.zero,
                  onPressed: _load,
                  child: const Text('刷新'),
                ),
              ),
      ),
      child: SafeArea(
        child: groups == null || groups.isEmpty
            ? Center(
                child: Padding(
                  padding: const EdgeInsets.all(24),
                  child: Text(
                    _busy
                        ? '正在读取电脑端用量…'
                        : groups == null
                        ? '无法读取用量，请检查电脑连接后刷新。'
                        : '暂无已连接且可读取用量的智能体',
                    textAlign: TextAlign.center,
                    style: TextStyle(
                      color: PerchInk.muted.resolveFrom(context),
                    ),
                  ),
                ),
              )
            : ListView.separated(
                padding: const EdgeInsets.all(16),
                itemCount: groups.length + 1,
                separatorBuilder: (_, _) => const SizedBox(height: 14),
                itemBuilder: (_, index) {
                  if (index == 0) return _options();
                  final rows = groups[index - 1];
                  final id = rows.first.text('connectionId');
                  return _UsagePanel(
                    rows,
                    key: ValueKey(id),
                    detailed: _detailed,
                    remaining: _remaining,
                    expanded: _expanded == id,
                    onToggle: () =>
                        setState(() => _expanded = _expanded == id ? null : id),
                  );
                },
              ),
      ),
    );
  }
}

extension _Usage on RowData {
  num? get usageValue {
    final raw = this['value'];
    if (raw is! num || !raw.isFinite) return null;
    return switch (this['status']) {
      'unavailable' || 'auth_required' || 'error' => null,
      _ => raw,
    };
  }

  String text(String key) =>
      this[key] is String ? (this[key] as String).trim() : '';

  int get rank => switch (text('windowKey').toLowerCase()) {
    'gemini-5h' => 1,
    'gemini-weekly' => 2,
    'primary' => 3,
    'secondary' || 'weekly' => 4,
    'monthly' => 5,
    'mcp' => 6,
    '3p-5h' => 7,
    '3p-weekly' => 8,
    _ => switch (this['metricKind']) {
      'balance' => 9,
      'credits' => 10,
      'daily_spend' => 11,
      _ => 20,
    },
  };

  String get name {
    final agent = text('agentType');
    if (agent == 'deepseek_api') return 'DeepSeek';
    final display = text('displayName');
    if (display.isNotEmpty) return display;
    return agent.isEmpty ? '智能体' : agentName(agent);
  }

  String get account {
    final label = text('accountLabel');
    if (label.isNotEmpty) return label;
    return switch (text('kind')) {
      'usage_only' => '仅用量订阅',
      'executor' => '系统默认',
      _ => '',
    };
  }

  bool get quota =>
      this['metricKind'] == 'quota_used_percent' ||
      this['metricKind'] == 'mcp_quota_percent';

  String get money {
    final value = this['value'] as num;
    final zero = this['metricKind'] == 'daily_spend' && value == 0;
    return "${text('unit')}${zero ? '0' : value.toStringAsFixed(2)}";
  }

  DateTime? get reset => DateTime.tryParse(text('resetAt'));
}

String _relative(int ms, DateTime now) {
  final diff = Duration(milliseconds: now.millisecondsSinceEpoch - ms);
  if (diff.inMinutes < 1) return '刚刚';
  if (diff.inHours < 1) return '${diff.inMinutes}分钟前';
  if (diff.inDays < 1) return '${diff.inHours}小时前';
  return '${diff.inDays}天前';
}

String _countdown(DateTime? reset, DateTime now, {bool suffix = false}) {
  if (reset == null) return '';
  final minutes = (reset.difference(now).inMilliseconds / 60000).round();
  if (minutes <= 0) return '即将重置';
  final hours = minutes ~/ 60;
  final time = [
    if (hours >= 24) '${hours ~/ 24}天',
    if (hours % 24 != 0) '${hours % 24}小时',
    if (hours < 24 && minutes % 60 != 0) '${minutes % 60}分钟',
  ].join(' ');
  return suffix ? '$time后重置' : time;
}

// 与 UsageBar 一样，摘要仅使用最新的额度，详情仍可查看有数值的过期窗口。
class _UsagePanel extends StatelessWidget {
  const _UsagePanel(
    this.rows, {
    super.key,
    required this.detailed,
    required this.remaining,
    required this.expanded,
    required this.onToggle,
  });
  final List<RowData> rows;
  final bool detailed, remaining, expanded;
  final VoidCallback onToggle;

  @override
  Widget build(BuildContext context) {
    final conn = rows.first;
    final now = DateTime.now();
    final muted = TextStyle(
      fontSize: 13,
      color: PerchInk.muted.resolveFrom(context),
    );
    final quotas = <RowData>[],
        credits = <RowData>[],
        balances = <RowData>[],
        daily = <RowData>[];
    RowData? primary;
    DateTime? earliest;
    var latest = 0;
    for (final row in rows) {
      final ms = row['observedAt'];
      if (ms is int && ms > latest && ms <= 8640000000000000) latest = ms;
      // 桌面仅对额度另查状态，积分、余额和今日消费按有限数值展示。
      final raw = row['value'];
      if (raw is! num || !raw.isFinite) continue;
      if (row.quota && row.usageValue != null) {
        quotas.add(row);
        if (row['status'] == 'fresh' &&
            (primary == null || raw > primary.usageValue!)) {
          primary = row;
        }
        final reset = row.reset;
        if (reset != null && (earliest == null || reset.isBefore(earliest))) {
          earliest = reset;
        }
      } else {
        switch (row['metricKind']) {
          case 'credits':
            credits.add(row);
          case 'balance':
            balances.add(row);
          case 'daily_spend':
            daily.add(row);
        }
      }
    }
    final showMetrics = detailed || expanded;
    final reset = _countdown(earliest, now, suffix: true);
    final label = primary?.text('windowLabel') ?? '';
    final meta = [
      _countdown(primary?.reset, now),
      if (label.contains('Gemini'))
        'Gemini'
      else if (label.contains('Claude/GPT'))
        'Claude/GPT',
    ].where((s) => s.isNotEmpty).join(' ');
    final secondary = primary?['metricKind'] == 'mcp_quota_percent'
        ? 'MCP'
        : credits.isNotEmpty
        ? "${(credits.first['value'] as num).floor()} 积分"
        : '';
    return PerchPanel(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Semantics(
            expanded: expanded,
            hint: expanded ? '收起用量详情' : '展开用量详情',
            child: PressFeedback(
              child: CupertinoButton(
                padding: EdgeInsets.zero,
                onPressed: onToggle,
                child: Row(
                  children: [
                    AgentIcon(conn.text('agentType')),
                    const SizedBox(width: 10),
                    Expanded(
                      child: showMetrics
                          ? Text(
                              conn.name,
                              style: TextStyle(
                                color: PerchInk.ink.resolveFrom(context),
                                fontSize: 17,
                                fontWeight: FontWeight.w600,
                              ),
                            )
                          : _Metric(
                              conn.name,
                              quota: primary,
                              remaining: remaining,
                              secondary: secondary,
                              compact: true,
                              reset: meta,
                              amount: balances.isNotEmpty
                                  ? balances.first.money
                                  : daily.isNotEmpty
                                  ? '${daily.first.money} 今日'
                                  : '--',
                            ),
                    ),
                    const SizedBox(width: 8),
                    AnimatedRotation(
                      turns: expanded ? .25 : 0,
                      curve: PerchMotion.spring,
                      duration: PerchMotion.duration(context),
                      child: Icon(
                        CupertinoIcons.chevron_right,
                        size: 14,
                        color: muted.color,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
          if (expanded)
            Wrap(
              alignment: WrapAlignment.spaceBetween,
              spacing: 8,
              runSpacing: 4,
              children: [
                if (conn.account.isNotEmpty) Text(conn.account, style: muted),
                if (latest > 0)
                  Text('更新于 ${_relative(latest, now)}', style: muted),
              ],
            )
          else if (detailed && reset.isNotEmpty)
            Text(reset, style: muted),
          if (showMetrics) ...[
            for (final row in quotas)
              _Metric(
                row.text('windowLabel'),
                quota: row,
                remaining: remaining,
                reset: expanded ? _countdown(row.reset, now, suffix: true) : '',
              ),
            for (final row in credits)
              _Metric(
                expanded ? '积分' : '',
                amount: "可用积分 ${(row['value'] as num).floor()}",
              ),
            for (final row in balances)
              _Metric(
                expanded ? row.text('windowLabel') : '',
                amount: row.money,
              ),
            if (expanded &&
                conn['agentType'] == 'opencode_go' &&
                balances.isEmpty) ...[
              const _Metric('Zen 余额', amount: '不可用'),
              Text('此用量响应中不包含余额', style: muted),
            ],
            for (final row in daily)
              _Metric(expanded ? '今日消费' : '今日', amount: row.money),
          ],
        ],
      ),
    );
  }
}

class _Metric extends StatelessWidget {
  const _Metric(
    this.label, {
    this.amount = '',
    this.quota,
    this.remaining = false,
    this.secondary = '',
    this.reset = '',
    this.compact = false,
  });

  final String label, amount, secondary, reset;
  final RowData? quota;
  final bool remaining, compact;

  @override
  Widget build(BuildContext context) {
    final row = quota;
    int? percent;
    var tone = PerchInk.ink.resolveFrom(context);
    var reading = amount;
    if (row != null) {
      // 精简视图先取主窗口整数值，详细视图先换算再舍入。
      final raw = row.usageValue!;
      final used = (compact ? raw.round() : raw).clamp(0, 100);
      percent = (remaining ? 100 - used : used).round();
      final pressure = remaining ? 100 - percent : percent;
      tone =
          (pressure >= 90
                  ? PerchInk.coral
                  : pressure >= 70
                  ? PerchInk.orange
                  : PerchInk.accent)
              .resolveFrom(context);
      reading = secondary.isEmpty ? '$percent%' : '$percent% $secondary';
    }
    return Padding(
      key: ValueKey((row?['metricKind'], row?['windowKey'])),
      padding: EdgeInsets.only(top: compact ? 0 : 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 8,
            runSpacing: 4,
            children: [
              if (label.isNotEmpty)
                Text(
                  label,
                  style: TextStyle(
                    fontSize: compact ? 17 : 15,
                    fontWeight: compact ? FontWeight.w600 : FontWeight.w500,
                    color: PerchInk.ink.resolveFrom(context),
                  ),
                ),
              NumberFeedback(
                child: Text(
                  reading,
                  key: ValueKey(reading),
                  style: TextStyle(
                    fontSize: 16,
                    fontWeight: FontWeight.w600,
                    fontFeatures: const [FontFeature.tabularFigures()],
                    color: tone,
                  ),
                ),
              ),
            ],
          ),
          if (percent != null) ...[
            const SizedBox(height: 7),
            PerchProgress(percent == 1 ? .02 : percent / 100, tone),
          ],
          if (reset.isNotEmpty) ...[
            const SizedBox(height: 5),
            Text(
              reset,
              style: TextStyle(
                fontSize: 13,
                color: PerchInk.muted.resolveFrom(context),
              ),
            ),
          ],
        ],
      ),
    );
  }
}
