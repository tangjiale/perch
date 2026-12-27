import 'dart:async';
import 'dart:convert';
import 'package:audioplayers/audioplayers.dart';
import 'dart:ui' show ImageFilter;
import 'package:flutter/cupertino.dart';
import 'package:mobile_scanner/mobile_scanner.dart';
import 'desktop.dart';
import 'updates.dart';
import 'recorder.dart';
part 'editor.dart';
part 'playback.dart';

void main() => runApp(const Perch());
const kinds = ['today', 'meeting', 'bug', 'task', 'requirement'];
const names = ['今天', '会议助手', 'BUG 修复', '我的任务', '需求池'];
const labels = ['今日', '会议', 'BUG', '任务', '需求'];
const icons = [
  CupertinoIcons.house_fill,
  CupertinoIcons.mic_fill,
  CupertinoIcons.exclamationmark_circle_fill,
  CupertinoIcons.checkmark_square_fill,
  CupertinoIcons.lightbulb_fill,
];
const tones = [
  CupertinoColors.systemBlue,
  CupertinoColors.systemTeal,
  CupertinoColors.systemRed,
  CupertinoColors.systemBlue,
  CupertinoColors.systemPurple,
];
const status = {
  'todo': '待办',
  'doing': '进行中',
  'done': '已完成',
  'suspended': '已暂停',
  'active': '待解决',
  'resolved': '已解决',
  'closed': '已关闭',
};
String clock(int n) => [
  n ~/ 3600,
  n ~/ 60 % 60,
  n % 60,
].map((x) => x.toString().padLeft(2, '0')).join(':');

class Perch extends StatefulWidget {
  const Perch({super.key});
  @override
  State<Perch> createState() => _PerchState();
}

class _PerchState extends State<Perch> {
  Brightness? mode = Brightness.light;
  bool changed = false;
  @override
  void initState() {
    super.initState();
    unawaited(restoreMode());
  }

  Future<void> restoreMode() async {
    try {
      final name = await Desktop.storage.read(key: 'appearance');
      if (mounted && !changed && name != null) {
        setState(
          () => mode = switch (name) {
            'system' => null,
            'dark' => Brightness.dark,
            _ => Brightness.light,
          },
        );
      }
    } catch (_) {
      /* 无法读取偏好时仍可打开应用。 */
    }
  }

  void setMode(Brightness? next) {
    changed = true;
    setState(() => mode = next);
    unawaited(
      Desktop.storage
          .write(key: 'appearance', value: next?.name ?? 'system')
          .catchError((Object _) {}),
    );
  }

  @override
  Widget build(BuildContext context) => CupertinoApp(
    debugShowCheckedModeBanner: false,
    title: '栖点',
    theme: CupertinoThemeData(
      brightness: mode,
      primaryColor: CupertinoColors.activeBlue,
      scaffoldBackgroundColor: CupertinoColors.systemGroupedBackground,
    ),
    home: Workbench(mode: mode, change: setMode),
  );
}

Future<bool> confirm(BuildContext context, String title, String detail) async =>
    await showCupertinoDialog<bool>(
      context: context,
      builder: (ctx) => CupertinoAlertDialog(
        title: Text(title),
        content: Text(detail),
        actions: [
          CupertinoDialogAction(
            onPressed: () => Navigator.pop(ctx, false),
            child: const Text('取消'),
          ),
          CupertinoDialogAction(
            isDestructiveAction: true,
            onPressed: () => Navigator.pop(ctx, true),
            child: const Text('确认'),
          ),
        ],
      ),
    ) ??
    false;
Widget glass(BuildContext context, Widget child) => DecoratedBox(
  decoration: BoxDecoration(
    borderRadius: BorderRadius.circular(40),
    boxShadow: const [
      BoxShadow(color: Color(0x15000022), blurRadius: 15, offset: Offset(0, 4)),
    ],
  ),
  child: ClipRRect(
    borderRadius: BorderRadius.circular(40),
    child: BackdropFilter(
      filter: ImageFilter.blur(sigmaX: 18, sigmaY: 18),
      child: Container(
        decoration: BoxDecoration(
          color: CupertinoDynamicColor.resolve(
            CupertinoColors.secondarySystemGroupedBackground,
            context,
          ).withValues(alpha: MediaQuery.highContrastOf(context) ? 1 : .87),
          borderRadius: BorderRadius.circular(40),
          border: Border.all(color: const Color(0x55ffffff)),
        ),
        padding: const EdgeInsets.all(5),
        child: child,
      ),
    ),
  ),
);

class Workbench extends StatefulWidget {
  const Workbench({
    super.key,
    required this.mode,
    required this.change,
    this.desktop,
    this.recorder,
  });
  final Desktop? desktop;
  final Recorder? recorder;
  final Brightness? mode;
  final ValueChanged<Brightness?> change;
  @override
  State<Workbench> createState() => _WorkbenchState();
}

class _WorkbenchState extends State<Workbench> with WidgetsBindingObserver {
  late final pc = widget.desktop ?? Desktop();
  late final Recorder rec;
  final updates = AppUpdates();

  Future<void> openUpdates() async {
    if (rec.active) {
      setState(() => notice = '请先结束录音，再更新应用');
      return;
    }
    unawaited(updates.check(automatic: true));
    await Navigator.push<void>(
      context,
      CupertinoPageRoute(
        builder: (_) =>
            UpdatePage(updates, () => mounted && !background && !rec.active),
      ),
    );
  }

  final data = <int, List<RowData>>{};
  int tab = 0;
  String query = '', notice = '';
  bool running = false, polling = false, expanded = false;
  Timer? timer;
  bool refreshPending = false, background = false;
  String syncNotice = '', uploadNotice = '';
  bool transferring = false, sending = false;
  Future<void> sendAudio(String owner, {bool confirm = false}) async {
    if (rec.pending == 0 ||
        transferring ||
        (sending && !confirm) ||
        pc.owner != owner ||
        !pc.connected) {
      return;
    }
    if (confirm) {
      setState(() => transferring = true);
    } else {
      sending = true;
    }
    try {
      await rec.sync(owner, pc.post, confirm: confirm);
      if (mounted && pc.owner == owner && uploadNotice.isNotEmpty) {
        setState(() => uploadNotice = '');
      }
    } catch (_) {
      if (mounted && pc.owner == owner) {
        setState(() => uploadNotice = '录音仍保存在本机，等待恢复同步');
      }
    } finally {
      if (!confirm) sending = false;
      if (mounted) {
        if (confirm) setState(() => transferring = false);
        if (!pc.connected) setState(data.clear);
      }
    }
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    background = state != AppLifecycleState.resumed;
    if (!background) {
      unawaited(poll(refresh: true));
      if (!rec.active) unawaited(updates.check(automatic: true));
    }
  }

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    rec = widget.recorder ?? Recorder();
    unawaited(updates.check(automatic: true));
    unawaited(init());
    timer = Timer.periodic(const Duration(seconds: 6), (_) => poll());
  }

  Future<void> init() async {
    try {
      await Future.wait([pc.init(), rec.init()]);
    } catch (_) {
      if (mounted) setState(() => notice = '无法初始化安全存储或录音，请检查设备权限');
    }
    await poll();
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    timer?.cancel();
    updates.dispose();
    rec.dispose();
    super.dispose();
  }

  Future<void> poll({bool refresh = false}) async {
    if (!mounted || running) return;
    if (polling) {
      // 轮询中切页、保存或下拉刷新时，合并后补查最后选中的页面。
      refreshPending |= refresh;
      return;
    }
    if (pc.owner == null || (pc.revoked && !refresh)) return;
    polling = true;
    try {
      if (!pc.connected) await pc.connect();
      if (!mounted || !pc.connected) return;
      final owner = pc.owner!;
      unawaited(sendAudio(owner));
      if (background) return;
      final page = tab;
      final failed = <String>[];
      for (final k in page == 0 ? [3, 2, 4, 1] : [page]) {
        if (!mounted || tab != page || !pc.connected || pc.owner != owner) {
          break;
        }
        try {
          final rows = await pc.post('/list', {'kind': kinds[k]});
          if (!mounted || pc.owner != owner || !pc.connected) return;
          data[k] = List<RowData>.from(rows as List);
        } catch (_) {
          if (!pc.connected || pc.owner != owner) return;
          failed.add(names[k]);
        }
      }
      if (page == tab) {
        syncNotice = failed.isEmpty ? '' : '${failed.join("、")}同步未完成，请刷新重试';
      }
    } catch (_) {
      syncNotice = '连接异常，请重试';
    } finally {
      polling = false;
      if (!pc.connected) {
        data.clear();
        if (mounted && editing) {
          Navigator.of(context).popUntil((route) => route.isFirst);
        }
      }
      if (mounted) setState(() {});
      if (refreshPending) {
        refreshPending = false;
        unawaited(poll(refresh: true));
      }
    }
  }

  Future<void> act(Future<void> Function() fn) async {
    if (!mounted || running) return;
    setState(() {
      running = true;
      notice = '';
    });
    try {
      await fn();
    } catch (_) {
      notice = '操作未确认，请检查权限与连接，刷新后核对结果';
    } finally {
      if (mounted) {
        setState(() => running = false);
        unawaited(poll(refresh: true));
      }
    }
  }

  Future<void> device() async {
    if (running) return;
    detailRequest++;
    final result = await showCupertinoModalPopup<String>(
      context: context,
      builder: (ctx) => CupertinoActionSheet(
        title: Text(
          pc.owner == null
              ? '连接栖点桌面端'
              : pc.connected
              ? '电脑已连接'
              : pc.revoked
              ? '电脑已撤销授权'
              : '电脑离线',
        ),
        message: Text(
          pc.owner == null ? '电脑端打开「设置 → 移动端连接」生成二维码' : pc.deviceLabel,
        ),
        actions: [
          if (pc.owner == null)
            CupertinoActionSheetAction(
              onPressed: () => Navigator.pop(ctx, 'scan'),
              child: const Text('扫码绑定电脑'),
            ),
          if (pc.owner != null)
            CupertinoActionSheetAction(
              onPressed: () => Navigator.pop(ctx, 'retry'),
              child: const Text('重新连接'),
            ),
          if (pc.owner != null && !rec.active)
            CupertinoActionSheetAction(
              isDestructiveAction: true,
              onPressed: () => Navigator.pop(ctx, 'forget'),
              child: const Text('解除绑定'),
            ),
          CupertinoActionSheetAction(
            onPressed: () => Navigator.pop(ctx, 'updates'),
            child: ListenableBuilder(
              listenable: updates,
              builder: (_, child) => Text(
                updates.version.isEmpty
                    ? '版本与更新'
                    : '版本与更新 · ${updates.version}',
              ),
            ),
          ),
          for (final b in [Brightness.light, Brightness.dark, null])
            CupertinoActionSheetAction(
              onPressed: () {
                widget.change(b);
                Navigator.pop(ctx);
              },
              child: Text(
                '${b == widget.mode ? "✓ " : ""}${b == null
                    ? "跟随系统"
                    : b == Brightness.dark
                    ? "深色"
                    : "浅色"}',
              ),
            ),
        ],
        cancelButton: CupertinoActionSheetAction(
          onPressed: () => Navigator.pop(ctx),
          child: const Text('取消'),
        ),
      ),
    );
    if (!mounted || result == null) return;
    if (result == 'updates') {
      await openUpdates();
    } else if (result == 'scan') {
      final raw = await Navigator.push<String>(
        context,
        CupertinoPageRoute(builder: (_) => const Scan()),
      );
      if (raw != null && mounted) {
        await act(() async {
          setState(() => notice = '请在电脑端确认配对');
          await pc.pair(raw);
          notice = '';
        });
      }
    } else if (result == 'forget') {
      if (await confirm(context, '解除绑定？', '未上传的录音会保留。请同时在原电脑撤销设备授权。')) {
        await act(() async {
          await rec.unbind();
          await pc.forget();
          data.clear();
          syncNotice = uploadNotice = query = "";
        });
      }
    } else if (pc.connected) {
      await act(pc.connect);
    } else {
      await poll(refresh: true);
    }
  }

  Future<void> record() async {
    detailRequest++;
    if (!rec.active) await act(() => rec.start(pc.owner));
    if (!mounted || !rec.active) return;
    await Navigator.push(
      context,
      CupertinoPageRoute(
        builder: (ctx) => CupertinoPageScaffold(
          navigationBar: const CupertinoNavigationBar(middle: Text('会议录音')),
          child: SafeArea(
            child: AnimatedBuilder(
              animation: rec,
              builder: (_, _) => ListView(
                padding: const EdgeInsets.all(24),
                children: [
                  const SizedBox(height: 60),
                  Icon(
                    CupertinoIcons.waveform,
                    size: 78,
                    color: rec.paused
                        ? CupertinoColors.systemGrey
                        : CupertinoColors.systemRed,
                  ),
                  Text(
                    clock(rec.seconds),
                    textAlign: TextAlign.center,
                    style: const TextStyle(
                      fontSize: 46,
                      fontWeight: FontWeight.w500,
                    ),
                  ),
                  Text(rec.status, textAlign: TextAlign.center),
                  const SizedBox(height: 35),
                  if (!rec.active)
                    CupertinoButton.filled(
                      onPressed: () => Navigator.pop(ctx),
                      child: const Text('返回'),
                    )
                  else
                    glass(
                      ctx,
                      Row(
                        mainAxisAlignment: MainAxisAlignment.spaceAround,
                        children: [
                          pause(),
                          CupertinoButton(
                            padding: EdgeInsets.zero,
                            onPressed: rec.paused ? null : () => act(rec.mark),
                            child: const Text('重点'),
                          ),
                          CupertinoButton(
                            padding: EdgeInsets.zero,
                            onPressed: () async {
                              if (await confirm(
                                ctx,
                                '结束录音？',
                                '保存到手机，电脑连接后自动同步。',
                              )) {
                                await act(rec.stop);
                                if (ctx.mounted && !rec.active) {
                                  Navigator.pop(ctx);
                                }
                              }
                            },
                            child: const Text(
                              '结束',
                              style: TextStyle(
                                color: CupertinoColors.systemRed,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
                  if (rec.active && !pc.connected)
                    const Padding(
                      padding: EdgeInsets.all(18),
                      child: Text(
                        '离线录音 · 恢复连接后自动补传',
                        textAlign: TextAlign.center,
                      ),
                    ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget pause() => CupertinoButton(
    padding: EdgeInsets.zero,
    onPressed: () => act(rec.paused ? rec.resume : rec.pause),
    child: Icon(
      rec.paused ? CupertinoIcons.play_fill : CupertinoIcons.pause_fill,
    ),
  );
  bool editing = false;
  int detailRequest = 0;
  Future<void> edit(int k, [RowData? item]) async {
    if (!pc.connected || editing || running) return;
    final request = ++detailRequest;
    final owner = pc.owner;
    if (item != null && (k == 1 || k == 4)) {
      try {
        item =
            await pc.post('/get', {'kind': kinds[k], 'id': item['id']})
                as RowData;
      } catch (_) {
        if (mounted && request == detailRequest) {
          setState(() {
            notice = '无法读取最新详情，请刷新';
            if (!pc.connected) data.clear();
          });
        }
        return;
      }
      if (!mounted ||
          request != detailRequest ||
          !pc.connected ||
          pc.owner != owner ||
          ModalRoute.of(context)?.isCurrent != true) {
        return;
      }
    }
    editing = true;
    final changed = await Navigator.push<bool>(
      context,
      CupertinoPageRoute(
        builder: (_) => Editor(pc: pc, k: k, item: item, recording: rec.active),
      ),
    );
    editing = false;
    if (changed == true || !pc.connected) await poll(refresh: true);
  }

  bool converted(RowData row) =>
      row['convertedAt'] != null ||
      (row['taskId'] as String?)?.isNotEmpty == true;

  Widget tile(int k, RowData row) {
    final info = k == 1
        ? clock((row['durationMs'] ?? 0) ~/ 1000)
        : k == 4
        ? (converted(row) ? '已转任务' : '待评估')
        : status[row['status']] ?? '';
    return CupertinoListTile(
      padding: const EdgeInsets.symmetric(horizontal: 15, vertical: 12),
      leadingSize: 35,
      leading: Container(
        decoration: BoxDecoration(
          color: tones[k],
          borderRadius: BorderRadius.circular(10),
        ),
        child: Center(
          child: Icon(icons[k], color: CupertinoColors.white, size: 22),
        ),
      ),
      title: Text(row['title'] ?? '未命名'),
      subtitle: Text(row['source'] == 'zentao' ? '禅道' : names[k]),
      additionalInfo: Text(info),
      trailing: const CupertinoListTileChevron(),
      onTap: () => edit(k, row),
    );
  }

  Widget group(List<Widget> rows) => CupertinoListSection.insetGrouped(
    margin: const EdgeInsets.symmetric(vertical: 8),
    children: rows,
  );
  Widget heading(String text) => Padding(
    padding: const EdgeInsets.only(top: 17, left: 4),
    child: Text(
      text,
      style: const TextStyle(fontSize: 21, fontWeight: FontWeight.bold),
    ),
  );
  @override
  Widget build(BuildContext context) => CupertinoPageScaffold(
    child: SafeArea(
      child: AnimatedBuilder(
        animation: rec,
        builder: (context, _) {
          final now = DateTime.now();
          final todo = [
            for (final k in [3, 2, 4])
              for (final row in data[k] ?? <RowData>[])
                if (!['done', 'resolved', 'closed'].contains(row['status']) &&
                    (k != 4 || !converted(row)))
                  (k, row),
          ];
          final rows = (data[tab] ?? [])
              .where(
                (r) => ['title', 'notes', 'steps', 'description'].any(
                  (key) => (r[key] ?? '').toString().toLowerCase().contains(
                    query.toLowerCase(),
                  ),
                ),
              )
              .toList();
          final show = tab <= 1 || rec.active;
          return Stack(
            children: [
              Positioned.fill(
                child: CustomScrollView(
                  key: ValueKey(tab),
                  slivers: [
                    CupertinoSliverRefreshControl(
                      onRefresh: () => poll(refresh: true),
                    ),
                    SliverPadding(
                      padding: EdgeInsets.fromLTRB(
                        18,
                        16,
                        18,
                        show ? 172 : 100,
                      ),
                      sliver: SliverList.list(
                        children: [
                          Row(
                            children: [
                              Expanded(
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    if (tab == 0)
                                      Text(
                                        '${now.month}月${now.day}日 星期${"一二三四五六日"[now.weekday - 1]}',
                                        style: const TextStyle(
                                          fontSize: 14,
                                          color: CupertinoColors.secondaryLabel,
                                        ),
                                      ),
                                    Text(
                                      names[tab],
                                      style: const TextStyle(
                                        fontSize: 32,
                                        fontWeight: FontWeight.bold,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                              glass(
                                context,
                                CupertinoButton(
                                  padding: const EdgeInsets.symmetric(
                                    horizontal: 8,
                                  ),
                                  onPressed: device,
                                  child: Row(
                                    children: [
                                      Icon(
                                        CupertinoIcons.desktopcomputer,
                                        color: pc.connected
                                            ? CupertinoColors.systemGreen
                                            : CupertinoColors.systemGrey,
                                      ),
                                      Text(
                                        pc.connected
                                            ? ' 已连接'
                                            : pc.owner == null
                                            ? ' 扫码'
                                            : ' 离线',
                                        style: const TextStyle(fontSize: 14),
                                      ),
                                    ],
                                  ),
                                ),
                              ),
                              if (tab > 0 && pc.connected)
                                CupertinoButton(
                                  padding: EdgeInsets.zero,
                                  onPressed: () => edit(tab),
                                  child: const Icon(
                                    CupertinoIcons.add_circled_solid,
                                  ),
                                ),
                            ],
                          ),
                          if (tab == 0 && !rec.active)
                            ListenableBuilder(
                              listenable: updates,
                              builder: (_, child) => !updates.showNotice
                                  ? const SizedBox.shrink()
                                  : Row(
                                      children: [
                                        Expanded(
                                          child: CupertinoButton(
                                            alignment: Alignment.centerLeft,
                                            padding: EdgeInsets.zero,
                                            onPressed: openUpdates,
                                            child: Text(
                                              '发现新版 ${updates.release!.version} · 查看更新',
                                            ),
                                          ),
                                        ),
                                        CupertinoButton(
                                          padding: EdgeInsets.zero,
                                          onPressed: updates.dismiss,
                                          child: const Text('稍后'),
                                        ),
                                      ],
                                    ),
                            ),
                          if (running) const CupertinoActivityIndicator(),
                          if (notice.isNotEmpty) Text(notice),
                          if (pc.revoked)
                            const Text('电脑已撤销授权，请解除绑定后重新扫码。')
                          else if (syncNotice.isNotEmpty)
                            Text(syncNotice),
                          if (uploadNotice.isNotEmpty && rec.pending > 0)
                            Text(uploadNotice),
                          if (rec.pending > 0)
                            CupertinoButton(
                              onPressed:
                                  transferring ||
                                      !pc.connected ||
                                      !rec.needsConsent
                                  ? null
                                  : () async {
                                      final owner = pc.owner;
                                      if (owner != null &&
                                          await confirm(
                                            context,
                                            '转交录音？',
                                            '将所有未同步录音上传至以下电脑？\n\n${pc.deviceLabel}',
                                          )) {
                                        if (mounted) {
                                          await sendAudio(owner, confirm: true);
                                        }
                                      }
                                    },
                              child: Text(
                                '待同步 ${rec.pending} 场 · ${rec.needsConsent ? "确认转交" : rec.status}',
                              ),
                            ),
                          if (!pc.connected) ...[
                            const SizedBox(height: 90),
                            const Icon(
                              CupertinoIcons.desktopcomputer,
                              size: 62,
                              color: CupertinoColors.systemGrey,
                            ),
                            const SizedBox(height: 16),
                            const Text(
                              '连接电脑后查看工作数据',
                              textAlign: TextAlign.center,
                            ),
                            CupertinoButton(
                              onPressed: device,
                              child: Text(pc.owner == null ? '扫码绑定电脑' : '检查连接'),
                            ),
                            const Text(
                              '离线时仍可录音',
                              textAlign: TextAlign.center,
                              style: TextStyle(
                                color: CupertinoColors.secondaryLabel,
                              ),
                            ),
                          ] else if (tab == 0) ...[
                            Row(
                              mainAxisAlignment: MainAxisAlignment.spaceBetween,
                              children: [
                                heading('待处理  ${todo.length}'),
                                if (todo.length > 3)
                                  CupertinoButton(
                                    onPressed: () =>
                                        setState(() => expanded = !expanded),
                                    child: Text(expanded ? '收起' : '显示全部'),
                                  ),
                              ],
                            ),
                            if (todo.isNotEmpty)
                              group([
                                for (final (k, r) in todo.take(
                                  expanded ? todo.length : 3,
                                ))
                                  tile(k, r),
                              ])
                            else
                              const Text('暂无待处理事项'),
                            heading('最近会议'),
                            if (data[1]?.isNotEmpty == true)
                              group([
                                for (final r in data[1]!.take(2)) tile(1, r),
                              ])
                            else
                              const Text('暂无会议'),
                          ] else ...[
                            const SizedBox(height: 16),
                            CupertinoSearchTextField(
                              placeholder: '搜索${labels[tab]}',
                              onChanged: (v) => setState(() => query = v),
                            ),
                            if (rows.isNotEmpty)
                              group([for (final r in rows) tile(tab, r)])
                            else
                              heading('暂无记录'),
                          ],
                        ],
                      ),
                    ),
                  ],
                ),
              ),
              Positioned(
                bottom: 8,
                left: 12,
                right: 12,
                child: Column(
                  children: [
                    if (show)
                      glass(
                        context,
                        Row(
                          children: [
                            Expanded(
                              child: CupertinoButton(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 12,
                                ),
                                onPressed: running ? null : record,
                                child: Row(
                                  children: [
                                    const Icon(
                                      CupertinoIcons.smallcircle_fill_circle,
                                      color: CupertinoColors.systemRed,
                                      size: 29,
                                    ),
                                    const SizedBox(width: 8),
                                    Expanded(
                                      child: Text(
                                        rec.active
                                            ? '${rec.paused ? "已暂停" : "录音中"}  ${clock(rec.seconds)}'
                                            : pc.connected
                                            ? '开始会议录音'
                                            : '开始离线录音',
                                        style: const TextStyle(
                                          color: CupertinoColors.label,
                                          fontWeight: FontWeight.w600,
                                        ),
                                      ),
                                    ),
                                    const Icon(
                                      CupertinoIcons.waveform,
                                      color: CupertinoColors.systemRed,
                                    ),
                                  ],
                                ),
                              ),
                            ),
                            if (rec.active) pause(),
                          ],
                        ),
                      ),
                    const SizedBox(height: 8),
                    glass(
                      context,
                      Row(
                        children: [
                          for (var i = 0; i < 5; i++)
                            Expanded(
                              child: AnimatedContainer(
                                duration: const Duration(milliseconds: 180),
                                decoration: BoxDecoration(
                                  color: i == tab
                                      ? CupertinoDynamicColor.resolve(
                                          CupertinoColors.systemGrey5,
                                          context,
                                        )
                                      : null,
                                  borderRadius: BorderRadius.circular(30),
                                ),
                                child: CupertinoButton(
                                  padding: const EdgeInsets.symmetric(
                                    vertical: 5,
                                  ),
                                  onPressed: () {
                                    if (tab == i) return;
                                    setState(() {
                                      detailRequest++;
                                      tab = i;
                                      syncNotice = '';
                                      query = '';
                                    });
                                    unawaited(poll(refresh: true));
                                  },
                                  child: Column(
                                    children: [
                                      Icon(
                                        icons[i],
                                        color: i == tab
                                            ? CupertinoColors.activeBlue
                                            : CupertinoColors.label,
                                      ),
                                      Text(
                                        labels[i],
                                        style: TextStyle(
                                          fontSize: 11,
                                          color: i == tab
                                              ? CupertinoColors.activeBlue
                                              : CupertinoColors.label,
                                        ),
                                      ),
                                    ],
                                  ),
                                ),
                              ),
                            ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
            ],
          );
        },
      ),
    ),
  );
}

class Scan extends StatefulWidget {
  const Scan({super.key});
  @override
  State<Scan> createState() => _ScanState();
}

class _ScanState extends State<Scan> {
  bool done = false;
  @override
  Widget build(BuildContext context) => CupertinoPageScaffold(
    navigationBar: const CupertinoNavigationBar(middle: Text('扫描电脑二维码')),
    child: SafeArea(
      child: MobileScanner(
        onDetect: (capture) {
          for (final b in capture.barcodes) {
            if (done || b.rawValue == null) continue;
            try {
              parseQr(b.rawValue!);
            } catch (_) {
              continue;
            }
            done = true;
            Navigator.pop(context, b.rawValue);
          }
        },
      ),
    ),
  );
}
