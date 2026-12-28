part of 'main.dart';

const _moduleIcons = [
  CupertinoIcons.house_fill,
  CupertinoIcons.waveform,
  CupertinoIcons.ant_fill,
  CupertinoIcons.checkmark_square_fill,
  CupertinoIcons.lightbulb_fill,
  CupertinoIcons.person_fill,
  CupertinoIcons.bubble_left_bubble_right_fill,
];

class _Shortcut extends StatelessWidget {
  const _Shortcut(this.kind, this.open);
  final int kind;
  final VoidCallback open;
  @override
  Widget build(BuildContext context) {
    final meeting = kind == 1;
    final tone = PerchInk.module(kind).resolveFrom(context);
    final dark = PerchInk.dark(context);
    return PressFeedback(
      child: CupertinoButton(
        onPressed: open,
        padding: EdgeInsets.zero,
        pressedOpacity: .8,
        child: Container(
          padding: const EdgeInsets.fromLTRB(13, 16, 10, 16),
          decoration: BoxDecoration(
            gradient: LinearGradient(
              begin: Alignment.topLeft,
              end: Alignment.bottomRight,
              colors: meeting
                  ? dark
                        ? const [Color(0xff143c40), Color(0xff163039)]
                        : const [Color(0xffd3f4ee), Color(0xfff1fdfb)]
                  : dark
                  ? const [Color(0xff443039), Color(0xff30272f)]
                  : const [Color(0xffffe1da), Color(0xfffff5f0)],
            ),
            border: Border.all(color: tone.withValues(alpha: .11), width: .75),
            borderRadius: BorderRadius.circular(19),
          ),
          child: Row(
            children: [
              _AppGlyph(
                icon: meeting
                    ? CupertinoIcons.mic_fill
                    : CupertinoIcons.ant_fill,
                kind: kind,
                size: MediaQuery.sizeOf(context).width < 370 ? 33 : 39,
              ),
              const SizedBox(width: 9),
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
              if (MediaQuery.sizeOf(context).width >= 370)
                Icon(CupertinoIcons.chevron_forward, color: tone, size: 13),
            ],
          ),
        ),
      ),
    );
  }
}

// 延续应用图标的倾斜底片和前层高光。
class _AppGlyph extends StatelessWidget {
  const _AppGlyph({required this.kind, required this.icon, required this.size});
  final int kind;
  final IconData icon;
  final double size;
  @override
  Widget build(BuildContext context) {
    final colors = kind == 1
        ? const [Color(0xff38cabc), Color(0xff038577)]
        : const [Color(0xffff9471), Color(0xffe44455)];
    final radius = BorderRadius.circular(size * .30);
    return SizedBox.square(
      dimension: size,
      child: Stack(
        clipBehavior: Clip.none,
        children: [
          Positioned(
            top: -1,
            right: 0,
            bottom: 5,
            left: 5,
            child: Transform.rotate(
              angle: .18,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: colors.first.withValues(alpha: .48),
                  borderRadius: radius,
                ),
              ),
            ),
          ),
          Positioned(
            top: 2,
            left: 0,
            right: 2,
            bottom: 0,
            child: DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topLeft,
                  end: Alignment.bottomRight,
                  colors: colors,
                ),
                borderRadius: radius,
                border: Border.all(color: const Color(0x70ffffff), width: .8),
                boxShadow: [
                  BoxShadow(
                    color: colors.last.withValues(alpha: .22),
                    offset: const Offset(0, 3),
                    blurRadius: 6,
                  ),
                ],
              ),
              child: Icon(icon, size: size * .58, color: CupertinoColors.white),
            ),
          ),
        ],
      ),
    );
  }
}

class _WorkItem extends StatelessWidget {
  const _WorkItem({
    required this.kind,
    required this.row,
    required this.onTap,
    required this.converted,
  });
  final int kind;
  final RowData row;
  final VoidCallback onTap;
  final bool converted;

  String get state => row['status'] ?? '';
  String get info => switch (kind) {
    1 => clock((row['durationMs'] ?? 0) ~/ 1000),
    4 => converted ? '已转任务' : '待评估',
    3 when state == 'done' && row['closedWithoutCompletion'] == true => '已关闭',
    _ => status[state] ?? '',
  };

  CupertinoDynamicColor get tone => switch (info) {
    '已完成' || '已解决' || '已转任务' => PerchInk.teal,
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
    final high =
        row['priority'] == 'high' || (kind == 2 && row['priority'] == 1);
    final icon = kind == 3
        ? switch (state) {
            'doing' => CupertinoIcons.circle_lefthalf_fill,
            'done' => CupertinoIcons.checkmark_circle_fill,
            'suspended' => CupertinoIcons.pause_circle_fill,
            _ => CupertinoIcons.checkmark_square,
          }
        : _moduleIcons[kind];
    final glyphTone = kind == 3 && state != 'todo'
        ? tone
        : PerchInk.module(kind);
    final title = row['title'] as String?;
    return PressFeedback(
      child: CupertinoButton(
        padding: const EdgeInsets.symmetric(vertical: 14, horizontal: 14),
        onPressed: onTap,
        child: Row(
          children: [
            ColorGlyph(icon, glyphTone, size: 36),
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
                      height: 1.32,
                      color: PerchInk.ink.resolveFrom(context),
                    ),
                  ),
                  if (date.isNotEmpty || high)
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
            if (info.isNotEmpty)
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
