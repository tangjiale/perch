import 'dart:async';
import 'dart:convert';
import 'package:audioplayers/audioplayers.dart';
import 'dart:ui' show FontFeature, ImageFilter;
import 'perch_ui.dart';
import 'landscape.dart';
import 'package:flutter/cupertino.dart';
import 'package:flutter/foundation.dart' show defaultTargetPlatform;
import 'package:flutter/scheduler.dart' show Ticker;
import 'package:mobile_scanner/mobile_scanner.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'desktop.dart';
import 'agent_hub.dart';
import 'task_notes.dart';
import 'task_plan.dart';
import 'updates.dart';
import 'recorder.dart';
import 'live_transcript.dart';
import 'meeting_setup.dart';
part 'editor.dart';
part 'work_items.dart';
part 'profile.dart';
part 'recording_ui.dart';
part 'task_fields.dart';
part 'playback.dart';

void main() => runApp(const Perch());
const kinds = ['today', 'meeting', 'bug', 'task', 'requirement'];
const names = ['首页', '会议助手', 'BUG 修复', '我的任务', '需求池', '我的', 'Agent'];
const labels = ['首页', '会议', 'BUG', '任务', '需求', '我的', 'Agent'];
const status = {
  'todo': '待做',
  'doing': '正在做',
  'done': '已完成',
  'suspended': '已挂起',
  'active': '待解决',
  'resolved': '已解决',
  'closed': '已关闭',
  'pending': '待转换',
  'converted': '已转换',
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
      primaryColor: PerchInk.accent,
      textTheme: PerchType.theme,
      primaryContrastingColor: PerchInk.surface,
      barBackgroundColor: PerchInk.surface,
      scaffoldBackgroundColor: PerchInk.canvas,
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
  static const profile = 5;
  static const agent = 6;
  static const navigation = [0, 3, 4, agent, profile];
  final agentMemory = AgentMemory();
  int tab = 0;
  String statusFilter = 'all';

  void selectPage(int page) {
    if (tab == page) return;
    FocusManager.instance.primaryFocus?.unfocus();
    setState(() {
      detailRequest++;
      tab = page;
      syncNotice = notice = '';
      search.clear();
      statusFilter = switch (page) {
        2 => 'active',
        3 => 'doing',
        4 => 'pending',
        _ => 'all',
      };
    });
    unawaited(poll(refresh: true));
  }

  final search = TextEditingController();
  final listScroll = ScrollController(keepScrollOffset: false);
  String notice = '';
  bool running = false, polling = false, expanded = false;
  bool reconnecting = false;
  int bindingEpoch = 0;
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
        // 其他会议的历史分片即使补传失败，也不能中断当前会议的字幕。
        if (pc.connected && pc.owner == owner && rec.active) {
          unawaited(rec.preview(owner, pc.post));
        }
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
    timer = Timer.periodic(const Duration(milliseconds: 350), (tick) {
      if (tick.tick % 18 == 0) unawaited(poll());
      if (!rec.active) return;
      final owner = pc.owner;
      if (owner != null && pc.connected) {
        if (rec.pending > 0) unawaited(sendAudio(owner));
        if (!background) unawaited(rec.preview(owner, pc.post));
      } else if (wasOnline) {
        rec.live.interrupt();
      }
      wasOnline = pc.connected;
    });
  }

  bool wasOnline = false;

  bool restoring = false, retryRestore = false;

  Future<void> init() async {
    if (restoring) return;
    restoring = true;
    try {
      await pc.init();
      retryRestore = false;
      if (mounted && notice == PairingIssue.localStorage.message) {
        setState(() => notice = '');
      }
    } catch (_) {
      retryRestore = true;
      if (mounted) setState(() => notice = PairingIssue.localStorage.message);
      return;
    } finally {
      restoring = false;
    }
    try {
      if (!mounted) return;
      rec.usePairing(pc.pairingId);
      await rec.init();
    } catch (_) {
      if (mounted) setState(() => notice = '无法初始化安全存储或录音，请检查设备权限');
    }
    await poll();
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    timer?.cancel();
    search.dispose();
    listScroll.dispose();
    updates.dispose();
    rec.dispose();
    super.dispose();
  }

  Future<void> poll({bool refresh = false}) async {
    if (!mounted || running) return;
    if (restoring) return;
    if (retryRestore) {
      if (!background) await init();
      return;
    }
    if (polling) {
      // 轮询中切页、保存或下拉刷新时，合并后补查最后选中的页面。
      refreshPending |= refresh;
      return;
    }
    if (pc.owner == null || reconnecting) return;
    if (!pc.connected && !pc.canAutoConnect) {
      // 启动恢复、详情页返回等路径也要呈现已停用的绑定，不再发请求。
      setState(data.clear);
      return;
    }
    final epoch = bindingEpoch;
    polling = true;
    try {
      if (!pc.connected) await pc.connect();
      if (!mounted || epoch != bindingEpoch || !pc.connected) return;
      final owner = pc.owner!;
      unawaited(sendAudio(owner));
      if (background || tab == profile || tab == agent) return;
      final page = tab;
      final failed = <String>[];
      for (final k in page == 0 ? [3, 2, 4, 1] : [page]) {
        if (!mounted || tab != page || !pc.connected || pc.owner != owner) {
          break;
        }
        try {
          final rows = await pc.post('/list', {'kind': kinds[k]});
          if (!mounted ||
              epoch != bindingEpoch ||
              pc.owner != owner ||
              !pc.connected) {
            return;
          }
          data[k] = List<RowData>.from(rows as List);
        } catch (_) {
          if (epoch != bindingEpoch || !pc.connected || pc.owner != owner) {
            return;
          }
          failed.add(names[k]);
        }
      }
      if (page == tab) {
        syncNotice = failed.isEmpty ? '' : '${failed.join("、")}同步未完成，请刷新重试';
      }
    } catch (_) {
      if (epoch == bindingEpoch) syncNotice = '连接异常，请重试';
    } finally {
      if (epoch == bindingEpoch) {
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
              : pc.authorizationIssue?.message ??
                    (pc.connected ? '电脑已连接' : '电脑离线'),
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
          if (pc.owner != null && !pc.revoked && !reconnecting)
            CupertinoActionSheetAction(
              onPressed: () => Navigator.pop(ctx, 'retry'),
              child: const Text('重新连接'),
            ),
          if (pc.owner != null && !rec.active)
            CupertinoActionSheetAction(
              onPressed: () => Navigator.pop(ctx, 'rescan'),
              child: const Text('重新扫码绑定'),
            ),
          if (pc.owner != null && !rec.active)
            CupertinoActionSheetAction(
              isDestructiveAction: true,
              onPressed: () => Navigator.pop(ctx, 'forget'),
              child: const Text('解除绑定'),
            ),
        ],
        cancelButton: CupertinoActionSheetAction(
          onPressed: () => Navigator.pop(ctx),
          child: const Text('取消'),
        ),
      ),
    );
    if (!mounted || result == null) return;
    await deviceAction(result);
  }

  Future<void> deviceAction(String result) async {
    if (running) return;
    detailRequest++;
    if (result == 'forget') {
      if (rec.active ||
          !await confirm(
            context,
            '解除绑定？',
            '仅清除手机上的电脑绑定，无需电脑在线。未上传的录音会保留，重新配对后需手动确认上传。',
          ) ||
          !mounted ||
          rec.active) {
        return;
      }
      await act(() async {
        bindingEpoch++;
        polling = refreshPending = reconnecting = false;
        rec.unbind();
        agentMemory.clear();
        data.clear();
        syncNotice = uploadNotice = '';
        search.clear();
        statusFilter = 'all';
        try {
          await pc.forget();
          if (pc.retiredCredential) {
            notice = '旧凭据已停用，系统未能删除它。请确认原电脑已撤销授权。';
          }
          tab = 0;
        } catch (_) {
          notice = '无法清除本机绑定，请解锁手机后重试。未上传的录音已保留。';
        }
      });
      return;
    }
    if (result == 'scan' || result == 'rescan') {
      if (retryRestore) await init();
      if (!mounted ||
          restoring ||
          retryRestore ||
          (rec.active && pc.owner != null)) {
        return;
      }
      final raw = await Navigator.push<String>(
        context,
        CupertinoPageRoute(builder: (_) => const Scan()),
      );
      if (raw != null && mounted) {
        await act(() async {
          setState(() => notice = '正在连接电脑，请保持同一局域网或开启 Tailscale。');
          try {
            bindingEpoch++;
            polling = refreshPending = reconnecting = false;
            final replace = pc.owner != null;
            if (replace) {
              if (await pc.refreshAddress(raw)) {
                notice = '已重新连接原电脑';
                syncNotice = '';
                return;
              }
              if (!mounted ||
                  rec.active ||
                  !await confirm(
                    context,
                    '替换当前绑定？',
                    '电脑身份已变更或原授权已失效。新配对成功后，未上传的录音需手动确认转交。',
                  ) ||
                  !mounted ||
                  rec.active) {
                notice = '';
                return;
              }
            }
            await pc.pair(
              raw,
              replace: replace,
              onRequestSent: () {
                if (mounted) setState(() => notice = '已发出配对请求，请在电脑端确认。');
              },
            );
            if (replace) {
              agentMemory.clear();
              data.clear();
              search.clear();
              statusFilter = 'all';
              tab = 0;
              uploadNotice = '';
            }
            rec.usePairing(pc.pairingId);
            notice = syncNotice = '';
          } on PairingIssue catch (issue) {
            notice = issue.message;
          } catch (_) {
            notice = '未收到配对结果。请先在电脑上核对已配对的手机，再生成新码。';
          }
        });
      }
      return;
    }
    if (reconnecting || pc.owner == null || pc.revoked) return;
    final epoch = bindingEpoch;
    setState(() {
      reconnecting = true;
      notice = syncNotice = '';
    });
    try {
      await pc.connect();
    } catch (_) {
      // 网络探测失败后仍允许用户离线解除绑定。
    } finally {
      if (mounted && bindingEpoch == epoch) {
        setState(() {
          reconnecting = false;
          if (!pc.connected) {
            data.clear();
            syncNotice = '连接失败，请检查局域网或 Tailscale。';
          }
        });
        if (pc.connected) unawaited(poll(refresh: true));
      }
    }
  }

  Future<void> record([RowData? meeting]) async {
    final request = ++detailRequest;
    if (!rec.active) {
      final owner = pc.owner;
      if (meeting == null) {
        final setup = CupertinoPageRoute<RowData>(
          builder: (_) => MeetingSetup(pc: pc),
        );
        meeting = await Navigator.push(context, setup);
        // pop 返回时上一页还在退场。等转场结束再申请麦克风。
        await setup.completed;
        if (request != detailRequest) return;
      }
      if (!mounted || owner != pc.owner) return;
      if (meeting == null) {
        unawaited(poll(refresh: true));
        return;
      }
      // 只重试手机采集，不能重放创建会议的请求。等待授权时恢复正常刷新。
      while (mounted && pc.owner == owner && !rec.active) {
        RecordingStartError? failure;
        final saved = meeting['id'] != null;
        await act(() async {
          try {
            await rec.start(owner, meeting: meeting);
          } on RecordingStartError catch (error) {
            failure = error;
            notice = '${error.issue.title}，${saved ? "请从原会议重新开始" : "录音未开始"}';
          }
        });
        final issue = failure?.issue;
        if (!mounted || issue == null) break;
        final retry = await showCupertinoDialog<bool>(
          context: context,
          builder: (ctx) => CupertinoAlertDialog(
            title: Text(issue.title),
            content: Text(
              [
                if (saved) '会议已创建，无需重复创建。',
                if (failure?.detail != null) failure!.detail!,
                issue.hint,
                if (issue == RecordingIssue.permission &&
                    defaultTargetPlatform == TargetPlatform.iOS)
                  '如果通过 LiveContainer 运行，请允许 LiveContainer 使用麦克风。',
              ].join('\n'),
            ),
            actions: [
              if (issue == RecordingIssue.permission ||
                  issue == RecordingIssue.service)
                CupertinoDialogAction(
                  onPressed: () async {
                    if (!await rec.openRecordingSettings() && ctx.mounted) {
                      await showCupertinoDialog<void>(
                        context: ctx,
                        builder: (inner) => CupertinoAlertDialog(
                          title: const Text('请手动打开系统设置'),
                          content: const Text('在应用权限中允许麦克风访问。'),
                          actions: [
                            CupertinoDialogAction(
                              onPressed: () => Navigator.pop(inner),
                              child: const Text('知道了'),
                            ),
                          ],
                        ),
                      );
                    }
                  },
                  child: const Text('去设置'),
                ),
              CupertinoDialogAction(
                onPressed: () => Navigator.pop(ctx, false),
                child: const Text('取消'),
              ),
              CupertinoDialogAction(
                isDefaultAction: true,
                onPressed: () => Navigator.pop(ctx, true),
                child: const Text('重新开始'),
              ),
            ],
          ),
        );
        if (retry != true) return;
      }
    }
    if (!mounted || !rec.active) return;
    await Navigator.push<void>(
      context,
      CupertinoPageRoute(
        builder: (ctx) => _RecordingPage(
          rec: rec,
          desktop: pc,
          toggle: _toggleRecording,
          mark: () => act(rec.mark),
          finish: () async {
            if (await confirm(ctx, '结束会议？', '录音保存在手机，同步后可在会议详情查看最终转录。')) {
              await act(rec.stop);
            }
          },
        ),
      ),
    );
  }

  void _toggleRecording() => act(rec.paused ? rec.resume : rec.pause);

  Widget _recordBar() => _RecordingBar(
    rec: rec,
    connected: pc.connected,
    open: running ? null : record,
    toggle: _toggleRecording,
  );

  bool editing = false;
  int detailRequest = 0;
  Future<void> edit(int k, [RowData? item]) async {
    if (k == 1 &&
        (item == null || (rec.active && item['id'] == rec.meetingId))) {
      if (!editing && !running) await record();
      return;
    }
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
    bool startMeeting = false;
    String? agentConversation, agentDraft;
    final editor = CupertinoPageRoute<bool>(
      builder: (_) => Editor(
        pc: pc,
        k: k,
        item: item,
        onAgentDraft: (id, draft) {
          agentConversation = id;
          agentDraft = draft;
        },
        recording: rec.active,
        onStartMeeting: k == 1 && !rec.active
            ? () => startMeeting = true
            : null,
      ),
    );
    final changed = await Navigator.push(context, editor);
    if (startMeeting) await editor.completed;
    editing = false;
    if (!mounted) return;
    if (agentConversation != null && owner == pc.owner && pc.connected) {
      agentMemory.selected = agentConversation;
      agentMemory.drafts[agentConversation!] = agentDraft!;
      selectPage(agent);
      return;
    }
    if (startMeeting && owner == pc.owner && item != null) {
      await record(item);
      return;
    }
    if (changed == true || !pc.connected) await poll(refresh: true);
  }

  Widget tile(int k, RowData row) => _WorkItem(
    kind: k,
    row: row,
    onTap: () => edit(k, row),
    showStatus: (tab != 2 && tab != 4) || statusFilter == 'all',
  );

  Widget group(List<Widget> rows, {double inset = 50}) => PerchPanel(
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final (i, child) in rows.indexed) ...[
          if (i > 0)
            Container(
              height: 1 / MediaQuery.devicePixelRatioOf(context),
              margin: EdgeInsets.only(left: inset, right: 14),
              color: PerchInk.rule.resolveFrom(context),
            ),
          child,
        ],
      ],
    ),
  );

  Widget heading(String text, {int? count, Widget? action}) => Padding(
    padding: const EdgeInsets.fromLTRB(2, 12, 0, 4),
    child: ConstrainedBox(
      constraints: const BoxConstraints(minHeight: 36),
      child: Row(
        children: [
          Expanded(
            child: Row(
              children: [
                Flexible(
                  child: Text(
                    text,
                    style: TextStyle(
                      fontSize: 18,
                      fontWeight: FontWeight.w600,
                      color: PerchInk.ink.resolveFrom(context),
                    ),
                  ),
                ),
                if (count != null) ...[
                  const SizedBox(width: 8),
                  _CountBadge(count),
                ],
              ],
            ),
          ),
          ?action,
        ],
      ),
    ),
  );

  Widget profileView() => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      const SizedBox(height: 12),
      group([
        _DeviceInfo(pc),
        if (!pc.revoked)
          CupertinoListTile(
            padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 16),
            leadingSize: 32,
            leading: ColorGlyph(
              pc.owner == null
                  ? CupertinoIcons.qrcode_viewfinder
                  : CupertinoIcons.refresh,
              PerchInk.accent,
            ),
            title: Text(
              pc.owner == null ? '扫码绑定电脑' : '重新连接',
              style: TextStyle(
                fontSize: 16,
                color: PerchInk.ink.resolveFrom(context),
              ),
            ),
            trailing: const CupertinoListTileChevron(),
            onTap: running || reconnecting
                ? null
                : () => deviceAction(pc.owner == null ? 'scan' : 'retry'),
          ),
        if (pc.owner != null && !rec.active)
          CupertinoListTile(
            padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 16),
            leadingSize: 32,
            leading: const ColorGlyph(
              CupertinoIcons.qrcode_viewfinder,
              PerchInk.accent,
            ),
            title: const Text('重新扫码绑定'),
            trailing: const CupertinoListTileChevron(),
            onTap: running ? null : () => deviceAction('rescan'),
          ),
        if (pc.owner != null && !rec.active)
          CupertinoListTile(
            padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 16),
            leadingSize: 32,
            leading: const ColorGlyph(CupertinoIcons.link, PerchInk.coral),
            title: Text(
              '解除绑定',
              style: TextStyle(
                color: PerchInk.coral.resolveFrom(context),
                fontSize: 16,
              ),
            ),
            onTap: running ? null : () => deviceAction('forget'),
          ),
      ], inset: 62),
      heading('系统主题'),
      _Appearance(widget.mode, widget.change),
      heading('关于栖点'),
      ListenableBuilder(
        listenable: updates,
        builder: (_, _) => group([
          CupertinoListTile(
            padding: const EdgeInsets.symmetric(vertical: 15, horizontal: 16),
            leadingSize: 32,
            leading: const ColorGlyph(
              CupertinoIcons.arrow_down_circle_fill,
              PerchInk.accent,
            ),
            title: Text(
              '版本与更新',
              style: TextStyle(
                color: PerchInk.ink.resolveFrom(context),
                fontSize: 16,
              ),
            ),
            subtitle: Text(
              updates.version.isEmpty
                  ? '查看版本信息'
                  : '当前版本 ${updates.version} · 构建 ${updates.build}',
              maxLines: 2,
              style: TextStyle(
                color: PerchInk.muted.resolveFrom(context),
                fontSize: 12,
              ),
            ),
            additionalInfo: Text(
              updates.release != null
                  ? '有更新'
                  : updates.busy
                  ? '检查中'
                  : '检查更新',
              style: TextStyle(
                color:
                    (updates.release != null ? PerchInk.coral : PerchInk.accent)
                        .resolveFrom(context),
                fontSize: 14,
              ),
            ),
            trailing: const CupertinoListTileChevron(),
            onTap: openUpdates,
          ),
        ]),
      ),
    ],
  );

  bool get _showPairingGuide =>
      (tab == 3 || tab == 4 || tab == agent) && pc.owner == null;

  Widget _header(DateTime now) => Padding(
    padding: const EdgeInsets.only(top: 6, bottom: 6),
    child: Row(
      children: [
        if (tab == 1 || tab == 2)
          CupertinoButton(
            padding: EdgeInsets.zero,
            onPressed: () => selectPage(0),
            alignment: Alignment.centerLeft,
            child: const Icon(CupertinoIcons.back, semanticLabel: '返回首页'),
          ),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (tab == 0)
                Padding(
                  padding: const EdgeInsets.only(bottom: 4),
                  child: Text(
                    '${now.month}月${now.day}日  星期${"一二三四五六日"[now.weekday - 1]}',
                    style: TextStyle(
                      color: PerchInk.accent.resolveFrom(context),
                      fontSize: 13,
                      fontWeight: FontWeight.w500,
                    ),
                  ),
                ),
              Text(
                names[tab],
                style: TextStyle(
                  fontSize: tab == 0 ? 29 : 26,
                  fontWeight: FontWeight.w700,
                  letterSpacing: -.35,
                  color: PerchInk.ink.resolveFrom(context),
                  height: 1.2,
                ),
              ),
            ],
          ),
        ),
        if (tab != profile && pc.owner != null)
          PressFeedback(
            child: CupertinoButton(
              onPressed: device,
              padding: EdgeInsets.zero,
              child: Container(
                padding: const EdgeInsets.symmetric(
                  vertical: 6,
                  horizontal: 10,
                ),
                decoration: BoxDecoration(
                  color: PerchInk.surface
                      .resolveFrom(context)
                      .withValues(alpha: PerchInk.solid(context) ? 1 : .90),
                  borderRadius: BorderRadius.circular(20),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(
                      CupertinoIcons.desktopcomputer,
                      size: 15,
                      color: (pc.connected ? PerchInk.teal : PerchInk.accent)
                          .resolveFrom(context),
                    ),
                    const SizedBox(width: 5),
                    Text(
                      pc.statusLabel,
                      style: TextStyle(
                        color: (pc.connected ? PerchInk.teal : PerchInk.accent)
                            .resolveFrom(context),
                        fontSize: 12,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        if (tab > 0 &&
            tab != profile &&
            pc.connected &&
            !(tab == 1 && rec.active))
          PressFeedback(
            child: CupertinoButton(
              padding: EdgeInsets.zero,
              alignment: Alignment.centerRight,
              onPressed: () => edit(tab),
              child: Icon(
                CupertinoIcons.add_circled_solid,
                size: 28,
                semanticLabel: '新建${labels[tab]}',
                color: PerchInk.accent.resolveFrom(context),
              ),
            ),
          ),
      ],
    ),
  );

  Widget _offline() => Padding(
    padding: const EdgeInsets.fromLTRB(4, 34, 4, 16),
    child: Column(
      children: [
        const DeviceArt(connected: false, width: 168),
        const SizedBox(height: 21),
        Text(
          tab == agent
              ? '连接电脑后使用 Agent'
              : _showPairingGuide
              ? '绑定电脑后查看${labels[tab]}'
              : '连接电脑后查看工作数据',
          textAlign: TextAlign.center,
          style: TextStyle(
            fontWeight: FontWeight.w600,
            color: PerchInk.ink.resolveFrom(context),
            fontSize: 19,
          ),
        ),
        const SizedBox(height: 8),
        Text(
          _showPairingGuide ? '在电脑「移动端连接」中生成配对码' : '离线时仍可录音',
          textAlign: TextAlign.center,
          style: TextStyle(
            color: PerchInk.muted.resolveFrom(context),
            fontSize: 15,
          ),
        ),
        const SizedBox(height: 22),
        PressFeedback(
          child: CupertinoButton.filled(
            borderRadius: BorderRadius.circular(24),
            padding: const EdgeInsets.symmetric(vertical: 13, horizontal: 24),
            onPressed: running
                ? null
                : pc.owner == null
                ? () => deviceAction('scan')
                : device,
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  pc.owner == null
                      ? CupertinoIcons.qrcode_viewfinder
                      : CupertinoIcons.wifi,
                  size: 20,
                ),
                const SizedBox(width: 8),
                Flexible(
                  child: Text(
                    pc.owner == null ? '扫码绑定电脑' : '检查连接',
                    textAlign: TextAlign.center,
                    style: TextStyle(fontWeight: FontWeight.w600, fontSize: 16),
                  ),
                ),
              ],
            ),
          ),
        ),
        if (pc.owner != null && !rec.active)
          CupertinoButton(
            onPressed: running ? null : () => deviceAction('rescan'),
            child: const Text('重新扫码绑定'),
          ),
      ],
    ),
  );

  Widget _action(
    String title,
    VoidCallback onTap,
    IconData icon, {
    bool flipped = false,
  }) => CupertinoButton(
    padding: const EdgeInsets.symmetric(horizontal: 2),
    onPressed: onTap,
    child: Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          title,
          style: TextStyle(fontSize: 14, fontWeight: FontWeight.w500),
        ),
        const SizedBox(width: 3),
        AnimatedRotation(
          turns: flipped ? -.5 : 0,
          duration: PerchMotion.duration(context),
          curve: PerchMotion.settle,
          child: Icon(icon, size: 14),
        ),
      ],
    ),
  );

  List<Widget> _home() {
    final todo = [
      for (final k in [3, 2, 4])
        for (final row in data[k] ?? <RowData>[])
          if (!['done', 'resolved', 'closed'].contains(row['status']) &&
              (k != 4 || !_requirementConverted(row)))
            (k, row),
    ];
    return [
      heading(
        '待处理',
        count: todo.length,
        action: todo.length <= 3
            ? null
            : _action(
                expanded ? '收起' : '显示全部',
                () => setState(() => expanded = !expanded),
                CupertinoIcons.chevron_down,
                flipped: expanded,
              ),
      ),
      if (todo.isEmpty)
        const _Empty(
          CupertinoIcons.checkmark_circle,
          '暂无待处理事项',
          tone: PerchInk.teal,
        )
      else
        AnimatedSize(
          duration: PerchMotion.duration(context),
          alignment: Alignment.topCenter,
          curve: PerchMotion.settle,
          child: group([
            for (final (k, r) in todo.take(expanded ? todo.length : 3))
              tile(k, r),
          ]),
        ),
      heading(
        '最近会议',
        action: _action(
          '全部会议',
          () => selectPage(1),
          CupertinoIcons.chevron_forward,
        ),
      ),
      if (data[1]?.isNotEmpty == true)
        group([for (final r in data[1]!.take(2)) tile(1, r)])
      else
        const _Empty(CupertinoIcons.mic, '暂无会议', tone: PerchInk.teal),
    ];
  }

  Widget statusTabs() {
    final solid = PerchInk.solid(context);
    final options = switch (tab) {
      2 => const ['all', 'active', 'resolved', 'closed'],
      4 => const ['all', 'pending', 'converted'],
      _ => const ['all', 'todo', 'doing', 'suspended', 'done'],
    };
    // 仅在吸顶栏范围做一次模糊，长列表各行保持不透明。
    return ClipRect(
      child: BackdropFilter(
        enabled: !solid,
        filter: ImageFilter.blur(sigmaX: 12, sigmaY: 12),
        child: Container(
          color: PerchInk.canvas
              .resolveFrom(context)
              .withValues(alpha: solid ? 1 : .86),
          padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 10),
          child: CupertinoSlidingSegmentedControl<String>(
            groupValue: statusFilter,
            backgroundColor: PerchInk.rule.resolveFrom(context),
            thumbColor: PerchInk.surface.resolveFrom(context),
            padding: const EdgeInsets.all(3),
            children: {
              for (final k in options)
                k: FittedBox(
                  fit: BoxFit.scaleDown,
                  child: Text(
                    status[k] ?? '全部',
                    style: TextStyle(
                      fontSize: 14,
                      color:
                          (k == statusFilter ? PerchInk.accent : PerchInk.muted)
                              .resolveFrom(context),
                      fontWeight: k == statusFilter
                          ? FontWeight.w600
                          : FontWeight.w400,
                    ),
                  ),
                ),
            },
            onValueChanged: (k) {
              if (k == null || k == statusFilter) return;
              setState(() => statusFilter = k);
              // 标签吸顶时切换筛选，从新结果的第一条开始看。
              if (listScroll.hasClients && listScroll.offset > 0) {
                if (MediaQuery.disableAnimationsOf(context) ||
                    listScroll.offset > 240) {
                  listScroll.jumpTo(0);
                } else {
                  unawaited(
                    listScroll.animateTo(
                      0,
                      duration: PerchMotion.duration(context),
                      curve: PerchMotion.settle,
                    ),
                  );
                }
              }
            },
          ),
        ),
      ),
    );
  }

  List<Widget> _messages() => [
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
                      child: Text('发现新版 ${updates.release!.version} · 查看更新'),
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
    if (running || reconnecting) const CupertinoActivityIndicator(),
    if (notice.isNotEmpty) _message(notice),
    if (pc.authorizationIssue case final issue?)
      _message(
        issue == AuthorizationIssue.invalid
            ? '授权失效，请尝试重新连接或重新扫码绑定。'
            : '${issue.message}，请重新扫码绑定。',
      )
    else if (syncNotice.isNotEmpty)
      _message(syncNotice),
    if (uploadNotice.isNotEmpty && rec.pending > 0) _message(uploadNotice),
    if (rec.pending > 0)
      CupertinoButton(
        onPressed: transferring || !pc.connected || !rec.needsConsent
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
  ];
  List<RowData> _filtered() {
    final keyword = search.text.trim().toLowerCase();
    const fields = ['title', 'notes', 'steps', 'description', 'summary'];
    return (data[tab] ?? <RowData>[]).where((row) {
      if (statusFilter != 'all') {
        final state = tab == 4
            ? (_requirementConverted(row) ? 'converted' : 'pending')
            : row['status'];
        if (state != statusFilter) return false;
      }
      if (keyword.isEmpty) return true;
      if (tab == 2 && _bugContext(row).toLowerCase().contains(keyword)) {
        return true;
      }
      return fields.any(
        (key) => (row[key] ?? '').toString().toLowerCase().contains(keyword),
      );
    }).toList();
  }

  String get emptyLabel {
    if (search.text.trim().isNotEmpty) return '没有匹配的记录';
    if (statusFilter == 'all') return '暂无记录';
    if (tab == 2) return '暂无${status[statusFilter]}的 BUG';
    if (tab == 4) return '暂无${status[statusFilter]}的需求';
    return '没有匹配的记录';
  }

  Widget _message(String message) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 8),
    child: Row(
      children: [
        const ColorGlyph(
          CupertinoIcons.exclamationmark_triangle_fill,
          PerchInk.orange,
          size: 28,
        ),
        const SizedBox(width: 9),
        Expanded(
          child: Text(
            message,
            style: TextStyle(
              color: PerchInk.ink.resolveFrom(context),
              fontSize: 14,
            ),
          ),
        ),
      ],
    ),
  );

  // 整组同步淡入，滚动时新构建的列表行无需逐条动画。
  Widget _results(List<RowData> rows, double gutter, double bottom) =>
      TweenAnimationBuilder<double>(
        key: ValueKey(statusFilter),
        duration: PerchMotion.duration(context, 180),
        curve: PerchMotion.settle,
        tween: Tween(
          begin: MediaQuery.disableAnimationsOf(context) ? 1 : .65,
          end: 1,
        ),
        builder: (_, opacity, child) =>
            SliverOpacity(opacity: opacity, sliver: child),
        child: SliverPadding(
          padding: EdgeInsets.fromLTRB(gutter, 0, gutter, bottom),
          sliver: SliverList.builder(
            itemCount: rows.length,
            itemBuilder: (_, i) {
              const r = Radius.circular(PerchPanel.radius);
              return DecoratedBox(
                decoration: BoxDecoration(
                  color: PerchInk.surface.resolveFrom(context),
                  borderRadius: BorderRadius.vertical(
                    top: i == 0 ? r : Radius.zero,
                    bottom: i == rows.length - 1 ? r : Radius.zero,
                  ),
                ),
                child: Column(
                  children: [
                    if (i > 0)
                      Container(
                        height: 1 / MediaQuery.devicePixelRatioOf(context),
                        margin: const EdgeInsets.only(left: 50, right: 14),
                        color: PerchInk.rule.resolveFrom(context),
                      ),
                    tile(tab, rows[i]),
                  ],
                ),
              );
            },
          ),
        ),
      );

  Widget _page(BuildContext context) {
    if (tab == agent && pc.connected) {
      return Column(
        children: [
          Expanded(
            child: AgentHubPage(
              pc: pc,
              memory: agentMemory,
              onDisconnect: () {
                if (mounted) setState(data.clear);
              },
            ),
          ),
          if (rec.active)
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
              child: _recordBar(),
            ),
        ],
      );
    }
    final showBar = tab <= 1 || rec.active;
    final listPage = pc.connected && tab > 0 && tab < profile;
    final rows = listPage ? _filtered() : <RowData>[];
    final bottom = showBar ? (rec.active ? 106.0 : 92.0) : 28.0;
    const gutter = 18.0;
    return Stack(
      children: [
        Positioned.fill(
          child: Reveal(
            key: ValueKey(tab),
            child: CustomScrollView(
              controller: listScroll,
              keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
              slivers: [
                CupertinoSliverRefreshControl(
                  onRefresh: () => poll(refresh: true),
                ),
                SliverPadding(
                  padding: EdgeInsets.fromLTRB(
                    gutter,
                    10,
                    gutter,
                    listPage ? 0 : bottom,
                  ),
                  sliver: SliverList.list(
                    children: [
                      _header(DateTime.now()),
                      ..._messages(),
                      if (tab == 0)
                        Padding(
                          padding: const EdgeInsets.only(top: 12),
                          child: _Shortcuts(selectPage),
                        ),
                      if (tab == profile)
                        profileView()
                      else if (!pc.connected)
                        _offline()
                      else if (tab == 0)
                        ..._home(),
                    ],
                  ),
                ),
                if (listPage) ...[
                  if (tab >= 2) PinnedHeaderSliver(child: statusTabs()),
                  SliverToBoxAdapter(
                    child: Padding(
                      padding: EdgeInsets.fromLTRB(
                        gutter,
                        tab >= 2 ? 2 : 12,
                        gutter,
                        14,
                      ),
                      child: CupertinoSearchTextField(
                        controller: search,
                        placeholder: '搜索${labels[tab]}',
                        style: TextStyle(
                          color: PerchInk.ink.resolveFrom(context),
                          fontSize: 16,
                        ),
                        placeholderStyle: TextStyle(
                          color: PerchInk.muted.resolveFrom(context),
                          fontSize: 15,
                        ),
                        backgroundColor: PerchInk.surface.resolveFrom(context),
                        borderRadius: BorderRadius.circular(13),
                        padding: const EdgeInsets.symmetric(
                          vertical: 11,
                          horizontal: 6,
                        ),
                        prefixInsets: const EdgeInsets.only(left: 12),
                        onChanged: (_) => setState(() {}),
                      ),
                    ),
                  ),
                  if (rows.isEmpty)
                    SliverToBoxAdapter(
                      child: Reveal(
                        key: ValueKey(statusFilter),
                        child: _Empty(
                          _moduleIcons[tab],
                          emptyLabel,
                          tone: PerchInk.module(tab),
                        ),
                      ),
                    ),
                  _results(rows, gutter, bottom),
                ],
              ],
            ),
          ),
        ),
        if (showBar)
          Positioned(
            left: rec.active ? 16 : null,
            right: 16,
            bottom: rec.active ? 12 : 16,
            child: Reveal(child: _recordBar()),
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) => PopScope(
    canPop: tab != 1 && tab != 2,
    onPopInvokedWithResult: (didPop, result) {
      if (!didPop && (tab == 1 || tab == 2)) selectPage(0);
    },
    child: CupertinoPageScaffold(
      backgroundColor: PerchInk.canvas,
      child: Column(
        children: [
          Expanded(
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 720),
                child: Stack(
                  children: [
                    if (tab == 0)
                      Positioned(
                        top: 0,
                        left: 0,
                        right: 0,
                        height: MediaQuery.paddingOf(context).top + 140,
                        child: const PerchSky(),
                      ),
                    SafeArea(
                      bottom: false,
                      child: AnimatedBuilder(
                        animation: rec,
                        builder: (c, _) => _page(c),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
          _Navigation(
            height: 57,
            currentIndex: navigation.contains(tab)
                ? navigation.indexOf(tab)
                : 0,
            pages: navigation,
            onTap: (index) => selectPage(navigation[index]),
          ),
        ],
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
    navigationBar: CupertinoNavigationBar(
      leading: CupertinoButton(
        padding: EdgeInsets.zero,
        onPressed: () => Navigator.pop(context),
        child: const Text('取消'),
      ),
      middle: const Text('扫描电脑二维码'),
    ),
    child: SafeArea(
      child: Stack(
        fit: StackFit.expand,
        children: [
          MobileScanner(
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
          IgnorePointer(
            child: LayoutBuilder(
              builder: (context, box) {
                final size = box.biggest.shortestSide * .68;
                return Center(
                  child: Reveal(
                    child: Container(
                      width: size,
                      height: size,
                      decoration: BoxDecoration(
                        borderRadius: BorderRadius.circular(25),
                        border: Border.all(
                          width: 2.5,
                          color: const Color(0xffa8eee4),
                        ),
                        boxShadow: [
                          BoxShadow(
                            color: const Color(0x66051015),
                            spreadRadius: box.biggest.longestSide,
                            blurStyle: BlurStyle.outer,
                          ),
                        ],
                      ),
                    ),
                  ),
                );
              },
            ),
          ),
          Align(
            alignment: Alignment.bottomCenter,
            child: Padding(
              padding: const EdgeInsets.all(18),
              child: PerchPanel(
                padding: const EdgeInsets.symmetric(
                  vertical: 12,
                  horizontal: 16,
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    const ColorGlyph(
                      CupertinoIcons.qrcode_viewfinder,
                      PerchInk.teal,
                    ),
                    const SizedBox(width: 10),
                    Flexible(
                      child: Text(
                        '扫描电脑「移动端连接」中的配对码',
                        style: TextStyle(
                          fontSize: 14,
                          color: PerchInk.ink.resolveFrom(context),
                        ),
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
  );
}
