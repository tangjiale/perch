import 'dart:async';

import 'package:flutter/cupertino.dart';
import 'package:flutter/services.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
import 'package:markdown/markdown.dart' as md;
import 'package:url_launcher/url_launcher.dart';

import 'perch_ui.dart';

const _mono = TextStyle(
  fontFamily: 'monospace',
  fontFamilyFallback: ['Menlo', 'Courier', 'Roboto Mono'],
  fontSize: 14,
  height: 1.55,
);

class AgentMarkdown extends StatelessWidget {
  const AgentMarkdown(this.text, {super.key, this.imageBuilder});

  final String text;
  final Widget Function(String source, String? alt)? imageBuilder;

  @override
  Widget build(BuildContext context) {
    final ink = PerchInk.ink.resolveFrom(context);
    final accent = PerchInk.accent.resolveFrom(context);
    final muted = PerchInk.muted.resolveFrom(context);
    final rule = PerchInk.rule.resolveFrom(context);
    final body = TextStyle(color: ink, fontSize: 16, height: 1.65);
    final cell = body.copyWith(fontSize: 14, height: 1.5);
    TextStyle heading(double size) => body.copyWith(
      fontWeight: FontWeight.w600,
      fontSize: size,
      height: 1.38,
    );

    return _Images(
      builder: imageBuilder,
      child: MarkdownBody(
        data: text,
        fitContent: false,
        extensionSet: md.ExtensionSet.gitHubFlavored,
        inlineSyntaxes: [_RawImageSyntax(), _LinkSyntax()],
        builders: {'pre': _PreBuilder(), 'img': _ImageElementBuilder()},
        onTapLink: (_, href, _) => _openLink(href),
        checkboxBuilder: (checked) => Icon(
          checked
              ? CupertinoIcons.checkmark_square_fill
              : CupertinoIcons.square,
          color: checked ? accent : muted,
          size: 17,
          semanticLabel: checked ? '已完成' : '未完成',
        ),
        styleSheetTheme: MarkdownStyleSheetBaseTheme.cupertino,
        styleSheet: MarkdownStyleSheet(
          p: body,
          h1: heading(24),
          h2: heading(21),
          h3: heading(19),
          h4: heading(17),
          h5: heading(16),
          h6: heading(15),
          blockSpacing: 10,
          listIndent: 22,
          listBullet: body,
          strong: const TextStyle(fontWeight: FontWeight.w700),
          a: TextStyle(color: accent, decoration: TextDecoration.underline),
          // 保留原生行内文本流，长路径可以换行，链接中的代码仍能点击。
          code: _mono.copyWith(
            color: ink,
            fontWeight: FontWeight.w500,
            backgroundColor: ink.withValues(
              alpha: PerchInk.dark(context) ? .1 : .065,
            ),
          ),
          codeblockDecoration: BoxDecoration(
            color: PerchInk.canvas.resolveFrom(context),
            borderRadius: BorderRadius.circular(12),
            border: Border.all(color: rule),
          ),
          blockquote: body.copyWith(color: muted),
          blockquotePadding: const EdgeInsets.symmetric(
            horizontal: 12,
            vertical: 2,
          ),
          blockquoteDecoration: BoxDecoration(
            border: Border(left: BorderSide(width: 3, color: rule)),
          ),
          horizontalRuleDecoration: BoxDecoration(
            border: Border(top: BorderSide(color: rule)),
          ),
          tableHead: cell.copyWith(fontWeight: FontWeight.w600),
          tableHeadAlign: TextAlign.left,
          tableBody: cell,
          tableBorder: TableBorder.all(color: rule),
          tableCellsPadding: const EdgeInsets.symmetric(
            horizontal: 10,
            vertical: 6,
          ),
          tableHeadCellsDecoration: BoxDecoration(
            color: ink.withValues(alpha: .055),
          ),
          tableCellsDecoration: const BoxDecoration(),
          // 固定列宽让表格内部横滑，长文本仍能在单元格内换行。
          tableColumnWidth: FixedColumnWidth(
            (MediaQuery.textScalerOf(context).scale(14) * 10).clamp(
              144.0,
              240.0,
            ),
          ),
        ),
      ),
    );
  }
}

Uri? _externalUri(String? href) {
  if (href == null || href.contains(RegExp(r'[\x00-\x20\\]'))) return null;
  final uri = Uri.tryParse(href);
  if (uri == null || uri.userInfo.isNotEmpty) return null;
  final allowed = switch (uri.scheme) {
    'http' || 'https' => uri.host.isNotEmpty,
    'mailto' => !uri.hasAuthority && uri.path.isNotEmpty,
    _ => false,
  };
  return allowed ? uri : null;
}

// 与桌面端一致，禁止打开的链接仅显示正文，保留其内部排版。
class _LinkSyntax extends md.LinkSyntax {
  @override
  md.Node createNode(
    String destination,
    String? title, {
    required List<md.Node> Function() getChildren,
  }) {
    final link = super.createNode(destination, title, getChildren: getChildren);
    if (link is md.Element && _externalUri(link.attributes['href']) == null) {
      return md.Element('span', link.children);
    }
    return link;
  }
}

Future<void> _openLink(String? href) async {
  // 点击时也检查自动识别的链接。
  final uri = _externalUri(href);
  if (uri == null) return;
  try {
    await launchUrl(uri, mode: LaunchMode.externalApplication);
  } catch (_) {
    // 平台错误可能包含完整 URL，禁止回显。
  }
}

// 默认图片回调会先编码路径、解析 Uri 并移除片段。保留解析器读到的原始引用。
class _RawImageSyntax extends md.ImageSyntax {
  // 解析器在 createNode 之前已把 <...> 内的空格转为 %20。
  // 回读已确认的图片目标，避免误解码文件名中原本就有的 %20。
  static final _bracketed = RegExp(r'\(\s*<((?:\\.|[^\\>])*)>');

  @override
  Iterable<md.Node>? close(
    md.InlineParser parser,
    md.SimpleDelimiter opener,
    md.Delimiter? closer, {
    String? tag,
    required List<md.Node> Function() getChildren,
  }) {
    final start = parser.pos + 1;
    final nodes = super.close(
      parser,
      opener,
      closer,
      tag: tag,
      getChildren: getChildren,
    );
    if (nodes == null || parser.pos <= start) return nodes;
    final raw = _bracketed.matchAsPrefix(parser.source, start)?[1];
    if (nodes.firstOrNull case md.Element image
        when raw != null && image.tag == 'img') {
      image.attributes['src'] = raw;
    }
    return nodes;
  }

  @override
  md.Element createNode(
    String destination,
    String? title, {
    required List<md.Node> Function() getChildren,
  }) =>
      super.createNode('', null, getChildren: getChildren)
        ..attributes['src'] = destination;
}

// 同一段 Markdown 可能在不同会话复用。单独订阅回调，避免沿用缓存中的旧会话。
class _Images extends InheritedWidget {
  const _Images({required this.builder, required super.child});
  final Widget Function(String source, String? alt)? builder;

  @override
  bool updateShouldNotify(_Images oldWidget) => builder != oldWidget.builder;
}

class _ImageElementBuilder extends MarkdownElementBuilder {
  @override
  Widget visitElementAfterWithContext(
    BuildContext context,
    md.Element element,
    TextStyle? preferredStyle,
    TextStyle? parentStyle,
  ) {
    final source = element.attributes['src'] ?? '';
    final alt = element.attributes['alt'];
    return Builder(
      builder: (context) {
        final builder = context
            .dependOnInheritedWidgetOfExactType<_Images>()!
            .builder;
        if (builder != null) return builder(source, alt);
        return Text(
          alt?.trim().isNotEmpty == true ? '[图片 · $alt]' : '[图片]',
          style: TextStyle(
            color: PerchInk.muted.resolveFrom(context),
            fontSize: 14,
          ),
        );
      },
    );
  }
}

class _PreBuilder extends MarkdownElementBuilder {
  static final _language = RegExp(r'language-([a-zA-Z0-9_+#.-]+)');

  @override
  Widget visitElementAfterWithContext(
    BuildContext context,
    md.Element element,
    TextStyle? preferredStyle,
    TextStyle? parentStyle,
  ) {
    final code = element.children?.whereType<md.Element>().firstOrNull;
    final language =
        _language.firstMatch(code?.attributes['class'] ?? '')?[1] ?? 'code';
    final raw = element.textContent.replaceFirst(RegExp(r'\n$'), '');
    return _CodeBlock(language, raw);
  }
}

class _CodeBlock extends StatefulWidget {
  const _CodeBlock(this.language, this.code);
  final String language;
  final String code;

  @override
  State<_CodeBlock> createState() => _CodeBlockState();
}

class _CodeBlockState extends State<_CodeBlock> {
  final scroll = ScrollController();

  @override
  void dispose() {
    scroll.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final ink = PerchInk.ink.resolveFrom(context);
    final muted = PerchInk.muted.resolveFrom(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          decoration: BoxDecoration(
            color: ink.withValues(alpha: .04),
            border: Border(
              bottom: BorderSide(color: PerchInk.rule.resolveFrom(context)),
            ),
          ),
          padding: const EdgeInsets.only(left: 12, right: 6),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Expanded(
                child: Text(
                  widget.language,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: muted,
                    fontSize: 13,
                    fontWeight: FontWeight.w500,
                    fontFamily: 'monospace',
                  ),
                ),
              ),
              Flexible(
                child: AgentCopyButton(widget.code, '复制代码', showLabel: true),
              ),
            ],
          ),
        ),
        CupertinoScrollbar(
          controller: scroll,
          child: SingleChildScrollView(
            controller: scroll,
            scrollDirection: Axis.horizontal,
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            child: Text(
              widget.code,
              softWrap: false,
              style: _mono.copyWith(color: ink),
            ),
          ),
        ),
      ],
    );
  }
}

class AgentCopyButton extends StatefulWidget {
  const AgentCopyButton(
    this.text,
    this.description, {
    this.showLabel = false,
    this.share = false,
    super.key,
  });
  final String text, description;
  final bool showLabel, share;

  @override
  State<AgentCopyButton> createState() => _AgentCopyButtonState();
}

class _AgentCopyButtonState extends State<AgentCopyButton> {
  Timer? reset;
  String label = '复制';

  @override
  void didUpdateWidget(AgentCopyButton oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.text != widget.text) {
      reset?.cancel();
      label = '复制';
    }
  }

  Future<void> copy() async {
    final code = widget.text;
    String result;
    try {
      await Clipboard.setData(ClipboardData(text: code));
      result = widget.share ? '已复制 Markdown' : '已复制';
    } catch (_) {
      result = '复制失败';
    }
    if (!mounted || code != widget.text) return;
    reset?.cancel();
    setState(() => label = result);
    reset = Timer(const Duration(milliseconds: 1400), () {
      setState(() => label = '复制');
    });
  }

  @override
  void dispose() {
    reset?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final idle = label == '复制';
    final failed = label == '复制失败';
    final color =
        (failed
                ? PerchInk.coral
                : idle && !widget.showLabel
                ? PerchInk.muted
                : PerchInk.accent)
            .resolveFrom(context);
    return PressFeedback(
      child: CupertinoButton(
        minimumSize: const Size(36, 36),
        padding: const EdgeInsets.symmetric(horizontal: 6),
        onPressed: copy,
        child: Semantics(
          label: idle ? widget.description : label,
          liveRegion: !idle,
          excludeSemantics: true,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                failed
                    ? CupertinoIcons.exclamationmark_circle
                    : !idle
                    ? CupertinoIcons.check_mark
                    : widget.share
                    ? CupertinoIcons.share
                    : CupertinoIcons.doc_on_doc,
                size: 16,
                color: color,
              ),
              if (widget.showLabel || !idle) ...[
                const SizedBox(width: 5),
                Flexible(
                  child: Text(
                    label,
                    style: TextStyle(color: color, fontSize: 13),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
