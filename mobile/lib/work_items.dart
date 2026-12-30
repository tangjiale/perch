part of 'main.dart';

const _moduleIcons = [
  CupertinoIcons.house_fill,
  CupertinoIcons.waveform,
  CupertinoIcons.ant_fill,
  CupertinoIcons.checkmark_circle_fill,
  CupertinoIcons.lightbulb_fill,
  CupertinoIcons.person_fill,
  CupertinoIcons.bubble_left_bubble_right_fill,
];

class _Shortcuts extends StatelessWidget {
  const _Shortcuts(this.open);
  final ValueChanged<int> open;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Expanded(child: _shortcut(context, 1, CupertinoIcons.mic_fill)),
      const SizedBox(width: 12),
      Expanded(child: _shortcut(context, 2, CupertinoIcons.ant_fill)),
    ],
  );

  Widget _shortcut(BuildContext context, int kind, IconData icon) {
    final compact = MediaQuery.sizeOf(context).width < 370;
    final tone = PerchInk.module(kind).resolveFrom(context);
    final surface = PerchInk.surface.resolveFrom(context);
    final solid = PerchInk.solid(context);
    final dark = PerchInk.dark(context);
    final radius = BorderRadius.circular(18);
    return PressFeedback(
      child: CupertinoButton(
        onPressed: () => open(kind),
        pressedOpacity: .8,
        padding: EdgeInsets.zero,
        child: ClipRRect(
          borderRadius: radius,
          child: BackdropFilter(
            enabled: !solid,
            filter: ImageFilter.blur(sigmaX: 12, sigmaY: 12),
            child: Container(
              decoration: BoxDecoration(
                borderRadius: radius,
                color: surface.withValues(alpha: solid ? 1 : .86),
                border: Border.all(
                  color: dark
                      ? const Color(0x18ffffff)
                      : const Color(0xdfffffff),
                ),
              ),
              padding: EdgeInsets.symmetric(
                horizontal: compact ? 10 : 13,
                vertical: 15,
              ),
              child: Row(
                children: [
                  Container(
                    width: compact ? 32 : 38,
                    height: compact ? 32 : 38,
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      color: tone.withValues(alpha: dark ? .18 : .1),
                    ),
                    child: Icon(icon, size: compact ? 20 : 23, color: tone),
                  ),
                  SizedBox(width: compact ? 7 : 10),
                  Expanded(
                    child: Text(
                      names[kind],
                      style: TextStyle(
                        color: PerchInk.ink.resolveFrom(context),
                        fontWeight: FontWeight.w600,
                        fontSize: 16,
                      ),
                    ),
                  ),
                  if (!compact) const CupertinoListTileChevron(),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _CountBadge extends StatelessWidget {
  const _CountBadge(this.count);
  final int count;

  @override
  Widget build(BuildContext context) {
    final tone = PerchInk.accent.resolveFrom(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
      decoration: BoxDecoration(
        color: tone.withValues(alpha: PerchInk.dark(context) ? .16 : .09),
        borderRadius: BorderRadius.circular(12),
      ),
      child: NumberFeedback(
        child: Text(
          '$count',
          key: ValueKey(count),
          style: TextStyle(
            fontSize: 13,
            fontWeight: FontWeight.w600,
            color: tone,
            fontFeatures: const [FontFeature.tabularFigures()],
          ),
        ),
      ),
    );
  }
}

class _Navigation extends StatelessWidget {
  const _Navigation({
    required this.pages,
    required this.currentIndex,
    required this.onTap,
    required this.height,
  });
  final List<int> pages;
  final int currentIndex;
  final ValueChanged<int> onTap;
  final double height;

  @override
  Widget build(BuildContext context) => Stack(
    children: [
      CupertinoTabBar(
        height: height,
        currentIndex: currentIndex,
        backgroundColor: PerchInk.surface,
        activeColor: PerchInk.accent,
        inactiveColor: PerchInk.muted,
        border: Border(
          top: BorderSide(
            color: PerchInk.rule,
            width: 1 / MediaQuery.devicePixelRatioOf(context),
          ),
        ),
        onTap: onTap,
        items: [
          for (final k in pages)
            BottomNavigationBarItem(
              icon: Icon(switch (k) {
                0 => CupertinoIcons.house,
                3 => CupertinoIcons.checkmark_circle,
                4 => CupertinoIcons.lightbulb,
                6 => CupertinoIcons.bubble_left_bubble_right,
                _ => CupertinoIcons.person,
              }, size: 23),
              activeIcon: TweenAnimationBuilder<double>(
                tween: Tween(
                  begin: MediaQuery.disableAnimationsOf(context) ? 1.0 : .9,
                  end: 1,
                ),
                duration: PerchMotion.duration(context),
                curve: PerchMotion.spring,
                builder: (_, scale, child) =>
                    Transform.scale(scale: scale, child: child),
                child: Icon(_moduleIcons[k], size: 23),
              ),
              label: labels[k],
            ),
        ],
      ),
      Positioned.fill(
        child: IgnorePointer(
          child: AnimatedAlign(
            alignment: AlignmentDirectional(
              2 * currentIndex / (pages.length - 1) - 1,
              -1,
            ),
            duration: PerchMotion.duration(context, 300),
            curve: PerchMotion.spring,
            child: FractionallySizedBox(
              widthFactor: 1 / pages.length,
              child: Center(
                heightFactor: 1,
                child: Container(
                  width: 26,
                  height: 3,
                  decoration: BoxDecoration(
                    color: PerchInk.accent.resolveFrom(context),
                    borderRadius: BorderRadius.circular(2),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    ],
  );
}

String _bugContext(RowData row) => [
  if (row['source'] == 'local')
    '本地'
  else if ((row['remoteId'] ?? '').toString().isNotEmpty)
    '#${row["remoteId"]}',
  if ((row['productName'] ?? '').toString().trim().isNotEmpty)
    row['productName'],
].join(' · ');

// 关联任务删除后，历史转换时间仍然有效。
bool _requirementConverted(RowData row) =>
    row['convertedAt'] != null ||
    (row['taskId'] as String?)?.isNotEmpty == true;

class _WorkItem extends StatelessWidget {
  const _WorkItem({
    required this.kind,
    required this.row,
    required this.onTap,
    required this.showStatus,
  });
  final int kind;
  final RowData row;
  final VoidCallback onTap;
  final bool showStatus;

  String get state => row['status'] ?? '';
  String get info => switch (kind) {
    1 => clock((row['durationMs'] ?? 0) ~/ 1000),
    4 => _requirementConverted(row) ? '已转换' : '待转换',
    3 when state == 'done' && row['closedWithoutCompletion'] == true => '已关闭',
    _ => status[state] ?? '',
  };

  CupertinoDynamicColor get tone => switch (info) {
    '已完成' || '已解决' || '已转换' => PerchInk.teal,
    '已挂起' => PerchInk.orange,
    '已关闭' || '待做' => PerchInk.muted,
    _ => PerchInk.module(kind),
  };

  String get when {
    if (kind == 1 && row['createdAt'] is int) {
      final t = DateTime.fromMillisecondsSinceEpoch(row['createdAt']);
      return '${t.month}月${t.day}日  ${clock(t.hour * 3600 + t.minute * 60).substring(0, 5)}';
    }
    if (kind == 3 && row['schedule'] is RowData) {
      final s = row['schedule'] as RowData;
      final plan = TaskPlan(s, remote: row['source'] == 'zentao');
      final t = plan.end ?? plan.start;
      if (t == null) return '';
      final isEnd = plan.end != null;
      final time = plan.allDay
          ? ''
          : ' ${clock(t.hour * 3600 + t.minute * 60).substring(0, 5)}';
      return '${t.month}月${t.day}日$time${isEnd ? '截止' : '开始'}';
    }
    return '';
  }

  @override
  Widget build(BuildContext context) {
    final date = when;
    final bugContext = kind == 2 ? _bugContext(row) : '';
    final high =
        row['priority'] == 'high' || (kind == 2 && row['priority'] == 1);
    final icon = kind == 3
        ? switch (state) {
            'doing' => CupertinoIcons.circle_lefthalf_fill,
            'done' => CupertinoIcons.checkmark_circle_fill,
            'suspended' => CupertinoIcons.pause_circle_fill,
            _ => CupertinoIcons.circle,
          }
        : _moduleIcons[kind];
    final glyphTone = kind == 3 && state != 'todo'
        ? tone
        : PerchInk.module(kind);
    final title = row['title'] as String?;
    return PressFeedback(
      child: CupertinoButton(
        padding: const EdgeInsets.symmetric(vertical: 13, horizontal: 14),
        pressedOpacity: .72,
        onPressed: onTap,
        child: Row(
          children: [
            SizedBox(
              width: 24,
              child: Icon(
                icon,
                size: kind == 3 ? 21 : 22,
                color: glyphTone.resolveFrom(context),
              ),
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    title == null || title.trim().isEmpty ? '未命名' : title,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 16,
                      fontWeight: FontWeight.w500,
                      height: 1.38,
                      color: PerchInk.ink.resolveFrom(context),
                    ),
                  ),
                  if (date.isNotEmpty || high || bugContext.isNotEmpty)
                    Padding(
                      padding: const EdgeInsets.only(top: 5),
                      child: Wrap(
                        spacing: 9,
                        runSpacing: 4,
                        children: [
                          if (high)
                            const _Meta(
                              CupertinoIcons.flag_fill,
                              '高优先级',
                              PerchInk.orange,
                            ),
                          if (bugContext.isNotEmpty)
                            _Meta(
                              CupertinoIcons.folder,
                              bugContext,
                              PerchInk.muted,
                            ),
                          if (date.isNotEmpty)
                            _Meta(
                              CupertinoIcons.calendar,
                              date,
                              PerchInk.muted,
                            ),
                        ],
                      ),
                    ),
                ],
              ),
            ),
            const SizedBox(width: 8),
            if (showStatus && info.isNotEmpty)
              ConstrainedBox(
                constraints: BoxConstraints(
                  maxWidth: MediaQuery.sizeOf(context).width * .25,
                ),
                child: Text(
                  info,
                  style: TextStyle(
                    color: tone.resolveFrom(context),
                    fontSize: 13,
                    fontWeight: FontWeight.w500,
                    fontFeatures: kind == 1
                        ? const [FontFeature.tabularFigures()]
                        : null,
                  ),
                ),
              ),
            const SizedBox(width: 6),
            const CupertinoListTileChevron(),
          ],
        ),
      ),
    );
  }
}

class _Meta extends StatelessWidget {
  const _Meta(this.icon, this.label, this.color);
  final IconData icon;
  final String label;
  final CupertinoDynamicColor color;
  @override
  Widget build(BuildContext context) => Row(
    mainAxisSize: MainAxisSize.min,
    children: [
      Icon(icon, size: 12, color: color.resolveFrom(context)),
      const SizedBox(width: 4),
      Flexible(
        child: Text(
          label,
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
          style: TextStyle(fontSize: 12, color: color.resolveFrom(context)),
        ),
      ),
    ],
  );
}

class _Empty extends StatelessWidget {
  const _Empty(this.icon, this.text, {this.tone = PerchInk.accent});
  final IconData icon;
  final String text;
  final CupertinoDynamicColor tone;
  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 22),
    child: Column(
      children: [
        ColorGlyph(icon, tone, size: 46),
        const SizedBox(height: 10),
        Text(
          text,
          textAlign: TextAlign.center,
          style: TextStyle(
            fontSize: 15,
            color: PerchInk.muted.resolveFrom(context),
          ),
        ),
      ],
    ),
  );
}
