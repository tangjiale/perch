import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter/cupertino.dart';
import 'package:html/dom.dart' as dom;
import 'package:html/parser.dart' as html;
import 'package:url_launcher/url_launcher.dart';

import 'desktop.dart';
import 'perch_ui.dart';

final _markup = RegExp(
  r'</?[a-zA-Z][\w:-]*(?:\s[^<>]*)?/?>|<!--|<!doctype\s',
  caseSensitive: false,
);
final _attachment = RegExp(
  r'^(?:\{\d+\.(?:png|jpe?g|webp|gif)\}|%7b\d+\.(?:png|jpe?g|webp|gif)%7d)$',
  caseSensitive: false,
);
final _filePath = RegExp(
  r'(?:^|/)file-read-\d+\.(?:png|jpe?g|webp|gif)$',
  caseSensitive: false,
);
final _data = RegExp(
  r'^data:image/(png|jpeg|gif|webp);base64,',
  caseSensitive: false,
);
const _limit = 5 * 1024 * 1024;

Uri? _web(String? raw) {
  if (raw == null || raw.contains(RegExp(r'[\x00-\x20\\]'))) return null;
  final uri = Uri.tryParse(raw);
  if (uri == null ||
      !['http', 'https'].contains(uri.scheme) ||
      uri.host.isEmpty ||
      uri.userInfo.isNotEmpty) {
    return null;
  }
  return uri;
}

// 只向已配对电脑提交禅道附件引用。文件归属、同站校验由桌面端执行。
bool _reference(String raw) {
  if (raw.length > 2048) return false;
  final src = raw.trim();
  if (_attachment.hasMatch(src)) return true;
  final uri = Uri.tryParse(src);
  if (uri == null ||
      src.contains('\\') ||
      src.startsWith('//') ||
      (uri.hasScheme && _web(src) == null)) {
    return false;
  }
  if (_filePath.hasMatch(uri.path)) return true;
  if (uri.path.isNotEmpty &&
      !uri.path.endsWith('index.php') &&
      !uri.path.endsWith('/')) {
    return false;
  }
  try {
    final query = uri.queryParameters;
    return query['m'] == 'file' &&
        query['f'] == 'read' &&
        RegExp(r'^\d+$').hasMatch(query['fileID'] ?? '');
  } on FormatException {
    return false;
  }
}

Uint8List _decode(String url) {
  final prefix = _data.firstMatch(url);
  if (prefix == null || url.length - prefix.end > ((_limit + 2) ~/ 3) * 4) {
    throw const FormatException();
  }
  final bytes = base64Decode(url.substring(prefix.end));
  if (bytes.length < 12 || bytes.length > _limit) throw const FormatException();
  final head = latin1.decode(bytes.sublist(0, 12));
  final valid = switch (prefix[1]!.toLowerCase()) {
    'png' => head.startsWith('\x89PNG\r\n\x1a\n'),
    'jpeg' => head.startsWith('\xff\xd8\xff'),
    'gif' => head.startsWith('GIF87a') || head.startsWith('GIF89a'),
    'webp' => head.startsWith('RIFF') && head.endsWith('WEBP'),
    _ => false,
  };
  if (!valid) throw const FormatException();
  return bytes;
}

const _blocks = {
  'p',
  'div',
  'blockquote',
  'pre',
  'h1',
  'h2',
  'h3',
  'h4',
  'h5',
  'h6',
  'ul',
  'ol',
  'li',
  'table',
  'thead',
  'tbody',
  'tr',
  'hr',
};
const _allowed = {
  ..._blocks,
  'br',
  'span',
  'strong',
  'b',
  'em',
  'i',
  'u',
  's',
  'strike',
  'code',
  'a',
  'img',
  'th',
  'td',
};
const _ignored = {
  'script',
  'style',
  'iframe',
  'object',
  'embed',
  'svg',
  'math',
  'template',
  'noscript',
  'head',
  'title',
  'audio',
  'video',
  'canvas',
  'textarea',
  'button',
  'select',
};

/// 仅使用原生 Flutter 控件。预览数据不会写入 DOM，编辑时只序列化白名单节点。
class _Document {
  final root = dom.DocumentFragment();
  final originals = <dom.Text, String>{};
  final String raw;
  int _count = 0;
  _Document(this.raw) {
    _copy(html.parseFragment(raw), root, 0);
    if (originals.isEmpty) {
      final text = dom.Text('');
      root.append(dom.Element.tag('p')..append(text));
      originals[text] = '';
    }
  }

  void _copy(dom.Node source, dom.Node output, int depth) {
    if (depth > 64) throw const FormatException();
    for (final node in source.nodes) {
      if (++_count > 4096) throw const FormatException();
      if (node is dom.Text) {
        final text = dom.Text(node.data);
        output.append(text);
        if (text.data.trim().isNotEmpty) originals[text] = text.data;
        continue;
      }
      if (node is! dom.Element || _ignored.contains(node.localName)) continue;
      final tag = node.localName!;
      if (!_allowed.contains(tag)) {
        _copy(node, output, depth + 1);
        continue;
      }
      final element = dom.Element.tag(tag);
      for (final attr in const [
        'title',
        'alt',
        'colspan',
        'rowspan',
        'width',
        'height',
        'start',
      ]) {
        final value = node.attributes[attr];
        if (value != null) element.attributes[attr] = value;
      }
      final href = node.attributes['href'];
      if (tag == 'a' && _web(href) != null) element.attributes['href'] = href!;
      if (tag == 'img') {
        final src = node.attributes['src'] ?? '';
        if (_data.hasMatch(src) || _reference(src)) {
          element.attributes['src'] = src;
        }
      }
      output.append(element);
      _copy(node, element, depth + 1);
    }
  }

  String get value => originals.entries.every((e) => e.key.data == e.value)
      ? raw
      : root.outerHtml;
}

enum BodyKind {
  task('备注', '/task-image'),
  bug('复现步骤', '/bug-image'),
  requirement('需求描述', null);

  const BodyKind(this.label, this.imagePath);
  final String label;
  final String? imagePath;
}

bool containsRichText(String value) => _markup.hasMatch(value);

/// 工作项转为提问草稿时只提取可见正文，附件地址、HTML 属性不会进入提示词。
String workItemText(String value) {
  if (!containsRichText(value)) return value.trim();
  final buffer = StringBuffer();
  void visit(dom.Node node) {
    if (node is dom.Text) {
      buffer.write(node.data);
      return;
    }
    final tag = node is dom.Element ? node.localName : null;
    if (tag == 'img') buffer.write('【图片见原工作项】');
    for (final child in node.nodes) {
      visit(child);
    }
    if (tag == 'br' || _blocks.contains(tag)) buffer.writeln();
    if (tag == 'td' || tag == 'th') buffer.write(' ');
  }

  visit(_Document(value).root);
  return buffer.toString().trim();
}

typedef _PreviewImage = ({Future<Uint8List> bytes, String? alt});

class RichBodyField extends StatefulWidget {
  const RichBodyField({
    super.key,
    required this.kind,
    required this.pc,
    required this.row,
    required this.controller,
    required this.readOnly,
  });
  final BodyKind kind;
  final Desktop pc;
  final RowData row;
  final TextEditingController controller;
  final bool readOnly;
  @override
  State<RichBodyField> createState() => _RichBodyFieldState();
}

class _RichBodyFieldState extends State<RichBodyField> {
  _Document? _doc;
  bool _editing = false, _invalid = false;
  late String _published;
  late String? _owner;
  final _images = <String, Future<Uint8List>>{};
  // 桌面端同时最多处理四个请求，图片最多占用两个，给录音和其他操作留出空间。
  final _downloads = [Future<void>.value(), Future<void>.value()];
  int _nextDownload = 0;

  @override
  void initState() {
    super.initState();
    _reset();
    widget.controller.addListener(_externalChange);
  }

  @override
  void didUpdateWidget(RichBodyField oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.kind != oldWidget.kind ||
        widget.controller != oldWidget.controller ||
        widget.row['id'] != oldWidget.row['id'] ||
        widget.pc != oldWidget.pc) {
      oldWidget.controller.removeListener(_externalChange);
      _reset();
      widget.controller.addListener(_externalChange);
    }
  }

  @override
  void dispose() {
    widget.controller.removeListener(_externalChange);
    super.dispose();
  }

  void _externalChange() {
    if (widget.controller.text == _published) return;
    if (_doc == null &&
        !_invalid &&
        !containsRichText(widget.controller.text)) {
      _published = widget.controller.text;
      return;
    }
    setState(_reset);
  }

  void _reset() {
    _owner = widget.pc.owner;
    _images.clear();
    _editing = false;
    _invalid = false;
    _published = widget.controller.text;
    _doc = null;
    if (containsRichText(_published)) {
      try {
        _doc = _Document(_published);
      } on FormatException {
        _invalid = true;
      }
    }
  }

  Future<Uint8List> _load(String src) async {
    if (_data.hasMatch(src)) return _decode(src);
    final path = widget.kind.imagePath;
    if (path == null || widget.row['source'] == 'local') {
      throw const FormatException();
    }
    final id = widget.row['id'];
    final pc = widget.pc;
    final owner = _owner;
    if (id is! String || id.isEmpty || owner != pc.owner) {
      throw const FormatException();
    }
    final doc = _doc;
    final slot = _nextDownload++ % _downloads.length;
    final request = _downloads[slot].then((_) {
      if (!mounted || doc != _doc || owner != pc.owner) {
        throw const FormatException();
      }
      return pc.post(path, {'id': id, 'source': src});
    });
    // 下载失败只反馈给当前图片，后续图片仍可继续。
    _downloads[slot] = request.then<void>((_) {}, onError: (Object _) {});
    final result = await request;
    if (!mounted ||
        doc != _doc ||
        owner != pc.owner ||
        result is! RowData ||
        result['dataUrl'] is! String) {
      throw const FormatException();
    }
    return _decode(result['dataUrl']);
  }

  Widget _image(dom.Element node, List<_PreviewImage> gallery) {
    final src = node.attributes['src'];
    if (src == null ||
        (!_data.hasMatch(src) &&
            (widget.kind.imagePath == null ||
                widget.row['source'] == 'local'))) {
      return const Text(
        '已拦截不支持的图片',
        style: TextStyle(color: CupertinoColors.secondaryLabel),
      );
    }
    if (_owner != widget.pc.owner) return const Text('电脑已切换，请重新打开详情');
    // 按正文顺序保留每次引用。轮播只复用已校验的加载流程，不再解析或请求地址。
    final index = gallery.length;
    final image = (
      bytes: _images.putIfAbsent(src, () => _load(src)),
      alt: node.attributes['alt'],
    );
    gallery.add(image);
    final doc = _doc;
    bool current() => mounted && doc == _doc && _owner == widget.pc.owner;
    Widget retry() => CupertinoButton(
      padding: EdgeInsets.zero,
      onPressed: () => setState(() {
        _images.remove(src);
      }),
      child: const Text('图片加载失败，重试'),
    );
    return FutureBuilder<Uint8List>(
      future: image.bytes,
      builder: (context, snapshot) {
        if (!current()) return const Text('电脑已切换，请重新打开详情');
        if (snapshot.connectionState != ConnectionState.done) {
          return const CupertinoActivityIndicator();
        }
        final bytes = snapshot.data;
        if (bytes == null) return retry();
        return _Picture(
          bytes: bytes,
          alt: image.alt,
          onTap: () {
            if (!current()) return;
            Navigator.of(context).push(
              CupertinoPageRoute<void>(
                fullscreenDialog: true,
                builder: (_) => _PicturePreview(gallery, index, current),
              ),
            );
          },
          onError: retry,
        );
      },
    );
  }

  Future<void> _open(Uri uri) async {
    try {
      if (await launchUrl(uri, mode: LaunchMode.externalApplication)) return;
    } catch (_) {
      // 平台异常可能包含链接参数，不向界面回显。
    }
    if (!mounted) return;
    await showCupertinoDialog<void>(
      context: context,
      builder: (c) => CupertinoAlertDialog(
        title: const Text('无法打开链接'),
        actions: [
          CupertinoDialogAction(
            onPressed: () => Navigator.pop(c),
            child: const Text('好'),
          ),
        ],
      ),
    );
  }

  List<Widget> _content(_Document doc, bool edit) {
    var rows = <Widget>[];
    final gallery = <_PreviewImage>[];
    final line = <Widget>[];
    void flush() {
      if (line.isEmpty) return;
      rows.add(
        Padding(
          padding: const EdgeInsets.symmetric(vertical: 3),
          child: Wrap(
            crossAxisAlignment: WrapCrossAlignment.center,
            children: line.toList(),
          ),
        ),
      );
      line.clear();
    }

    void walk(dom.Node parent, TextStyle style, Uri? link) {
      int number = int.tryParse(parent.attributes['start'] ?? '') ?? 1;
      for (final node in parent.nodes) {
        if (node is dom.Text) {
          if (edit && doc.originals.containsKey(node)) {
            flush();
            rows.add(
              _EditableNode(
                key: ObjectKey(node),
                node: node,
                style: style,
                onChanged: (value) {
                  if (widget.readOnly || _doc != doc) return;
                  node.data = value;
                  _published = doc.value;
                  widget.controller.text = _published;
                },
              ),
            );
          } else if (node.data.trim().isNotEmpty || line.isNotEmpty) {
            final text = Text(node.data, style: style);
            line.add(
              link == null
                  ? text
                  : Semantics(
                      link: true,
                      child: GestureDetector(
                        onTap: () => _open(link),
                        child: text,
                      ),
                    ),
            );
          }
          continue;
        }
        if (node is! dom.Element) continue;
        final tag = node.localName!;
        if (tag == 'br') {
          if (line.isEmpty) {
            rows.add(const SizedBox(height: 18));
          } else {
            flush();
          }
          continue;
        }
        if (tag == 'hr') {
          flush();
          rows.add(
            Container(
              margin: const EdgeInsets.symmetric(vertical: 8),
              color: PerchInk.rule.resolveFrom(context),
              height: 1,
            ),
          );
          continue;
        }
        if (_blocks.contains(tag) || tag == 'img') flush();
        if (tag == 'img') {
          rows.add(_image(node, gallery));
          continue;
        }
        // 单元格复用正文渲染，保留链接、图片和编辑节点。宽表仅在表格内部滚动。
        if (tag == 'table') {
          final outer = rows;
          final table = <Widget>[];
          final trs = node.children.expand(
            (child) => child.localName == 'tr'
                ? [child]
                : child.children.where((e) => e.localName == 'tr'),
          );
          for (final tr in trs) {
            final cells = <Widget>[];
            for (final cell in tr.children) {
              rows = [];
              final header = cell.localName == 'th';
              walk(
                cell,
                header ? style.copyWith(fontWeight: FontWeight.w600) : style,
                link,
              );
              flush();
              cells.add(
                Container(
                  width: 148,
                  padding: const EdgeInsets.all(8),
                  decoration: BoxDecoration(
                    color: header
                        ? CupertinoColors.tertiarySystemFill.resolveFrom(
                            context,
                          )
                        : null,
                    border: Border.all(
                      width: .5,
                      color: PerchInk.rule.resolveFrom(context),
                    ),
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: rows,
                  ),
                ),
              );
            }
            table.add(
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: cells,
              ),
            );
          }
          rows = outer;
          rows.add(
            SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: table,
              ),
            ),
          );
          continue;
        }
        if (tag == 'li') {
          line.add(
            Text(
              parent is dom.Element && parent.localName == 'ol'
                  ? '${number++}. '
                  : '• ',
            ),
          );
        }
        final target = _web(node.attributes['href']) ?? link;
        final next = switch (tag) {
          'strong' ||
          'b' ||
          'th' => style.copyWith(fontWeight: FontWeight.w600),
          'h1' || 'h2' || 'h3' || 'h4' || 'h5' || 'h6' => style.copyWith(
            fontWeight: FontWeight.w600,
            fontSize: 26 - int.parse(tag[1]) * 1.5,
          ),
          'pre' || 'code' => style.copyWith(
            fontFamily: 'monospace',
            backgroundColor: CupertinoColors.tertiarySystemFill.resolveFrom(
              context,
            ),
          ),
          'blockquote' => style.copyWith(
            color: CupertinoColors.secondaryLabel.resolveFrom(context),
          ),
          'i' || 'em' => style.copyWith(fontStyle: FontStyle.italic),
          's' ||
          'strike' => style.copyWith(decoration: TextDecoration.lineThrough),
          'u' => style.copyWith(decoration: TextDecoration.underline),
          'a' when target != null => style.copyWith(
            color: PerchInk.accent.resolveFrom(context),
            decoration: TextDecoration.underline,
          ),
          _ => style,
        };
        walk(node, next, target);
        if (_blocks.contains(tag)) flush();
      }
    }

    walk(
      doc.root,
      TextStyle(
        color: PerchInk.ink.resolveFrom(context),
        fontSize: 16,
        height: 1.45,
      ),
      null,
    );
    flush();
    return rows.isEmpty
        ? [
            Text(
              '暂无${widget.kind.label}',
              style: TextStyle(
                color: PerchInk.muted.resolveFrom(context),
                fontSize: 15,
              ),
            ),
          ]
        : rows;
  }

  @override
  Widget build(BuildContext context) {
    final doc = _doc;
    final edit = _editing && !widget.readOnly;
    final icon = switch (widget.kind) {
      BodyKind.task => CupertinoIcons.doc_text,
      BodyKind.bug => CupertinoIcons.list_number,
      BodyKind.requirement => CupertinoIcons.doc_plaintext,
    };
    return PerchPanel(
      padding: const EdgeInsets.fromLTRB(14, 12, 14, 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              ColorGlyph(icon, PerchInk.accent, size: 28),
              const SizedBox(width: 10),
              Expanded(
                child: Text(
                  widget.kind.label,
                  style: TextStyle(
                    color: PerchInk.ink.resolveFrom(context),
                    fontWeight: FontWeight.w600,
                    fontSize: 15,
                  ),
                ),
              ),
              if (doc != null && !widget.readOnly)
                Flexible(
                  child: Align(
                    alignment: Alignment.centerRight,
                    child: PressFeedback(
                      child: CupertinoButton(
                        minimumSize: const Size(44, 38),
                        padding: EdgeInsets.zero,
                        onPressed: () => setState(() => _editing = !_editing),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Icon(
                              edit
                                  ? CupertinoIcons.eye_fill
                                  : CupertinoIcons.pencil,
                              color: PerchInk.accent.resolveFrom(context),
                              size: 16,
                            ),
                            const SizedBox(width: 4),
                            Flexible(
                              child: Text(
                                edit ? '预览' : '编辑正文',
                                style: TextStyle(
                                  fontSize: 14,
                                  color: PerchInk.accent.resolveFrom(context),
                                  fontWeight: FontWeight.w500,
                                ),
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
            ],
          ),
          const SizedBox(height: 8),
          if (_invalid)
            Text(
              '正文结构过于复杂，请在桌面端查看',
              style: TextStyle(
                fontSize: 15,
                color: PerchInk.muted.resolveFrom(context),
              ),
            )
          else if (doc == null)
            CupertinoTextField(
              controller: widget.controller,
              readOnly: widget.readOnly,
              decoration: null,
              style: TextStyle(
                color: PerchInk.ink.resolveFrom(context),
                fontSize: 16,
                height: 1.45,
              ),
              padding: const EdgeInsets.symmetric(vertical: 3),
              minLines: 5,
              maxLines: null,
              placeholder: '输入${widget.kind.label}',
              placeholderStyle: TextStyle(
                color: PerchInk.muted.resolveFrom(context),
                fontSize: 16,
              ),
            )
          else
            ..._content(doc, edit),
        ],
      ),
    );
  }
}

class _EditableNode extends StatefulWidget {
  const _EditableNode({
    super.key,
    required this.node,
    required this.style,
    required this.onChanged,
  });
  final dom.Text node;
  final TextStyle style;
  final ValueChanged<String> onChanged;
  @override
  State<_EditableNode> createState() => _EditableNodeState();
}

class _EditableNodeState extends State<_EditableNode> {
  late final _controller = TextEditingController(text: widget.node.data);
  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => CupertinoTextField(
    controller: _controller,
    style: widget.style,
    padding: const EdgeInsets.all(10),
    decoration: BoxDecoration(
      color: PerchInk.canvas.resolveFrom(context),
      borderRadius: BorderRadius.circular(10),
      border: Border.all(width: .5, color: PerchInk.rule.resolveFrom(context)),
    ),
    maxLines: null,
    placeholder: '输入正文',
    onChanged: widget.onChanged,
  );
}

ImageProvider _pictureProvider(Uint8List bytes) => ResizeImage(
  MemoryImage(bytes),
  width: 1600,
  height: 1600,
  policy: ResizeImagePolicy.fit,
);

class _Picture extends StatelessWidget {
  const _Picture({
    required this.bytes,
    required this.alt,
    required this.onTap,
    required this.onError,
  });
  final Uint8List bytes;
  final String? alt;
  final VoidCallback onTap;
  final Widget Function() onError;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    label: '放大查看图片',
    child: PressFeedback(
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Container(
          margin: const EdgeInsets.symmetric(vertical: 6),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(12),
            color: PerchInk.canvas.resolveFrom(context),
          ),
          clipBehavior: Clip.antiAlias,
          constraints: const BoxConstraints(
            minWidth: 48,
            minHeight: 48,
            maxHeight: 220,
          ),
          child: Image(
            image: _pictureProvider(bytes),
            fit: BoxFit.contain,
            semanticLabel: alt,
            errorBuilder: (_, _, _) => onError(),
          ),
        ),
      ),
    ),
  );
}

class _PicturePreview extends StatefulWidget {
  const _PicturePreview(this.images, this.initialIndex, this.current);
  final List<_PreviewImage> images;
  final int initialIndex;
  final bool Function() current;

  @override
  State<_PicturePreview> createState() => _PicturePreviewState();
}

class _PicturePreviewState extends State<_PicturePreview> {
  late int index = widget.initialIndex;
  late final pages = PageController(initialPage: index);
  final transform = TransformationController();
  bool zoomed = false;

  @override
  void initState() {
    super.initState();
    transform.addListener(() {
      final enlarged = transform.value.getMaxScaleOnAxis() > 1.001;
      if (enlarged != zoomed) setState(() => zoomed = enlarged);
    });
  }

  @override
  void dispose() {
    pages.dispose();
    transform.dispose();
    super.dispose();
  }

  void resetZoom() => transform.value = Matrix4.identity();

  void goTo(int page) {
    resetZoom();
    final duration = PerchMotion.duration(context);
    if (duration == Duration.zero) {
      pages.jumpToPage(page);
    } else {
      pages.animateToPage(page, duration: duration, curve: PerchMotion.settle);
    }
  }

  Widget arrow(int offset) {
    final page = index + offset;
    final enabled = page >= 0 && page < widget.images.length;
    return PressFeedback(
      child: CupertinoButton(
        padding: EdgeInsets.zero,
        onPressed: enabled ? () => goTo(page) : null,
        child: Icon(
          offset < 0
              ? CupertinoIcons.chevron_left
              : CupertinoIcons.chevron_right,
          semanticLabel: offset < 0 ? '上一张' : '下一张',
          size: 20,
          color: (enabled ? PerchInk.accent : PerchInk.rule).resolveFrom(
            context,
          ),
        ),
      ),
    );
  }

  Widget picture(BuildContext context, int i) {
    final image = widget.images[i];
    return FutureBuilder<Uint8List>(
      future: image.bytes,
      builder: (context, snapshot) {
        if (!widget.current()) return const Center(child: Text('请重新打开详情'));
        if (snapshot.connectionState != ConnectionState.done) {
          return const Center(child: CupertinoActivityIndicator());
        }
        final bytes = snapshot.data;
        if (bytes == null) return const Center(child: Text('加载失败，请返回正文重试'));
        return Image(
          image: _pictureProvider(bytes),
          fit: BoxFit.contain,
          semanticLabel: image.alt,
          errorBuilder: (_, _, _) => const Center(child: Text('图片无法显示')),
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final count = widget.images.length;
    return CupertinoPageScaffold(
      backgroundColor: PerchInk.canvas,
      navigationBar: CupertinoNavigationBar(
        backgroundColor: PerchInk.solid(context) ? PerchInk.surface : null,
        leading: CupertinoButton(
          padding: EdgeInsets.zero,
          onPressed: () => Navigator.pop(context),
          child: const Icon(
            CupertinoIcons.xmark,
            semanticLabel: '关闭预览',
            size: 20,
          ),
        ),
        middle: const Text('图片预览'),
        trailing: zoomed
            ? CupertinoButton(
                padding: EdgeInsets.zero,
                onPressed: resetZoom,
                child: const Text('还原'),
              )
            : null,
      ),
      child: SafeArea(
        child: Column(
          children: [
            Expanded(
              // 原尺寸优先让内层分页响应横滑，放大后由外层接管平移。
              child: InteractiveViewer(
                transformationController: transform,
                maxScale: 6,
                panEnabled: zoomed,
                child: PageView.builder(
                  controller: pages,
                  physics: zoomed || count == 1
                      ? const NeverScrollableScrollPhysics()
                      : const ClampingScrollPhysics(),
                  itemCount: count,
                  onPageChanged: (i) => setState(() => index = i),
                  itemBuilder: picture,
                ),
              ),
            ),
            if (count > 1)
              Padding(
                padding: const EdgeInsets.all(12),
                child: PerchPanel(
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      arrow(-1),
                      Flexible(
                        child: Semantics(
                          liveRegion: true,
                          label: '第 ${index + 1} 张，共 $count 张',
                          excludeSemantics: true,
                          child: Text(
                            '${index + 1} / $count',
                            style: TextStyle(
                              fontSize: 15,
                              fontWeight: FontWeight.w600,
                              color: PerchInk.ink.resolveFrom(context),
                              fontFeatures: const [
                                FontFeature.tabularFigures(),
                              ],
                            ),
                          ),
                        ),
                      ),
                      arrow(1),
                    ],
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}
