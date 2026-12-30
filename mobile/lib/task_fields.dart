part of 'main.dart';

const _reminderTimes = {
  0: '到期时',
  15: '提前 15 分钟',
  60: '提前 1 小时',
  1440: '提前 1 天',
};

class _Options extends StatefulWidget {
  const _Options(this.title, this.values, this.selected);
  final String selected;
  final String title;
  final Map<String, String> values;
  @override
  State<_Options> createState() => _OptionsState();
}

class _OptionsState extends State<_Options> {
  String query = '';
  Widget optionRow(MapEntry<String, String> option) {
    final selected = option.key == widget.selected;
    final accent = PerchInk.accent.resolveFrom(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Semantics(
        selected: selected,
        child: PressFeedback(
          child: PerchPanel(
            child: CupertinoListTile(
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
              leadingSize: 28,
              leading: ColorGlyph(
                widget.title == '时区'
                    ? CupertinoIcons.globe
                    : CupertinoIcons.folder,
                PerchInk.accent,
                size: 28,
              ),
              title: Text(
                option.value,
                maxLines: 3,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  color: selected ? accent : PerchInk.ink.resolveFrom(context),
                  fontWeight: selected ? FontWeight.w600 : FontWeight.w400,
                  fontSize: 16,
                ),
              ),
              trailing: selected
                  ? Icon(CupertinoIcons.check_mark, size: 19, color: accent)
                  : null,
              onTap: () => Navigator.pop(context, option.key),
            ),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final options = widget.values.entries
        .where((v) => v.value.toLowerCase().contains(query))
        .toList();
    return CupertinoPageScaffold(
      backgroundColor: PerchInk.canvas,
      navigationBar: CupertinoNavigationBar(
        backgroundColor: PerchInk.solid(context) ? PerchInk.surface : null,
        middle: Text(widget.title),
      ),
      child: SafeArea(
        child: Column(
          children: [
            Padding(
              padding: const EdgeInsets.all(14),
              child: CupertinoSearchTextField(
                placeholder: '搜索${widget.title}',
                onChanged: (v) =>
                    setState(() => query = v.trim().toLowerCase()),
              ),
            ),
            Expanded(
              child: options.isEmpty
                  ? Center(
                      child: Text(
                        '暂无匹配项',
                        style: TextStyle(
                          color: PerchInk.muted.resolveFrom(context),
                          fontSize: 15,
                        ),
                      ),
                    )
                  : ListView.builder(
                      padding: const EdgeInsets.fromLTRB(14, 0, 14, 16),
                      itemCount: options.length,
                      itemBuilder: (_, i) => optionRow(options[i]),
                    ),
            ),
          ],
        ),
      ),
    );
  }
}

// 滚轮快速经过多个值时只呈现当前值，避免旧文字叠在新日期上。
Widget _fieldFeedback(BuildContext context, String value, Widget child) {
  final duration = PerchMotion.duration(context, 180);
  if (duration == Duration.zero) return child;
  return TweenAnimationBuilder<double>(
    key: ValueKey(value),
    tween: Tween(begin: .97, end: 1),
    duration: duration,
    curve: PerchMotion.spring,
    builder: (_, scale, content) =>
        Transform.scale(scale: scale, child: content),
    child: child,
  );
}

extension _TaskFields on _EditorState {
  bool get taskDisabled => locked || unavailable;
  bool get remind => row['reminder']?['enabled'] == true;
  int get advance => row['reminder']?['advanceMinutes'] ?? 0;
  RowData? get project =>
      projects.where((p) => p['id'] == row['projectId']).firstOrNull;
  bool get creatingExecution =>
      k == 3 && widget.item == null && project?['source'] == 'zentao';
  bool get execution => remote || creatingExecution;
  bool get requireExecutionDates =>
      execution &&
      (creatingExecution ||
          row['schedule'] != null ||
          plan.start != null ||
          plan.end != null);

  Future<void> loadProjects() async {
    try {
      final list = await widget.pc.post('/list', {'kind': 'project'});
      if (!mounted || !sameDesktop) return;
      final values = List<RowData>.from(list as List);
      updateTask(() {
        loadingProjects = false;
        projects = values;
        projectError = false;
        if (creatingExecution) prepareExecution();
      });
    } catch (_) {
      if (mounted) {
        updateTask(() {
          loadingProjects = false;
          projectError = true;
        });
      }
    }
  }

  Future<void> localZone() async {
    try {
      final zone = (await FlutterTimezone.getLocalTimezone()).identifier;
      if (mounted && !plan.edited && TaskPlan.zones.contains(zone)) {
        updateTask(() => plan.zone = zone);
      }
    } catch (_) {
      /* 无系统时区时仍可手选。 */
    }
  }

  Future<String?> select(
    String title,
    Map<String, String> values,
    String selected,
  ) => Navigator.push<String>(
    context,
    CupertinoPageRoute(builder: (_) => _Options(title, values, selected)),
  );

  Future<void> selectProject() async {
    if (projectError) {
      await loadProjects();
      if (!mounted || projectError) return;
    }
    final selected = await select('所属项目', {
      if (!remote) '': '未关联项目',
      for (final p in projects)
        if (!remote ||
            (p['source'] == 'zentao' &&
                (p['id'] == row['projectId'] ||
                    (p['connectionId'] != null &&
                        p['connectionId'] == row['connectionId']))))
          p['id']: '${p["name"]}${p["source"] == "zentao" ? " · 禅道项目" : ""}',
    }, row['projectId'] ?? '');
    if (selected == null || !mounted || taskDisabled || !sameDesktop) return;
    updateTask(() {
      row['projectId'] = selected.isEmpty ? null : selected;
      if (creatingExecution) prepareExecution();
    });
  }

  void prepareExecution() {
    row['status'] = 'todo';
    plan.forExecution();
  }

  Future<void> pickDate(bool isEnd) async {
    final previous = isEnd ? plan.end : plan.start;
    final initial =
        previous ??
        (isEnd && plan.start != null
            ? plan.start!.add(Duration(hours: plan.allDay ? 0 : 1))
            : plan.now);
    final initialDate = DateTime(
      initial.year,
      initial.month,
      initial.day,
      initial.hour,
      initial.minute,
    );
    var candidate = initialDate;
    final label = '${isEnd ? '结束' : '开始'}${plan.allDay ? '日期' : '时间'}';
    final selected = await showCupertinoModalPopup<String>(
      context: context,
      builder: (c) {
        final accent = PerchInk.accent.resolveFrom(c);
        Widget action(String title, [String? result]) => Expanded(
          child: PressFeedback(
            child: CupertinoButton(
              padding: const EdgeInsets.symmetric(vertical: 12),
              onPressed: () => Navigator.pop(c, result),
              child: Text(
                title,
                style: TextStyle(
                  color: result == 'clear'
                      ? PerchInk.muted.resolveFrom(c)
                      : accent,
                  fontWeight: result == 'save'
                      ? FontWeight.w600
                      : FontWeight.w400,
                ),
              ),
            ),
          ),
        );
        // 滚动只更新弹层内的预览，确定后才写入排期。
        Widget picker(BuildContext context, StateSetter refresh) {
          final value = plan.label(candidate);
          return Column(
            children: [
              Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 16,
                  vertical: 4,
                ),
                child: FittedBox(
                  fit: BoxFit.scaleDown,
                  child: _fieldFeedback(
                    context,
                    value,
                    Text(
                      '$label  $value',
                      style: TextStyle(
                        color: accent,
                        fontSize: 16,
                        fontWeight: FontWeight.w600,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ),
                ),
              ),
              Expanded(
                child: CupertinoDatePicker(
                  mode: plan.allDay
                      ? CupertinoDatePickerMode.date
                      : CupertinoDatePickerMode.dateAndTime,
                  use24hFormat: true,
                  initialDateTime: initialDate,
                  selectionOverlayBuilder:
                      (_, {required columnCount, required selectedIndex}) =>
                          CupertinoPickerDefaultSelectionOverlay(
                            background: accent.withValues(alpha: .13),
                            capStartEdge: selectedIndex == 0,
                            capEndEdge: selectedIndex == columnCount - 1,
                          ),
                  onDateTimeChanged: (v) => refresh(() => candidate = v),
                ),
              ),
            ],
          );
        }

        return ClipRRect(
          borderRadius: const BorderRadius.vertical(top: Radius.circular(22)),
          child: ColoredBox(
            color: PerchInk.surface.resolveFrom(c),
            child: SafeArea(
              top: false,
              child: SizedBox(
                height: 316,
                child: Column(
                  children: [
                    Row(
                      children: [
                        action('取消'),
                        if (previous != null)
                          action('清除', 'clear')
                        else
                          const Spacer(),
                        action('确定', 'save'),
                      ],
                    ),
                    Expanded(child: StatefulBuilder(builder: picker)),
                  ],
                ),
              ),
            ),
          ),
        );
      },
    );
    if (!mounted || selected == null || taskDisabled) return;
    final value = selected == 'clear'
        ? null
        : plan.allDay
        ? dateOnly(candidate)
        : wallTime(candidate);
    if (previous == value) return;
    updateTask(() {
      plan.edited = true;
      if (isEnd) {
        plan.end = value;
      } else {
        plan.start = value;
      }
      if (plan.end == null && remind) setReminder(false);
    });
  }

  void setReminder(bool enabled, [int? minutes]) {
    row['reminder'] = {
      'enabled': enabled,
      'advanceMinutes': minutes ?? advance,
    };
  }

  Widget fieldRow(
    String title,
    String value,
    VoidCallback onTap, {
    required IconData icon,
    bool enabled = true,
    bool badge = false,
  }) {
    final interactive = enabled && !taskDisabled;
    final color = PerchInk.accent.resolveFrom(context);
    final label = Text(
      title,
      style: TextStyle(
        color: PerchInk.ink.resolveFrom(context),
        fontSize: 16,
        fontWeight: FontWeight.w500,
      ),
    );
    final detail = Text(
      value,
      maxLines: 2,
      overflow: TextOverflow.ellipsis,
      textAlign: TextAlign.end,
      style: TextStyle(
        color: badge ? color : PerchInk.muted.resolveFrom(context),
        fontSize: badge ? 14 : 15,
        fontFeatures: const [FontFeature.tabularFigures()],
        fontWeight: badge ? FontWeight.w600 : FontWeight.w400,
      ),
    );
    final trailing = _fieldFeedback(
      context,
      value,
      badge
          ? Container(
              decoration: BoxDecoration(
                color: color.withValues(alpha: .11),
                borderRadius: BorderRadius.circular(12),
              ),
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 3),
              child: detail,
            )
          : detail,
    );
    final button = CupertinoButton(
      minimumSize: const Size(44, 48),
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 9),
      onPressed: interactive ? onTap : null,
      child: Row(
        children: [
          ColorGlyph(icon, PerchInk.accent, size: 28),
          const SizedBox(width: 10),
          Expanded(
            child: LayoutBuilder(
              builder: (context, size) {
                if (size.maxWidth <
                    MediaQuery.textScalerOf(context).scale(16) * 13) {
                  return Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [label, const SizedBox(height: 3), trailing],
                  );
                }
                return Row(
                  children: [
                    label,
                    const SizedBox(width: 10),
                    Expanded(
                      child: Align(
                        alignment: Alignment.centerRight,
                        child: trailing,
                      ),
                    ),
                  ],
                );
              },
            ),
          ),
          if (interactive) ...[
            const SizedBox(width: 6),
            const CupertinoListTileChevron(),
          ],
        ],
      ),
    );
    return interactive ? PressFeedback(child: button) : button;
  }

  Widget toggle(
    String title,
    bool value,
    ValueChanged<bool>? change, {
    required IconData icon,
  }) => Padding(
    padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 5),
    child: Row(
      children: [
        ColorGlyph(icon, PerchInk.accent, size: 28),
        const SizedBox(width: 10),
        Expanded(
          child: Text(
            title,
            style: TextStyle(
              fontSize: 16,
              fontWeight: FontWeight.w500,
              color: PerchInk.ink.resolveFrom(context),
            ),
          ),
        ),
        CupertinoSwitch(
          activeTrackColor: PerchInk.accent.resolveFrom(context),
          value: value,
          onChanged: taskDisabled ? null : change,
        ),
      ],
    ),
  );

  Widget taskFields() {
    final unit = plan.allDay ? '日期' : '时间';
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: [
        _detailGroup(context, [
          fieldRow(
            '所属项目',
            loadingProjects
                ? '读取中…'
                : projectError
                ? '加载失败，点此重试'
                : project?['name'] ??
                      (row['projectId'] == null ? '未关联项目' : '原关联项目'),
            selectProject,
            icon: CupertinoIcons.folder,
            enabled: !loadingProjects,
          ),
          fieldRow(
            '任务状态',
            row['closedWithoutCompletion'] == true && row['status'] == 'done'
                ? '已关闭'
                : status[row['status']] ?? '待做',
            () async {
              final v = await pick('任务状态', {
                for (final key in ['todo', 'doing', 'suspended', 'done'])
                  key: status[key]!,
              });
              if (v != null && mounted && v != row['status']) {
                updateTask(() {
                  row['status'] = v;
                  if (row['closedWithoutCompletion'] == true) {
                    row['closedWithoutCompletion'] = false;
                  }
                });
              }
            },
            icon: row['status'] == 'done'
                ? CupertinoIcons.checkmark_circle_fill
                : CupertinoIcons.circle_lefthalf_fill,
            badge: true,
            enabled: !creatingExecution,
          ),
          fieldRow(
            '优先级',
            _priorities[row['priority']] ?? '普通',
            () async {
              final v = await pick('优先级', _priorities);
              if (v != null && mounted) updateTask(() => row['priority'] = v);
            },
            icon: CupertinoIcons.flag,
            badge: true,
          ),
        ]),
        _detailGroup(context, [
          toggle(
            '全天安排',
            plan.allDay,
            execution
                ? null
                : (v) => updateTask(() {
                    plan.allDay = v;
                    plan.start = plan.end = null;
                    plan.edited = true;
                    if (remind) setReminder(false);
                  }),
            icon: CupertinoIcons.sun_max,
          ),
          fieldRow(
            '开始$unit',
            plan.label(plan.start),
            () => pickDate(false),
            icon: CupertinoIcons.calendar,
          ),
          fieldRow(
            '结束$unit',
            plan.label(plan.end),
            () => pickDate(true),
            icon: CupertinoIcons.clock,
          ),
          fieldRow('时区', plan.zone, () async {
            final zone = await select('时区', {
              for (final z in TaskPlan.zones) z: z,
            }, plan.zone);
            if (zone != null && mounted && zone != plan.zone) {
              updateTask(() {
                plan.zone = zone;
                plan.edited = true;
              });
            }
          }, icon: CupertinoIcons.globe),
        ]),
        _detailGroup(context, [
          toggle(
            '到期提醒',
            remind,
            plan.end == null && !remind
                ? null
                : (v) => updateTask(() => setReminder(v)),
            icon: CupertinoIcons.bell,
          ),
          if (remind)
            fieldRow('提醒时间', _reminderTimes[advance] ?? '到期时', () async {
              final v = await pick('提醒时间', {
                for (final e in _reminderTimes.entries)
                  e.key.toString(): e.value,
              });
              if (v != null && mounted) {
                updateTask(() => setReminder(true, int.parse(v)));
              }
            }, icon: CupertinoIcons.timer),
        ]),
      ],
    );
  }
}

const _priorities = {'low': '低', 'normal': '普通', 'high': '高'};
