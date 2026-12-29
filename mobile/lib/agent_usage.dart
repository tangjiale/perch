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
    // 兼容旧桌面返回的全部快照。按连接判断，保留入选连接的其他时间窗口。
    groups.removeWhere((_, rows) => !rows.any((row) => row.usageValue != null));
    for (final rows in groups.values) {
      rows.sort((a, b) => a.rank.compareTo(b.rank));
    }
    return groups.values.toList();
  }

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
                itemCount: groups.length,
                separatorBuilder: (_, _) => const SizedBox(height: 14),
                itemBuilder: (_, index) => _UsagePanel(
                  groups[index],
                  key: ValueKey(groups[index].first.text('connectionId')),
                ),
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
    return agent.isEmpty ? '智能体' : agent;
  }

  String get label {
    final window = text('windowLabel');
    return switch (this['metricKind']) {
      'credits' => '可用积分',
      'daily_spend' => '今日消费',
      'balance' when window.isEmpty => '余额',
      'mcp_quota_percent' when window.isEmpty => 'MCP 额度',
      'quota_used_percent' ||
      'quota_remaining_percent' when window.isEmpty => '额度',
      _ => window.isEmpty ? '用量' : window,
    };
  }
}

String _date(DateTime time) => time.toLocal().toString().substring(0, 16);

class _UsagePanel extends StatelessWidget {
  const _UsagePanel(this.rows, {super.key});
  final List<RowData> rows;

  @override
  Widget build(BuildContext context) {
    var latest = 0;
    for (final row in rows) {
      final ms = row['observedAt'];
      if (ms is int && ms > latest && ms <= 8640000000000000) latest = ms;
    }
    return PerchPanel(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              AgentIcon(rows.first.text('agentType')),
              const SizedBox(width: 10),
              Expanded(
                child: Text(
                  rows.first.name,
                  style: TextStyle(
                    color: PerchInk.ink.resolveFrom(context),
                    fontSize: 18,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
            ],
          ),
          for (final row in rows) _Metric(row),
          if (latest > 0) ...[
            const SizedBox(height: 16),
            ColoredBox(
              color: PerchInk.rule.resolveFrom(context),
              child: const SizedBox(width: double.infinity, height: .5),
            ),
            const SizedBox(height: 10),
            Text(
              '电脑端最近更新 ${_date(DateTime.fromMillisecondsSinceEpoch(latest))}',
              style: TextStyle(
                fontSize: 12,
                fontFeatures: const [FontFeature.tabularFigures()],
                color: PerchInk.muted.resolveFrom(context),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _Metric extends StatelessWidget {
  const _Metric(this.row);
  final RowData row;

  @override
  Widget build(BuildContext context) {
    final kind = row['metricKind'], status = row['status'];
    final value = row.usageValue;
    final unit = row.text('unit');
    final quota =
        kind == 'quota_used_percent' ||
        kind == 'mcp_quota_percent' ||
        kind == 'quota_remaining_percent';
    final remaining =
        kind == 'quota_remaining_percent' || row['direction'] == 'remaining';
    final percent = quota ? value?.clamp(0, 100).round() : null;
    final reset = DateTime.tryParse(row.text('resetAt'));
    final muted = PerchInk.muted.resolveFrom(context);
    var tone = value == null ? muted : PerchInk.ink.resolveFrom(context);
    String amount;
    if (value == null) {
      amount = switch (status) {
        'auth_required' => '需配置密钥',
        'error' => '查询失败',
        _ => '不可用',
      };
    } else if (percent != null) {
      final used = remaining ? 100 - percent : percent;
      tone =
          (used >= 90
                  ? PerchInk.coral
                  : used >= 70
                  ? PerchInk.orange
                  : PerchInk.accent)
              .resolveFrom(context);
      amount = '${remaining ? "剩余" : "已用"} $percent%';
    } else {
      amount = switch (kind) {
        'credits' => value.floor().toString(),
        'daily_spend' when value == 0 => '${unit}0',
        'balance' ||
        'daily_spend' ||
        'estimated_cost' => '$unit${value.toStringAsFixed(2)}',
        _ => '$value$unit',
      };
    }
    final reading = Text(
      status == 'stale' && value != null ? '$amount（已过期）' : amount,
      key: ValueKey(amount),
      style: TextStyle(
        fontSize: value == null ? 15 : 17,
        fontWeight: value == null ? FontWeight.w500 : FontWeight.w600,
        fontFeatures: const [FontFeature.tabularFigures()],
        color: tone,
      ),
    );
    return Padding(
      // 切换窗口、指标或单位时，不沿用上一项的进度。
      key: ValueKey((kind, row.text('windowKey'), unit, remaining)),
      padding: const EdgeInsets.only(top: 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 8,
            runSpacing: 4,
            children: [
              Text(
                row.label,
                style: TextStyle(
                  fontSize: 15,
                  fontWeight: FontWeight.w500,
                  color: PerchInk.ink.resolveFrom(context),
                ),
              ),
              if (value == null) reading else NumberFeedback(child: reading),
            ],
          ),
          if (percent != null) ...[
            const SizedBox(height: 8),
            PerchProgress(percent / 100, tone),
          ],
          if (reset != null) ...[
            const SizedBox(height: 5),
            Text(
              '重置时间 ${_date(reset)}',
              style: TextStyle(
                fontSize: 12,
                color: muted,
                fontFeatures: const [FontFeature.tabularFigures()],
              ),
            ),
          ],
        ],
      ),
    );
  }
}
