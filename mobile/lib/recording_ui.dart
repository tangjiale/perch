part of 'main.dart';

const _recordRed = CupertinoDynamicColor.withBrightness(
  color: Color(0xffef434b),
  darkColor: Color(0xffff7075),
);

class _RecordingBar extends StatelessWidget {
  const _RecordingBar({
    required this.rec,
    required this.connected,
    required this.open,
    required this.toggle,
  });
  final Recorder rec;
  final bool connected;
  final VoidCallback? open;
  final VoidCallback toggle;
  @override
  Widget build(BuildContext context) {
    final solid = PerchInk.solid(context);
    if (!rec.active) {
      final tone = PerchInk.accent.resolveFrom(context);
      final dark = PerchInk.dark(context);
      final fg = dark ? const Color(0xff0d222c) : CupertinoColors.white;
      final circle = Container(
        width: 56,
        height: 56,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          color: tone.withValues(alpha: solid ? 1 : .94),
          border: Border.all(
            color: dark ? const Color(0x40ffffff) : const Color(0x55ffffff),
          ),
        ),
        child: Icon(
          CupertinoIcons.mic_fill,
          size: 25,
          color: fg,
          semanticLabel: '新建会议',
        ),
      );
      return PressFeedback(
        child: CupertinoButton(
          key: const ValueKey('new-meeting-fab'),
          onPressed: open,
          padding: EdgeInsets.zero,
          pressedOpacity: .85,
          child: DecoratedBox(
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              boxShadow: solid
                  ? null
                  : [
                      BoxShadow(
                        color: tone.withValues(alpha: dark ? .30 : .28),
                        blurRadius: 16,
                        offset: const Offset(0, 6),
                      ),
                    ],
            ),
            child: ClipOval(
              child: solid
                  ? circle
                  : BackdropFilter(
                      filter: ImageFilter.blur(sigmaX: 16, sigmaY: 16),
                      child: circle,
                    ),
            ),
          ),
        ),
      );
    }
    final color = rec.paused ? PerchInk.orange : _recordRed;
    final tone = color.resolveFrom(context);
    final radius = BorderRadius.circular(36);
    final bar = AnimatedContainer(
      duration: PerchMotion.duration(context),
      curve: PerchMotion.settle,
      decoration: BoxDecoration(
        color: PerchInk.surface
            .resolveFrom(context)
            .withValues(alpha: solid ? 1 : .83),
        border: Border.all(
          color: PerchInk.dark(context)
              ? const Color(0x28ffffff)
              : const Color(0xdfffffff),
        ),
        borderRadius: radius,
      ),
      padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 7),
      child: Row(
        children: [
          Expanded(
            child: PressFeedback(
              child: CupertinoButton(
                onPressed: open,
                padding: EdgeInsets.zero,
                child: Row(
                  children: [
                    AnimatedContainer(
                      duration: PerchMotion.duration(context),
                      curve: PerchMotion.settle,
                      width: 40,
                      height: 40,
                      alignment: Alignment.center,
                      decoration: BoxDecoration(
                        color: tone.withValues(alpha: .12),
                        shape: BoxShape.circle,
                      ),
                      child: Icon(
                        rec.paused
                            ? CupertinoIcons.pause_circle_fill
                            : CupertinoIcons.smallcircle_fill_circle,
                        size: 29,
                        color: tone,
                      ),
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            connected ? '实时转录' : '离线录音',
                            style: TextStyle(
                              color: PerchInk.ink.resolveFrom(context),
                              fontSize: 16,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                          Text(
                            '${rec.paused ? "已暂停 · " : ""}${clock(rec.seconds)}',
                            style: TextStyle(
                              color: PerchInk.muted.resolveFrom(context),
                              fontSize: 13,
                              fontFeatures: const [
                                FontFeature.tabularFigures(),
                              ],
                            ),
                          ),
                        ],
                      ),
                    ),
                    if (MediaQuery.sizeOf(context).width > 360)
                      _Wave(rec, compact: true),
                    const SizedBox(width: 10),
                  ],
                ),
              ),
            ),
          ),
          CupertinoButton(
            padding: EdgeInsets.zero,
            onPressed: toggle,
            child: Icon(
              rec.paused ? CupertinoIcons.play_fill : CupertinoIcons.pause_fill,
              semanticLabel: rec.paused ? '继续录音' : '暂停录音',
            ),
          ),
        ],
      ),
    );
    return DecoratedBox(
      decoration: BoxDecoration(
        borderRadius: radius,
        boxShadow: solid
            ? null
            : const [
                BoxShadow(
                  color: Color(0x1913324a),
                  blurRadius: 14,
                  offset: Offset(0, 3),
                ),
              ],
      ),
      child: ClipRRect(
        borderRadius: radius,
        child: solid
            ? bar
            : BackdropFilter(
                filter: ImageFilter.blur(sigmaX: 16, sigmaY: 16),
                child: bar,
              ),
      ),
    );
  }
}

class _Wave extends StatelessWidget {
  const _Wave(this.rec, {this.compact = false});
  final Recorder rec;
  final bool compact;
  @override
  Widget build(BuildContext context) {
    final motion =
        rec.active && !rec.paused && !MediaQuery.disableAnimationsOf(context);
    final color = (rec.active && !rec.paused ? PerchInk.teal : PerchInk.muted)
        .resolveFrom(context);
    return RepaintBoundary(
      child: SizedBox(
        height: compact ? 30 : 38,
        width: compact ? 64 : double.infinity,
        child: CustomPaint(painter: _SoundBars(rec, motion, color, compact)),
      ),
    );
  }
}

class _SoundBars extends CustomPainter {
  _SoundBars(this.rec, this.live, this.color, this.compact)
    : super(repaint: live ? rec.levels : null);
  final Recorder rec;
  final bool live, compact;
  final Color color;
  @override
  void paint(Canvas canvas, Size size) {
    final count = compact ? 15 : 38;
    final dx = size.width / count;
    final p = Paint()
      ..strokeCap = StrokeCap.round
      ..strokeWidth = (dx * .61).clamp(1.0, 4.0).toDouble();
    final values = rec.levels.value;
    for (int i = 0; i < count; i++) {
      final at = values.length - count + i;
      final level = at < 0 ? 0.0 : values[at];
      final h = level * (size.height - p.strokeWidth) * .48;
      final x = dx * (i + .5);
      p.color = color.withValues(
        alpha: live ? .3 + .7 * i / count : .42 + .58 * level,
      );
      canvas.drawLine(
        Offset(x, size.height / 2 - h),
        Offset(x, size.height / 2 + h + .1),
        p,
      );
    }
  }

  @override
  bool shouldRepaint(_SoundBars old) =>
      old.live != live ||
      old.color != color ||
      old.rec != rec ||
      old.compact != compact;
}

class _RecordingPage extends StatefulWidget {
  const _RecordingPage({
    required this.rec,
    required this.desktop,
    required this.toggle,
    required this.mark,
    required this.finish,
  });
  final Recorder rec;
  final Desktop desktop;
  final VoidCallback toggle, mark, finish;

  @override
  State<_RecordingPage> createState() => _RecordingPageState();
}

class _RecordingPageState extends State<_RecordingPage> {
  Recorder get rec => widget.rec;
  bool _started = false;
  String _title = '';
  int _marks = 0;
  int _elapsed = 0;

  // 结束时 Recorder 会清空当前会话，让本页保留最后一次的会议抬头。
  void _remember() {
    if (rec.active) {
      _started = true;
      _title = rec.meetingTitle;
      _marks = rec.markCount;
      _elapsed = rec.seconds;
    }
  }

  @override
  void initState() {
    super.initState();
    _remember();
    rec.addListener(_changed);
  }

  void _changed() => setState(_remember);

  @override
  void didUpdateWidget(_RecordingPage oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (rec != oldWidget.rec) {
      oldWidget.rec.removeListener(_changed);
      _started = false;
      _title = '';
      _marks = _elapsed = 0;
      _remember();
      rec.addListener(_changed);
    }
  }

  @override
  void dispose() {
    rec.removeListener(_changed);
    super.dispose();
  }

  Widget _meter(BuildContext context, bool compact) {
    final tone = !rec.active
        ? PerchInk.muted
        : rec.paused
        ? PerchInk.orange
        : _recordRed;
    final state = !rec.active
        ? (_started ? '已结束' : '录音未开始')
        : rec.paused
        ? '已暂停'
        : rec.status;
    return PerchPanel(
      padding: EdgeInsets.symmetric(horizontal: 14, vertical: compact ? 6 : 12),
      child: Column(
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  _title.trim().isEmpty ? '会议' : _title,
                  maxLines: compact ? 1 : 2,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: PerchInk.ink.resolveFrom(context),
                    fontSize: 18,
                    fontWeight: FontWeight.w600,
                    height: 1.25,
                  ),
                ),
              ),
              const SizedBox(width: 10),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
                decoration: BoxDecoration(
                  color: PerchInk.orange
                      .resolveFrom(context)
                      .withValues(alpha: .1),
                  borderRadius: BorderRadius.circular(12),
                ),
                child: Reveal(
                  key: ValueKey(_marks),
                  offset: 3,
                  child: _Meta(
                    CupertinoIcons.bookmark_fill,
                    '$_marks 个重点',
                    PerchInk.orange,
                  ),
                ),
              ),
            ],
          ),
          SizedBox(height: compact ? 3 : 8),
          Row(
            children: [
              Expanded(
                flex: 5,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    FittedBox(
                      fit: BoxFit.scaleDown,
                      child: Text(
                        clock(_elapsed),
                        style: TextStyle(
                          color: PerchInk.ink.resolveFrom(context),
                          fontSize: compact ? 22 : 29,
                          fontWeight: FontWeight.w600,
                          letterSpacing: -.35,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
                    ),
                    if (!compact) ...[
                      const SizedBox(height: 2),
                      _Meta(CupertinoIcons.circle_fill, state, tone),
                    ],
                  ],
                ),
              ),
              if (compact)
                Flexible(
                  flex: 3,
                  child: _Meta(CupertinoIcons.circle_fill, state, tone),
                ),
              const SizedBox(width: 14),
              Expanded(flex: 4, child: _Wave(rec)),
            ],
          ),
        ],
      ),
    );
  }

  Widget _key(
    BuildContext context,
    IconData icon,
    String text,
    CupertinoDynamicColor tone,
    VoidCallback? onTap,
    bool compact,
  ) {
    final color = (onTap == null ? PerchInk.muted : tone).resolveFrom(context);
    final button = CupertinoButton(
      padding: EdgeInsets.zero,
      onPressed: onTap,
      child: Flex(
        direction: compact ? Axis.horizontal : Axis.vertical,
        mainAxisSize: MainAxisSize.min,
        children: [
          Container(
            width: compact ? 30 : 46,
            height: compact ? 30 : 46,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: color.withValues(alpha: .12),
            ),
            child: AnimatedSwitcher(
              duration: PerchMotion.duration(context, 150),
              child: Icon(
                icon,
                key: ValueKey(icon),
                size: compact ? 16 : 22,
                color: color,
              ),
            ),
          ),
          const SizedBox(width: 5, height: 5),
          Text(
            text,
            style: TextStyle(
              color: color,
              fontSize: 14,
              fontWeight: FontWeight.w600,
            ),
          ),
        ],
      ),
    );
    return Expanded(
      child: onTap == null ? button : PressFeedback(child: button),
    );
  }

  Widget _controls(BuildContext context, bool compact) {
    if (!rec.active) {
      return CupertinoButton.filled(
        onPressed: () => Navigator.pop(context),
        child: const Text('返回'),
      );
    }
    return Column(
      children: [
        if (!rec.paused) ...[
          const _Meta(CupertinoIcons.lock_fill, '锁屏后继续录音', PerchInk.teal),
          if (rec.lockControls == false)
            Text(
              '系统快捷控制不可用，请回到 App 暂停或结束',
              textAlign: TextAlign.center,
              style: TextStyle(
                fontSize: 12,
                color: PerchInk.muted.resolveFrom(context),
              ),
            ),
          const SizedBox(height: 9),
        ],
        Row(
          children: [
            _key(
              context,
              CupertinoIcons.bookmark_fill,
              '重点',
              PerchInk.orange,
              rec.paused ? null : widget.mark,
              compact,
            ),
            _key(
              context,
              rec.paused ? CupertinoIcons.play_fill : CupertinoIcons.pause_fill,
              rec.paused ? '继续' : '暂停',
              PerchInk.accent,
              widget.toggle,
              compact,
            ),
            _key(
              context,
              CupertinoIcons.stop_fill,
              '结束',
              PerchInk.coral,
              widget.finish,
              compact,
            ),
          ],
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: rec.live,
    builder: (context, _) {
      final paired = widget.desktop.owner?.isNotEmpty == true;
      final online = paired && widget.desktop.connected;
      final title = _started && !rec.active
          ? '会议已结束'
          : online
          ? '实时转录'
          : '离线录音';
      return CupertinoPageScaffold(
        backgroundColor: PerchInk.canvas,
        navigationBar: CupertinoNavigationBar(middle: Text(title)),
        child: SafeArea(
          child: LayoutBuilder(
            builder: (context, size) {
              final compact = size.maxHeight < 420;
              final gap = compact
                  ? 4.0
                  : size.maxHeight < 490
                  ? 6.0
                  : 12.0;
              return Padding(
                padding: EdgeInsets.symmetric(
                  horizontal: size.maxWidth < 360 ? 12 : 16,
                  vertical: gap,
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    _meter(context, compact),
                    SizedBox(height: gap),
                    Expanded(
                      child: LiveCaptionPanel(
                        lines: rec.live.lines,
                        message: rec.live.message,
                        paired: paired,
                        connected: widget.desktop.connected,
                        paused: rec.paused,
                        stoppedStatus: rec.active ? null : rec.status,
                      ),
                    ),
                    SizedBox(height: gap),
                    _controls(context, compact),
                  ],
                ),
              );
            },
          ),
        ),
      );
    },
  );
}

/// 保持时间正序。阅读历史时新字幕只追加在尾部，不改变当前视口的偏移。
class LiveCaptionPanel extends StatefulWidget {
  const LiveCaptionPanel({
    super.key,
    required this.lines,
    required this.message,
    required this.paired,
    required this.connected,
    this.paused = false,
    this.stoppedStatus,
  });

  final List<CaptionLine> lines;
  final String message;
  final bool paired, connected, paused;
  final String? stoppedStatus;
  @override
  State<LiveCaptionPanel> createState() => _LiveCaptionPanelState();
}

class _LiveCaptionPanelState extends State<LiveCaptionPanel> {
  final _scroll = ScrollController(keepScrollOffset: false);
  bool _follow = true, _dragging = false, _queued = false;

  @override
  void didUpdateWidget(LiveCaptionPanel oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.lines.isEmpty) {
      _follow = true;
      _dragging = false;
    }
  }

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  // 最新字幕固定在顶部。布局完成后回到顶部，避免每个字启动一次动画。
  void _pin() {
    if (_queued || !_follow || _dragging) return;
    _queued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _queued = false;
      if (!mounted || !_follow || _dragging || !_scroll.hasClients) return;
      final position = _scroll.position;
      if (position.hasContentDimensions && position.extentBefore > .5) {
        _scroll.jumpTo(0);
      }
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  bool _onScroll(ScrollNotification event) {
    if (event.depth != 0) return false;
    if (event is ScrollStartNotification && event.dragDetails != null) {
      _dragging = true;
    }
    if (event is ScrollEndNotification) _dragging = false;
    if (event is ScrollUpdateNotification || event is ScrollEndNotification) {
      final atTop = event.metrics.extentBefore < 3;
      if (atTop != _follow) setState(() => _follow = atTop);
    }
    return false;
  }

  void _latest() {
    setState(() {
      _dragging = false;
      _follow = true;
    });
    _pin();
  }

  @override
  Widget build(BuildContext context) {
    final lines = widget.lines;
    final online = widget.paired && widget.connected;
    final ended = widget.stoppedStatus != null;
    if (lines.isEmpty && (!online || ended)) {
      return _LocalRecordingState(
        paused: widget.paused,
        paired: widget.paired,
        stoppedStatus: widget.stoppedStatus,
      );
    }
    final speakerHint = !online || ended
        ? null
        : switch (lines.lastOrNull?.speakerStatus) {
            'disabled' => '说话人未开启 · 可在电脑端「会议语音」设置中开启',
            'unavailable' => '说话人模型不可用',
            _ => null,
          };
    final message =
        widget.stoppedStatus ??
        (!widget.paired
            ? '未绑定电脑 · 仅在手机录音'
            : !online
            ? '离线录音 · 恢复连接后自动补传'
            : widget.message);
    final tone = !ended && !online ? PerchInk.orange : PerchInk.accent;
    final color = tone.resolveFrom(context);
    Widget caption(int index) => IndexedSemantics(
      index: index,
      child: _CaptionRow(
        lines[index],
        latest: index == lines.length - 1,
        recognizing: online && !ended && !widget.paused,
        onReveal: _pin,
      ),
    );
    return PerchPanel(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 46),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 14),
              child: Row(
                children: [
                  Icon(
                    ended
                        ? CupertinoIcons.mic_slash
                        : online
                        ? CupertinoIcons.desktopcomputer
                        : CupertinoIcons.mic_fill,
                    color: color,
                    size: 17,
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Padding(
                      padding: const EdgeInsets.symmetric(vertical: 6),
                      child: Text(
                        message,
                        maxLines: 3,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: color,
                          fontSize: 13,
                          height: 1.35,
                          fontWeight: FontWeight.w500,
                        ),
                      ),
                    ),
                  ),
                  if (!_follow && lines.isNotEmpty)
                    CupertinoButton(
                      minimumSize: const Size(44, 44),
                      padding: const EdgeInsets.only(left: 8),
                      onPressed: _latest,
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(
                            CupertinoIcons.arrow_up_circle_fill,
                            size: 16,
                            color: PerchInk.accent.resolveFrom(context),
                          ),
                          const SizedBox(width: 4),
                          Text(
                            '回到最新',
                            style: TextStyle(
                              fontSize: 13,
                              fontWeight: FontWeight.w600,
                              color: PerchInk.accent.resolveFrom(context),
                            ),
                          ),
                        ],
                      ),
                    ),
                ],
              ),
            ),
          ),
          if (speakerHint != null)
            Padding(
              padding: const EdgeInsets.fromLTRB(14, 0, 14, 9),
              child: _Meta(
                CupertinoIcons.person_2_fill,
                speakerHint,
                PerchInk.muted,
              ),
            ),
          Container(
            height: 1 / MediaQuery.devicePixelRatioOf(context),
            color: PerchInk.rule.resolveFrom(context),
          ),
          Expanded(
            child: lines.isEmpty
                ? Center(
                    child: FittedBox(
                      fit: BoxFit.scaleDown,
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          const ColorGlyph(
                            CupertinoIcons.captions_bubble_fill,
                            PerchInk.accent,
                            size: 44,
                          ),
                          const SizedBox(height: 10),
                          Text(
                            '暂无字幕',
                            style: TextStyle(
                              fontSize: 15,
                              color: PerchInk.muted.resolveFrom(context),
                            ),
                          ),
                        ],
                      ),
                    ),
                  )
                : NotificationListener<ScrollMetricsNotification>(
                    onNotification: (_) {
                      _pin();
                      return false;
                    },
                    child: NotificationListener<ScrollNotification>(
                      onNotification: _onScroll,
                      child: CustomScrollView(
                        controller: _scroll,
                        semanticChildCount: lines.length,
                        slivers: [
                          SliverPadding(
                            padding: const EdgeInsets.fromLTRB(15, 8, 15, 12),
                            sliver: SliverList.builder(
                              addSemanticIndexes: false,
                              itemCount: lines.length,
                              itemBuilder: (_, i) =>
                                  caption(lines.length - 1 - i),
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
          ),
        ],
      ),
    );
  }
}

class _LocalRecordingState extends StatelessWidget {
  const _LocalRecordingState({
    required this.paused,
    required this.paired,
    required this.stoppedStatus,
  });

  final bool paused, paired;
  final String? stoppedStatus;

  @override
  Widget build(BuildContext context) {
    final ended = stoppedStatus != null;
    final tone = ended
        ? PerchInk.muted
        : paused
        ? PerchInk.orange
        : PerchInk.teal;
    final title = stoppedStatus ?? (paused ? '录音已暂停' : '正在本机保存录音');
    final hint = paired ? '恢复连接后自动补传至电脑' : '未绑定电脑，配对后可确认转交录音';
    return PerchPanel(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
      child: LayoutBuilder(
        builder: (context, size) {
          final compact = size.maxHeight < 142;
          final icon = Stack(
            alignment: Alignment.bottomRight,
            children: [
              Padding(
                padding: const EdgeInsets.only(right: 4, bottom: 4),
                child: ColorGlyph(
                  CupertinoIcons.waveform,
                  tone,
                  size: compact ? 40 : 58,
                ),
              ),
              DecoratedBox(
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: tone.resolveFrom(context),
                  border: Border.all(
                    color: PerchInk.surface.resolveFrom(context),
                    width: 2,
                  ),
                ),
                child: Padding(
                  padding: const EdgeInsets.all(4),
                  child: Icon(
                    ended
                        ? CupertinoIcons.stop_fill
                        : paused
                        ? CupertinoIcons.pause_fill
                        : CupertinoIcons.tray_arrow_down_fill,
                    color: PerchInk.surface.resolveFrom(context),
                    size: compact ? 11 : 14,
                  ),
                ),
              ),
            ],
          );
          final copy = Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: compact
                ? CrossAxisAlignment.start
                : CrossAxisAlignment.center,
            children: [
              Text(
                title,
                textAlign: compact ? TextAlign.start : TextAlign.center,
                style: TextStyle(
                  fontSize: 16,
                  fontWeight: FontWeight.w600,
                  color: PerchInk.ink.resolveFrom(context),
                ),
              ),
              if (!ended) ...[
                const SizedBox(height: 5),
                Text(
                  hint,
                  textAlign: compact ? TextAlign.start : TextAlign.center,
                  style: TextStyle(
                    fontSize: 13,
                    height: 1.4,
                    color: PerchInk.muted.resolveFrom(context),
                  ),
                ),
              ],
            ],
          );
          return Center(
            child: FittedBox(
              fit: BoxFit.scaleDown,
              child: SizedBox(
                width: size.maxWidth,
                child: compact
                    ? Row(
                        children: [
                          icon,
                          const SizedBox(width: 12),
                          Expanded(child: copy),
                        ],
                      )
                    : Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [icon, const SizedBox(height: 14), copy],
                      ),
              ),
            ),
          );
        },
      ),
    );
  }
}

String? _speakerKey(Object? value) =>
    value is String && value.trim().isNotEmpty ? value : null;

/// 编号仅在本场内使用。桌面本地编号优先，其他来源按首次出现顺序占用空号。
class _SpeakerBook {
  _SpeakerBook(Iterable<String?> keys) {
    final ids = keys.whereType<String>().toSet();
    final used = <int>{};
    for (final id in ids) {
      final number = _localSpeakerNumber(id);
      if (number != null && used.add(number)) {
        _numbers[id] = number;
      }
    }
    var next = 1;
    for (final id in ids) {
      if (_numbers.containsKey(id)) continue;
      while (used.contains(next)) {
        next++;
      }
      _numbers[id] = next++;
    }
  }

  final _numbers = <String, int>{};

  String? displayName(Object? value) {
    final name = _speakerName(value);
    return _numbers.containsKey(name) ? null : name;
  }

  _SpeakerTag describe({String? speaker, String? candidate, Object? name}) =>
      _SpeakerTag.resolve(
        number: _numbers[speaker ?? candidate],
        name: displayName(name),
        pending: speaker == null && candidate != null,
      );
}

final _localSpeaker = RegExp(r'^local-speaker:(\d+)$');
int? _localSpeakerNumber(String? id) {
  if (id == null) return null;
  final match = _localSpeaker.firstMatch(id);
  final number = match == null ? null : int.tryParse(match[1]!);
  return number != null && number > 0 ? number : null;
}

final _speakerIdPattern = RegExp(
  r'^(?:(?:local-speaker|manual-speaker|chunk|part|manual|speaker):|speaker[_-]\d+$|[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12}$)',
  caseSensitive: false,
);
String? _speakerName(Object? value) {
  final name = _speakerKey(value)?.trim();
  return name == null || _speakerIdPattern.hasMatch(name) ? null : name;
}

class _SpeakerTag {
  const _SpeakerTag(this.label, this.tone, this.pending);
  final String label;
  final CupertinoDynamicColor tone;
  final bool pending;
  static const _colors = [
    PerchInk.teal,
    PerchInk.blue,
    PerchInk.violet,
    PerchInk.orange,
    PerchInk.accent,
    PerchInk.coral,
  ];
  factory _SpeakerTag.resolve({
    required int? number,
    required String? name,
    required bool pending,
    bool identifying = false,
  }) {
    if (number == null && name == null) {
      return _SpeakerTag(
        identifying ? '正在区分说话人' : '未知说话人',
        PerchInk.muted,
        pending,
      );
    }
    final color = number == null
        ? PerchInk.teal
        : _colors[(number - 1) % _colors.length];
    return _SpeakerTag(name ?? '说话人 $number', color, pending);
  }
}

class _SpeakerHeading extends StatelessWidget {
  const _SpeakerHeading(
    this.person, {
    this.startMs,
    this.textState,
    this.latest = false,
  });
  final _SpeakerTag person;
  final int? startMs;
  final String? textState;
  final bool latest;

  Widget _badge(
    BuildContext context,
    String label,
    CupertinoDynamicColor tone, {
    IconData? icon,
  }) {
    final color = tone.resolveFrom(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 3),
      decoration: BoxDecoration(
        color: color.withValues(alpha: .10),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (icon != null) ...[
            Icon(icon, color: color, size: 12),
            const SizedBox(width: 4),
          ],
          Flexible(
            child: Text(
              label,
              style: TextStyle(
                fontSize: 12,
                fontWeight: FontWeight.w500,
                color: color,
              ),
            ),
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) => Row(
    children: [
      ColorGlyph(
        person.pending
            ? CupertinoIcons.person_crop_circle
            : CupertinoIcons.person_fill,
        person.tone,
        size: 27,
      ),
      const SizedBox(width: 8),
      Expanded(
        child: Wrap(
          spacing: 8,
          runSpacing: 4,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            Text(
              person.label,
              style: TextStyle(
                color: person.tone.resolveFrom(context),
                fontSize: 14,
                fontWeight: FontWeight.w600,
              ),
            ),
            if (person.pending) _badge(context, '待确认', PerchInk.orange),
            if (startMs != null)
              Text(
                clock(startMs! ~/ 1000),
                style: TextStyle(
                  fontSize: 12,
                  fontWeight: FontWeight.w500,
                  color: (latest ? PerchInk.accent : PerchInk.muted)
                      .resolveFrom(context),
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
              ),
            if (textState != null)
              _badge(
                context,
                textState!,
                PerchInk.accent,
                icon: CupertinoIcons.text_alignleft,
              ),
          ],
        ),
      ),
    ],
  );
}

class _TypewriterCaptionText extends StatefulWidget {
  const _TypewriterCaptionText({
    required this.text,
    required this.style,
    required this.showCaret,
    required this.caretColor,
    required this.onReveal,
  });

  final String text;
  final TextStyle style;
  final bool showCaret;
  final Color caretColor;
  final VoidCallback onReveal;

  @override
  State<_TypewriterCaptionText> createState() => _TypewriterCaptionTextState();
}

class _TypewriterCaptionTextState extends State<_TypewriterCaptionText>
    with SingleTickerProviderStateMixin {
  late String _shown;
  double _budget = 0;
  Duration? _lastElapsed;
  Ticker? _ticker;

  @override
  void initState() {
    super.initState();
    _shown = widget.text.runes.length > 10 ? widget.text : '';
    if (_shown != widget.text) _startTicker();
  }

  @override
  void didUpdateWidget(_TypewriterCaptionText oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.text == _shown) return;
    _startTicker();
  }

  void _startTicker() {
    _ticker ??= createTicker(_onTick);
    if (!_ticker!.isActive) {
      _lastElapsed = null;
      _ticker!.start();
    }
  }

  void _onTick(Duration elapsed) {
    final prev = _lastElapsed ?? elapsed;
    _lastElapsed = elapsed;
    final dtMs = (elapsed - prev).inMicroseconds / 1000.0;
    final step = stepCaptionReveal(_shown, widget.text, dtMs, _budget);
    _budget = step.budget;
    if (step.text != _shown) {
      setState(() => _shown = step.text);
      widget.onReveal();
    }
    if (step.done) {
      _ticker?.stop();
      _lastElapsed = null;
    }
  }

  @override
  void dispose() {
    _ticker?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (!widget.showCaret) {
      return Text(_shown, style: widget.style);
    }
    return Text.rich(
      TextSpan(
        style: widget.style,
        children: [
          TextSpan(text: _shown),
          TextSpan(
            text: '▏',
            style: TextStyle(
              color: widget.caretColor.withValues(alpha: 0.72),
              fontWeight: FontWeight.w400,
            ),
          ),
        ],
      ),
    );
  }
}

class _CaptionRow extends StatelessWidget {
  const _CaptionRow(
    this.line, {
    required this.latest,
    required this.recognizing,
    this.onReveal,
  });
  final CaptionLine line;
  final bool latest, recognizing;
  final VoidCallback? onReveal;

  @override
  Widget build(BuildContext context) {
    // 实时层已经统一编号并补齐姓名。只解析列表按需构建的当前行。
    final speaker = _speakerKey(line.speaker);
    final candidate = _speakerKey(line.speakerCandidate);
    final id = speaker ?? candidate;
    final name = _speakerName(line.speakerName);
    final person = _SpeakerTag.resolve(
      number: _localSpeakerNumber(id),
      name: name == id ? null : name,
      pending:
          line.speakerStatus == 'candidate' ||
          (speaker == null && candidate != null),
      identifying: recognizing && line.speakerStatus == 'identifying',
    );
    final textStyle = TextStyle(
      color: (line.partial ? PerchInk.accent : PerchInk.ink)
          .resolveFrom(context),
      fontSize: 17,
      height: 1.5,
    );
    final animate =
        latest && recognizing && !MediaQuery.disableAnimationsOf(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 9),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _SpeakerHeading(
            person,
            startMs: line.startMs,
            latest: latest,
            textState: line.partial ? (recognizing ? '识别中' : '未定稿') : null,
          ),
          const SizedBox(height: 4),
          Padding(
            padding: const EdgeInsets.only(left: 35),
            child: animate
                ? _TypewriterCaptionText(
                    text: line.text,
                    style: textStyle,
                    showCaret: line.partial && recognizing,
                    caretColor: PerchInk.accent.resolveFrom(context),
                    onReveal: onReveal ?? () {},
                  )
                : Text(line.text, style: textStyle),
          ),
        ],
      ),
    );
  }
}
