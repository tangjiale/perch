import 'dart:convert';
import 'dart:typed_data' show BytesBuilder;

import 'package:flutter/cupertino.dart';
import 'package:flutter/services.dart';

import 'agent_feed.dart';
import 'desktop.dart';
import 'perch_ui.dart';

String _sizeLabel(int bytes) {
  if (bytes < 1024) return '$bytes B';
  if (bytes < 1024 * 1024) return '${(bytes / 1024).ceil()} KB';
  return '${(bytes / (1024 * 1024)).toStringAsFixed(1)} MB';
}

class AgentFileButton extends StatefulWidget {
  const AgentFileButton(this.feed, this.message, this.file, {super.key});
  final AgentFeed feed;
  final RowData message;
  final RowData file;

  @override
  State<AgentFileButton> createState() => _AgentFileButtonState();
}

class _AgentFileButtonState extends State<AgentFileButton> {
  static const channel = MethodChannel('perch/agent-files');
  static const maxSize = 20 * 1024 * 1024;
  int? progress;
  String? error;
  String get name => widget.file['name'] as String? ?? '附件';

  Future<void> _open() async {
    if (progress != null) return;
    final feed = widget.feed;
    final conversation = feed.selected;
    final owner = feed.pc.owner;
    final message = widget.message['id'];
    final attachment = widget.file['id'];
    bool current() =>
        mounted &&
        feed.selected == conversation &&
        feed.pc.owner == owner &&
        !feed.denied &&
        widget.file['id'] == attachment &&
        widget.message['id'] == message &&
        ModalRoute.of(context)?.isCurrent != false;
    setState(() {
      progress = 0;
      error = null;
    });
    try {
      if (conversation == null || message == null || attachment == null) {
        throw const FormatException();
      }
      // 只在点按时取回受管附件。切换会话或离开页面后，不再继续取下一段。
      final buffer = BytesBuilder(copy: false);
      int? size;
      do {
        final part = await feed.pc.post('/agent/attachment', {
          'id': conversation,
          'messageId': message,
          'attachment': attachment,
          'offset': buffer.length,
        });
        if (!current()) return;
        size ??= part['size'] as int;
        final raw = part['bytes'] as String;
        if (size < 0 ||
            size > maxSize ||
            part['size'] != size ||
            part['offset'] != buffer.length ||
            raw.length > 1400000) {
          throw const FormatException();
        }
        final chunk = base64Decode(raw);
        if ((chunk.isEmpty && buffer.length < size) ||
            buffer.length + chunk.length > size) {
          throw const FormatException();
        }
        buffer.add(chunk);
        setState(
          () => progress = size == 0 ? 100 : (buffer.length * 100 ~/ size!),
        );
      } while (buffer.length < size);
      if (!current()) return;
      await channel.invokeMethod<void>('preview', {
        'name': name,
        'bytes': buffer.takeBytes(),
      });
    } catch (e) {
      if (!mounted) return;
      error = switch (e) {
        AgentRequestError(status: 403) => '请先在电脑上允许此手机访问 Agent',
        AgentRequestError(status: 409) => '附件不可用，请检查电脑上的文件和版本',
        PlatformException() ||
        MissingPluginException() => '无法预览，请检查是否有可打开此文件的应用',
        _ => '读取附件失败，请点按重试',
      };
    } finally {
      if (mounted) setState(() => progress = null);
    }
  }

  @override
  Widget build(BuildContext context) {
    final accent = PerchInk.accent.resolveFrom(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 6),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          CupertinoButton(
            onPressed: progress == null ? _open : null,
            color: PerchInk.surface.resolveFrom(context),
            disabledColor: PerchInk.surface.resolveFrom(context),
            borderRadius: BorderRadius.circular(10),
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 9),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                if (progress != null)
                  const CupertinoActivityIndicator(radius: 8)
                else
                  Icon(
                    CupertinoIcons.doc_text,
                    color: accent,
                    size: 18,
                    semanticLabel: '打开附件',
                  ),
                const SizedBox(width: 6),
                Flexible(
                  child: Text(
                    name,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 14,
                      color: PerchInk.ink.resolveFrom(context),
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                Text(
                  progress != null
                      ? '$progress%'
                      : _sizeLabel(widget.file['size'] ?? 0),
                  maxLines: 1,
                  style: TextStyle(
                    fontSize: 12,
                    color: PerchInk.muted.resolveFrom(context),
                  ),
                ),
                const SizedBox(width: 4),
                Icon(CupertinoIcons.chevron_right, size: 12, color: accent),
              ],
            ),
          ),
          if (error != null)
            Text(
              error!,
              style: TextStyle(
                fontSize: 12,
                color: PerchInk.muted.resolveFrom(context),
              ),
            ),
        ],
      ),
    );
  }
}
