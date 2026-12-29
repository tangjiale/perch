import 'dart:async';
import 'dart:convert';

import 'package:flutter/cupertino.dart';

import 'desktop.dart';
import 'perch_ui.dart';

class MeetingSetup extends StatefulWidget {
  const MeetingSetup({super.key, required this.pc});
  final Desktop pc;

  @override
  State<MeetingSetup> createState() => _MeetingSetupState();
}

class _MeetingSetupState extends State<MeetingSetup> {
  late final Desktop _pc;
  late final String? _owner;
  late bool _online;
  late final Timer _connectionWatch;
  final _title = TextEditingController(
    text: '会议 ${DateTime.now().toString().substring(0, 16)}',
  );
  final _people = TextEditingController();
  final _background = TextEditingController();
  final _glossary = TextEditingController();
  final _notes = TextEditingController();
  static const _styles = {'brief': '简洁', 'standard': '标准', 'detailed': '详细'};
  String _style = 'standard';
  RowData? _meeting;
  bool _saving = false;
  bool _uncertain = false;
  bool _leaving = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    _pc = widget.pc;
    _owner = _pc.owner;
    _online = _pc.connected;
    // Desktop 没有连接事件。只读主流程维护的状态，不发探测请求。
    _connectionWatch = Timer.periodic(const Duration(seconds: 1), (_) {
      if (_locked || !_sameDevice || _online == _pc.connected) return;
      if (_meeting != null && !_saved) return;
      setState(() => _online = _pc.connected);
    });
  }

  @override
  void dispose() {
    _connectionWatch.cancel();
    for (final field in [_title, _people, _background, _glossary, _notes]) {
      field.dispose();
    }
    super.dispose();
  }

  bool get _locked => _saving || _uncertain || _leaving;
  bool get _saved => _meeting?['id'] != null;
  bool get _sameDevice =>
      identical(widget.pc, _pc) &&
      _pc.owner == _owner &&
      (!_pc.connected || (_owner?.trim().isNotEmpty ?? false));

  // 点击与状态刷新之间也可能断线。若操作含义发生变化，先更新按钮再由用户确认。
  bool _checkDestination() {
    if (!_sameDevice) {
      setState(() => _error = '电脑连接已变化，请返回后重新打开会议。');
      return false;
    }
    if (_online == _pc.connected || (_meeting != null && !_saved)) return true;
    setState(() {
      _online = _pc.connected;
      _error = null;
    });
    return _meeting == null && !_online;
  }

  List<String> _terms(String text, String label, int limit) {
    final values = text
        .split(RegExp(r'[\r\n,，;；]+'))
        .map((v) => v.trim())
        .where((v) => v.isNotEmpty)
        .toSet();
    if (values.length > limit) throw FormatException('$label最多 $limit 项');
    if (values.any((v) => v.runes.length > 100)) {
      throw FormatException('$label每项最多 100 字');
    }
    return values.toList();
  }

  RowData _draft() {
    final title = _title.text.trim();
    if (title.isEmpty) throw const FormatException('请输入会议标题');
    if (title.runes.length > 200) throw const FormatException('会议标题最多 200 字');
    if (_background.text.runes.length > 5000) {
      throw const FormatException('会议背景最多 5000 字');
    }
    if (_notes.text.runes.length > 20000) {
      throw const FormatException('会议笔记最多 20000 字');
    }
    return {
      'title': title,
      'context': {
        'participants': _terms(_people.text, '参会人', 100),
        'background': _background.text,
        'glossary': _terms(_glossary.text, '会议热词', 200),
        'notes': _notes.text,
        'summaryStyle': _style,
      },
    };
  }

  Future<void> _create() async {
    if (_locked || _meeting != null || !_checkDestination()) return;
    FocusScope.of(context).unfocus();
    final RowData draft;
    try {
      draft = _draft();
    } on FormatException catch (e) {
      setState(() => _error = e.message);
      return;
    }
    if (!_online) {
      setState(() {
        _meeting = draft;
        _error = null;
      });
      return;
    }
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      final result = await _pc.post('/save', {
        'kind': 'meeting',
        'item': {...draft, 'revision': 0},
      });
      if (!mounted) return;
      final id = result is RowData ? result['id'] : null;
      final revision = result is RowData ? result['revision'] : null;
      if (!_sameDevice ||
          id is! String ||
          id.trim().isEmpty ||
          utf8.encode(id).length > 160 ||
          RegExp(r'[\x00-\x1f\x7f-\x9f]').hasMatch(id) ||
          revision is! int ||
          revision <= 0) {
        throw const FormatException();
      }
      setState(() {
        _meeting = {...draft, 'id': id, 'revision': revision};
        _online = _pc.connected;
        _saving = false;
      });
    } catch (_) {
      if (!mounted) return;
      // 没有可靠回执时，原请求可能已经落库，不能重试或转成离线副本。
      setState(() {
        _saving = false;
        _uncertain = true;
        _error = '未能确认创建结果，请返回原电脑的会议列表核对，避免重复创建。';
      });
    }
  }

  void _leave({required bool start}) {
    if (_leaving || _saving || ModalRoute.of(context)?.isCurrent != true) {
      return;
    }
    if (start && (_meeting == null || !_checkDestination())) return;
    _leaving = true;
    Navigator.pop<RowData>(context, start ? _meeting : null);
  }

  Widget _field(
    String label,
    TextEditingController controller,
    String hint, {
    bool title = false,
  }) {
    return Padding(
      padding: EdgeInsets.symmetric(vertical: title ? 10 : 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ExcludeSemantics(
            child: Text(
              label,
              style: TextStyle(
                color: PerchInk.muted.resolveFrom(context),
                fontSize: 14,
                fontWeight: FontWeight.w500,
              ),
            ),
          ),
          Semantics(
            label: label,
            child: CupertinoTextField(
              controller: controller,
              readOnly: _locked,
              padding: const EdgeInsets.only(top: 5, bottom: 3),
              decoration: null,
              placeholder: hint,
              placeholderStyle: TextStyle(
                fontSize: 16,
                color: PerchInk.muted.resolveFrom(context),
              ),
              minLines: 1,
              maxLines: title ? 1 : 5,
              textInputAction: title
                  ? TextInputAction.next
                  : TextInputAction.newline,
              clearButtonMode: title && !_locked
                  ? OverlayVisibilityMode.editing
                  : OverlayVisibilityMode.never,
              style: TextStyle(
                color: PerchInk.ink.resolveFrom(context),
                fontSize: title ? 20 : 16,
                height: 1.35,
                fontWeight: title ? FontWeight.w600 : FontWeight.w400,
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _form() {
    final rule = Container(
      height: .5,
      color: PerchInk.rule.resolveFrom(context),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        PerchPanel(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: Row(
            children: [
              const ColorGlyph(
                CupertinoIcons.mic_fill,
                PerchInk.teal,
                size: 40,
              ),
              const SizedBox(width: 12),
              Expanded(child: _field('会议标题', _title, '输入会议标题', title: true)),
            ],
          ),
        ),
        const SizedBox(height: 16),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 5),
          child: Row(
            children: [
              const Expanded(
                child: Text(
                  '会议资料',
                  style: TextStyle(fontWeight: FontWeight.w600),
                ),
              ),
              Text(
                '选填',
                style: TextStyle(
                  fontSize: 14,
                  color: PerchInk.muted.resolveFrom(context),
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: 9),
        PerchPanel(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              _field('参会人', _people, '每行一人，或用逗号分隔'),
              rule,
              _field('会议背景', _background, '议题和希望达成的目标'),
              rule,
              _field('会议热词', _glossary, '项目名、产品名等，每行一个'),
              rule,
              _field('会议笔记', _notes, '补充重点和待核实事项'),
              rule,
              const SizedBox(height: 12),
              Text(
                '纪要详略',
                style: TextStyle(
                  fontSize: 14,
                  color: PerchInk.muted.resolveFrom(context),
                ),
              ),
              const SizedBox(height: 10),
              CupertinoSlidingSegmentedControl<String>(
                groupValue: _style,
                children: _styles.map(
                  (key, label) => MapEntry(key, Text(label)),
                ),
                onValueChanged: (v) {
                  if (!_locked && v != null) setState(() => _style = v);
                },
              ),
              const SizedBox(height: 16),
            ],
          ),
        ),
        const SizedBox(height: 10),
        Text(
          '热词可帮助整理纪要和会后转录。实时转录暂不使用热词。',
          style: TextStyle(
            fontSize: 13,
            height: 1.45,
            color: PerchInk.muted.resolveFrom(context),
          ),
        ),
      ],
    );
  }

  Widget _ready(RowData meeting) {
    final data = meeting['context'] as RowData;
    final people = data['participants'] as List<String>;
    final terms = data['glossary'] as List<String>;
    return Reveal(
      child: PerchPanel(
        padding: const EdgeInsets.symmetric(vertical: 30, horizontal: 12),
        child: Column(
          children: [
            const ColorGlyph(
              CupertinoIcons.check_mark_circled_solid,
              PerchInk.teal,
              size: 60,
            ),
            const SizedBox(height: 18),
            Text(
              meeting['title'] as String,
              textAlign: TextAlign.center,
              style: const TextStyle(fontSize: 23, fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 12),
            Text(
              [
                if (people.isNotEmpty) '${people.length} 位参会人',
                if (terms.isNotEmpty) '${terms.length} 个热词',
                '${_styles[_style]}纪要',
              ].join(' · '),
              textAlign: TextAlign.center,
              style: TextStyle(
                fontSize: 15,
                color: PerchInk.muted.resolveFrom(context),
              ),
            ),
            const SizedBox(height: 22),
            Text(
              _saved ? '已保存到电脑，可稍后从会议详情开始' : '资料暂存在本页，直接返回将放弃本次创建',
              textAlign: TextAlign.center,
              style: TextStyle(
                fontSize: 14,
                height: 1.4,
                color: PerchInk.muted.resolveFrom(context),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _actions() {
    final ready = _meeting != null;
    final label = !ready
        ? '创建会议'
        : _online
        ? '开始实时转录'
        : '开始离线录音';
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_error != null)
          Semantics(
            liveRegion: true,
            child: Text(
              _error!,
              textAlign: TextAlign.center,
              style: TextStyle(
                color: PerchInk.coral.resolveFrom(context),
                fontSize: 15,
              ),
            ),
          )
        else if (!ready)
          Text(
            _online
                ? '保存到${_pc.machineName ?? "电脑"}，创建后再开始转录'
                : '电脑离线，可先在手机创建会议并录音',
            textAlign: TextAlign.center,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              fontSize: 14,
              color: PerchInk.muted.resolveFrom(context),
            ),
          ),
        const SizedBox(height: 10),
        PressFeedback(
          child: CupertinoButton(
            color: PerchInk.teal.resolveFrom(context),
            foregroundColor: PerchInk.dark(context)
                ? const Color(0xff082923)
                : CupertinoColors.white,
            borderRadius: BorderRadius.circular(16),
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 15),
            onPressed: _locked
                ? null
                : ready
                ? () => _leave(start: true)
                : _create,
            child: _saving
                ? const CupertinoActivityIndicator()
                : Text(
                    label,
                    style: const TextStyle(fontWeight: FontWeight.w600),
                  ),
          ),
        ),
        if (_saved)
          CupertinoButton(
            onPressed: () => _leave(start: false),
            child: const Text('稍后开始'),
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final ready = _meeting != null;
    return PopScope<RowData>(
      canPop: !_saving,
      child: CupertinoPageScaffold(
        backgroundColor: PerchInk.canvas.resolveFrom(context),
        navigationBar: CupertinoNavigationBar(
          middle: Text(
            !ready
                ? '新建会议'
                : _saved
                ? '会议已创建'
                : '离线会议已就绪',
          ),
          previousPageTitle: '返回',
        ),
        child: SafeArea(
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 620),
              child: Padding(
                padding: const EdgeInsets.fromLTRB(16, 0, 16, 10),
                child: LayoutBuilder(
                  builder: (context, size) {
                    final compact =
                        size.maxHeight <
                        250 * MediaQuery.textScalerOf(context).scale(1);
                    return Column(
                      children: [
                        Expanded(
                          child: SingleChildScrollView(
                            key: ValueKey(ready),
                            keyboardDismissBehavior:
                                ScrollViewKeyboardDismissBehavior.onDrag,
                            padding: const EdgeInsets.symmetric(vertical: 16),
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.stretch,
                              children: [
                                if (ready)
                                  Reveal(child: _ready(_meeting!))
                                else
                                  _form(),
                                if (compact) _actions(),
                              ],
                            ),
                          ),
                        ),
                        if (!compact) _actions(),
                      ],
                    );
                  },
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
