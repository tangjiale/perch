import 'package:flutter/cupertino.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/agent_markdown.dart';
import 'package:perch_mobile/perch_ui.dart';

Future<void> showMarkdown(
  WidgetTester t,
  String text, {
  Brightness brightness = Brightness.light,
  Widget Function(String, String?)? imageBuilder,
}) async {
  await t.pumpWidget(
    CupertinoApp(
      theme: CupertinoThemeData(brightness: brightness),
      home: CupertinoPageScaffold(
        child: SingleChildScrollView(
          child: SizedBox(
            width: 265,
            child: AgentMarkdown(text, imageBuilder: imageBuilder),
          ),
        ),
      ),
    ),
  );
  await t.pumpAndSettle();
}

void main() {
  final messenger =
      TestWidgetsFlutterBinding.ensureInitialized().defaultBinaryMessenger;

  testWidgets('GFM 标题、引用、任务列表、删除线、内联代码在深浅主题中可读', (t) async {
    const markdown = '''
## 标题

> 摘录

- [x] 完成
- [ ] 待办

~~旧值~~

`print(1)`
''';
    for (final theme in Brightness.values) {
      await showMarkdown(t, markdown, brightness: theme);
      TextStyle? style(String value) =>
          t.widget<Text>(find.text(value)).textSpan?.style;
      expect(style('标题')?.fontWeight, FontWeight.w600);
      expect(
        style('摘录')?.color?.toARGB32(),
        (theme == Brightness.dark
                ? PerchInk.muted.darkColor
                : PerchInk.muted.color)
            .toARGB32(),
      );
      expect(find.byIcon(CupertinoIcons.checkmark_square_fill), findsOneWidget);
      expect(find.byIcon(CupertinoIcons.square), findsOneWidget);
      expect(style('旧值')?.decoration, TextDecoration.lineThrough);
      expect(style('print(1)')?.fontFamily, 'monospace');
      expect(find.text('复制'), findsNothing);
    }
  });

  testWidgets('窄屏表格与长代码各自在内部横滑，不撑开消息', (t) async {
    await showMarkdown(t, '''
| 名称 | 进度 | 说明 |
| --- | ---: | --- |
| 任务 | 80% | 较长的一段说明文字 |

~~~dart
final message = "a long code line that must not wrap in the chat";
~~~
''');
    expect(find.byType(Table), findsOneWidget);
    expect(find.text('说明', findRichText: true), findsOneWidget);
    expect(find.text('dart'), findsOneWidget);
    final horizontal = find.byWidgetPredicate(
      (w) => w is SingleChildScrollView && w.scrollDirection == Axis.horizontal,
    );
    expect(horizontal, findsNWidgets(2));
    for (var i = 0; i < 2; i++) {
      final view = horizontal.at(i);
      expect(t.getSize(view).width, lessThanOrEqualTo(265));
      final scrollable = find.descendant(
        of: view,
        matching: find.byType(Scrollable),
      );
      final position = t.state<ScrollableState>(scrollable).position;
      await t.drag(view, const Offset(-120, 0));
      await t.pumpAndSettle();
      expect(position.pixels, greaterThan(0));
    }
    expect(t.takeException(), isNull);
  });

  testWidgets('复制带语言的代码保留缩进、空行、特殊字符，反馈 1.4 秒后复位', (t) async {
    final copies = <String>[];
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') {
        copies.add(call.arguments['text']);
      }
      return null;
    });
    addTearDown(
      () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
    );
    const code = '  a < b && b > 0;  \n\n  print("&amp;");\n';
    await showMarkdown(
      t,
      '```c++ filename=demo.cpp\n$code\n```\n\n```\n其他\n```',
    );
    expect(find.text('c++'), findsOneWidget);
    expect(find.text('code'), findsOneWidget);
    expect(copies, isEmpty);
    await t.tap(find.text('复制').first);
    await t.pump();
    expect(copies, [code]);
    expect(find.text('已复制'), findsOneWidget);
    expect(find.text('复制'), findsOneWidget);
    await t.pump(const Duration(milliseconds: 1400));
    expect(find.text('复制'), findsNWidgets(2));
  });

  testWidgets('流式代码更新时清除已复制状态，剪贴板错误不显示内部信息', (t) async {
    var fail = false;
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (fail && call.method == 'Clipboard.setData') {
        throw PlatformException(code: 'private-detail');
      }
      return null;
    });
    addTearDown(
      () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
    );
    await showMarkdown(t, '~~~sh\necho');
    await t.tap(find.text('复制'));
    await t.pump();
    expect(find.text('已复制'), findsOneWidget);
    await showMarkdown(t, '~~~sh\necho hello\n~~~');
    expect(find.text('复制'), findsOneWidget);
    fail = true;
    await t.tap(find.text('复制'));
    await t.pump();
    expect(find.text('复制失败'), findsOneWidget);
    expect(find.textContaining('private-detail'), findsNothing);
    await t.pumpWidget(const SizedBox());
  });

  testWidgets('图片默认占位，回调收到原始引用与 alt，切换回调不沿用旧会话', (t) async {
    const markdown = '''
![图一](<./目录/截 图%20测试.png#片段> "标题")

![附件][ref]

![](data:image/png;base64,AAAA)

[ref]: https://example.test/a.png?x=1&y=2#fragment
''';
    await showMarkdown(t, markdown);
    expect(find.text('[图片 · 图一]'), findsOneWidget);
    expect(find.text('[图片 · 附件]'), findsOneWidget);
    expect(find.text('[图片]'), findsOneWidget);
    expect(find.byType(Image), findsNothing);
    for (final name in ['甲', '乙']) {
      final refs = <(String, String?)>{};
      await showMarkdown(
        t,
        markdown,
        imageBuilder: (source, alt) {
          refs.add((source, alt));
          return Text('$name-${alt ?? ""}');
        },
      );
      expect(find.text('$name-图一'), findsOneWidget);
      expect(refs, {
        ('./目录/截 图%20测试.png#片段', '图一'),
        ('https://example.test/a.png?x=1&y=2#fragment', '附件'),
        ('data:image/png;base64,AAAA', ''),
      });
      expect(find.byType(Image), findsNothing);
    }
  });

  testWidgets('HTML 和代码中的图片不触发回调，仅点击安全链接后打开系统应用', (t) async {
    const channel = MethodChannel('plugins.flutter.io/url_launcher');
    final calls = <MethodCall>[];
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      return true;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    await showMarkdown(t, '''
<img src="https://example.test/tracker" onerror="alert(1)">

`![代码](foo.png)`

[脚本](javascript:alert(1))

[文件](file:///private/test)

[相对](../file)

[带身份](https://user@example.test/)

[文档](https://example.test/doc)

[邮件](mailto:test@example.test)

https://example.test/auto
''', imageBuilder: (_, _) => throw StateError('不应加载图片'));
    expect(find.byType(Image), findsNothing);
    expect(calls, isEmpty);
    final unsafe = t.widget<Text>(find.text('脚本')).textSpan as TextSpan;
    expect(unsafe.recognizer, isNull);
    expect(unsafe.style?.decoration, isNot(TextDecoration.underline));
    for (final label in [
      '脚本',
      '文件',
      '相对',
      '带身份',
      '文档',
      '邮件',
      'https://example.test/auto',
    ]) {
      await t.tap(find.text(label, findRichText: true));
      await t.pump();
    }
    expect(calls.map((c) => c.arguments['url']), [
      'https://example.test/doc',
      'mailto:test@example.test',
      'https://example.test/auto',
    ]);
    for (final call in calls) {
      expect(call.arguments['useWebView'], isFalse);
      expect(call.arguments['useSafariVC'], isFalse);
    }
  });
}
