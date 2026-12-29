import 'dart:async';

import 'package:flutter/cupertino.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:html/parser.dart' as html;
import 'package:perch_mobile/desktop.dart';
import 'package:perch_mobile/task_notes.dart';

const png =
    'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';

class _Desktop extends Desktop {
  @override
  String? owner = 'test';
  final calls = <RowData>[];
  Future<dynamic> Function()? response;
  @override
  Future<dynamic> post(String path, RowData body) async {
    expect(path, '/task-image');
    calls.add(body);
    return response == null ? {'dataUrl': png} : await response!();
  }
}

void main() {
  late _Desktop pc;
  late TextEditingController controller;
  setUp(() {
    pc = _Desktop();
    controller = TextEditingController();
  });
  tearDown(() => controller.dispose());

  Future<void> show(
    WidgetTester t, {
    bool readOnly = false,
    String id = 'task',
  }) async {
    await t.pumpWidget(
      CupertinoApp(
        home: CupertinoPageScaffold(
          child: SingleChildScrollView(
            child: RichBodyField(
              kind: BodyKind.task,
              pc: pc,
              row: {'id': id, 'source': 'zentao'},
              controller: controller,
              readOnly: readOnly,
            ),
          ),
        ),
      ),
    );
    await t.pump();
  }

  testWidgets('控件挂载后收到图文内容自动渲染，不回写原文', (t) async {
    await show(t);
    const raw = '<p>跨端图文</p><img src="%7B946.png%7D">';
    controller.text = raw;
    await t.pumpAndSettle();
    expect(find.text('跨端图文'), findsOneWidget);
    expect(find.textContaining('<p>'), findsNothing);
    expect(find.byType(Image), findsOneWidget);
    expect(controller.text, raw);
    controller.text = '恢复普通文字';
    await t.pump();
    expect(find.text('恢复普通文字'), findsOneWidget);
  });

  testWidgets('标题、列表、换行和宽表在窄屏中按结构排版', (t) async {
    await t.binding.setSurfaceSize(const Size(320, 650));
    addTearDown(() => t.binding.setSurfaceSize(null));
    controller.text =
        '<h2>测试说明</h2><ol start="3"><li>首行<br>次行</li></ol>'
        '<table><tr><th>标题</th><th>内容</th><th>状态</th></tr>'
        '<tr><td>说明</td><td><b>示例</b></td><td>完成</td></tr></table>';
    await show(t);
    expect(find.text('3. '), findsOneWidget);
    expect(
      t.getTopLeft(find.text('次行')).dy,
      greaterThan(t.getTopLeft(find.text('首行')).dy),
    );
    expect(
      t.getTopLeft(find.text('内容')).dx,
      greaterThan(t.getTopLeft(find.text('标题')).dx),
    );
    expect(t.widget<Text>(find.text('示例')).style?.fontWeight, FontWeight.w600);
    expect(find.textContaining('<table>'), findsNothing);
    expect(t.takeException(), isNull);
  });

  testWidgets('普通文本编辑使用原控制器，比较符号不识别为 HTML，只读时禁止修改', (t) async {
    controller.text = '1 < 3 && 5 > 4';
    await show(t);
    expect(find.text('备注'), findsOneWidget);
    final field = find.byType(CupertinoTextField);
    expect(t.widget<CupertinoTextField>(field).controller, same(controller));
    await t.enterText(field, '内容一\n内容二');
    expect(controller.text, '内容一\n内容二');
    await show(t, readOnly: true);
    expect(t.widget<CupertinoTextField>(field).readOnly, isTrue);
  });

  testWidgets('预览和切换只读保留原文，编辑节点转义内容并保留图片、链接及段落，撤销还原原文', (t) async {
    const raw =
        """<P class='custom'>原文 &amp; 说明</P><p><a href="https://example.test/doc?a=1&amp;b=2"><b>文档</b></a></p><img src="%7B708.png%7D" alt="图" onerror="alert(1)">""";
    controller.text = raw;
    await show(t, readOnly: true);
    expect(find.text('原文 & 说明'), findsOneWidget);
    expect(find.text('文档'), findsOneWidget);
    expect(find.byType(CupertinoTextField), findsNothing);
    expect(find.text('编辑正文'), findsNothing);
    expect(pc.calls, [
      {'id': 'task', 'source': '%7B708.png%7D'},
    ]);
    await show(t);
    await t.tap(find.text('编辑正文'));
    await t.pump();
    expect(controller.text, raw);
    expect(find.textContaining('<P'), findsNothing);
    final first = find.byType(CupertinoTextField).first;
    await t.enterText(first, '变更 <script> &');
    final parsed = html.parseFragment(controller.text);
    expect(parsed.querySelector('p')!.text, '变更 <script> &');
    expect(parsed.querySelectorAll('p'), hasLength(2));
    expect(
      parsed.querySelector('a')!.attributes['href'],
      'https://example.test/doc?a=1&b=2',
    );
    expect(parsed.querySelector('a b')!.text, '文档');
    expect(parsed.querySelector('img')!.attributes['src'], '%7B708.png%7D');
    expect(parsed.querySelector('script'), isNull);
    expect(controller.text, isNot(contains('onerror')));
    expect(controller.text, isNot(contains('data:image')));
    await t.tap(find.text('预览'));
    await t.pump();
    expect(find.text('变更 <script> &'), findsOneWidget);
    await t.tap(find.text('编辑正文'));
    await t.pump();
    await t.enterText(first, '原文 & 说明');
    expect(controller.text, raw);
    expect(pc.calls, hasLength(1));
  });

  testWidgets('脚本、嵌入、远程图片及危险协议均不执行，只有用户点击 HTTP(S) 才外部打开', (t) async {
    const channel = MethodChannel('plugins.flutter.io/url_launcher');
    final launched = <MethodCall>[];
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(channel, (call) async {
      launched.add(call);
      return true;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    controller.text =
        '''<script>恶意</script><style>私有样式</style><iframe>嵌入</iframe>
      <svg><text>矢量</text></svg><img src="https://evil.invalid/x.png"><img src="data:image/svg+xml;base64,QQ==">
      <a href="javascript:alert(1)">危险</a><a href="file:///tmp/x">本机</a>
      <a href="https://docs.example.test/a">帮助</a><a href="http://example.test/">网页</a>''';
    await show(t, readOnly: true);
    for (final hidden in ['恶意', '私有样式', '嵌入', '矢量']) {
      expect(find.text(hidden), findsNothing);
    }
    expect(pc.calls, isEmpty);
    expect(find.byType(Image), findsNothing);
    await t.tap(find.text('危险'));
    await t.tap(find.text('本机'));
    expect(launched, isEmpty);
    await t.tap(find.text('帮助'));
    await t.tap(find.text('网页'));
    await t.pump();
    expect(launched.map((e) => e.arguments['url']), [
      'https://docs.example.test/a',
      'http://example.test/',
    ]);
    for (final call in launched) {
      expect(call.arguments['useWebView'], false);
      expect(call.arguments['useSafariVC'], false);
    }
  });

  testWidgets('本地图片不请求桌面，点开可缩放预览，纯图片备注也能追加正文', (t) async {
    controller.text = '<img src="$png">';
    await show(t);
    expect(pc.calls, isEmpty);
    await t.tap(find.byType(Image));
    await t.pumpAndSettle();
    expect(find.text('图片预览'), findsOneWidget);
    expect(find.byType(InteractiveViewer), findsOneWidget);
    await t.tap(find.byIcon(CupertinoIcons.xmark));
    await t.pumpAndSettle();
    await t.tap(find.text('编辑正文'));
    await t.pump();
    await t.enterText(find.byType(CupertinoTextField), '新增说明');
    expect(controller.text, contains(png));
    expect(controller.text, contains('新增说明'));
  });

  testWidgets('轮播从点击处打开，跨表格横滑和按钮翻页不重复请求、不改写正文', (t) async {
    const raw =
        '<img src="{7.png}" alt="首图">'
        '<img src="https://evil.invalid/x.png">'
        '<table><tr><td><img src="$png" alt="表内"></td></tr></table>'
        '<img src="{7.png}" alt="尾图">';
    controller.text = raw;
    await show(t, readOnly: true);
    await t.tap(find.byType(Image).at(1));
    await t.pumpAndSettle();
    expect(find.text('2 / 3'), findsOneWidget);
    final pages = find.byType(PageView);
    await t.drag(pages, Offset(-t.getSize(pages).width * .8, 0));
    await t.pumpAndSettle();
    expect(find.text('3 / 3'), findsOneWidget);
    expect(
      t.widget<Image>(find.byType(Image).hitTestable()).semanticLabel,
      '尾图',
    );
    await t.tap(find.byIcon(CupertinoIcons.chevron_left));
    await t.pumpAndSettle();
    expect(find.text('2 / 3'), findsOneWidget);
    expect(pc.calls, [
      {'id': 'task', 'source': '{7.png}'},
    ]);
    expect(controller.text, raw);
  });

  testWidgets('双指缩放后横拖只平移，点还原后可再次翻页', (t) async {
    controller.text = '<img src="$png"><img src="$png">';
    await show(t);
    await t.tap(find.byType(Image).first);
    await t.pumpAndSettle();
    final viewer = find.byType(InteractiveViewer);
    final center = t.getCenter(viewer);
    final a = await t.startGesture(center - const Offset(30, 0));
    final b = await t.startGesture(center + const Offset(30, 0));
    for (var i = 0; i < 10; i++) {
      await a.moveBy(const Offset(-8, 0));
      await b.moveBy(const Offset(8, 0));
      await t.pump(const Duration(milliseconds: 20));
    }
    await a.up();
    await b.up();
    await t.pumpAndSettle();
    final transform = t
        .widget<InteractiveViewer>(viewer)
        .transformationController!;
    expect(transform.value.getMaxScaleOnAxis(), greaterThan(1));
    final before = transform.value.getTranslation().x;
    await t.drag(viewer, const Offset(-550, 0));
    await t.pumpAndSettle();
    expect(transform.value.getTranslation().x, lessThan(before));
    expect(find.text('1 / 2'), findsOneWidget);
    await t.tap(find.text('还原'));
    await t.pumpAndSettle();
    expect(transform.value.isIdentity(), isTrue);
    await t.drag(viewer, const Offset(-550, 0));
    await t.pumpAndSettle();
    expect(find.text('2 / 2'), findsOneWidget);
  });

  testWidgets('减少动态效果时按钮直接翻页，换绑后不展示旧电脑的图片', (t) async {
    t.platformDispatcher.accessibilityFeaturesTestValue =
        const FakeAccessibilityFeatures(disableAnimations: true);
    addTearDown(t.platformDispatcher.clearAccessibilityFeaturesTestValue);
    controller.text = '<img src="$png"><img src="{12.png}">';
    await show(t);
    await t.tap(find.byType(Image).first);
    await t.pumpAndSettle();
    pc.owner = 'other';
    await t.tap(find.byIcon(CupertinoIcons.chevron_right));
    await t.pump();
    expect(find.text('2 / 2'), findsOneWidget);
    await t.pumpAndSettle();
    expect(find.text('请重新打开详情'), findsOneWidget);
    expect(find.byType(Image), findsNothing);
    expect(pc.calls, hasLength(1));
  });

  testWidgets('图片失败后主动重试，拒绝 URL 作为图片响应，附件按原引用读取', (t) async {
    const raw =
        '<p>插图</p><img src="index.php?m=file&amp;f=read&amp;t=png&amp;fileID=7">';
    controller.text = raw;
    pc.response = () async => throw StateError('私密错误');
    await show(t);
    expect(find.textContaining('私密错误'), findsNothing);
    final retry = find.textContaining('重试');
    expect(retry, findsOneWidget);
    pc.response = () async => {'dataUrl': 'https://evil.invalid/remote.png'};
    await t.tap(retry);
    await t.pumpAndSettle();
    expect(find.byType(Image), findsNothing);
    pc.response = null;
    await t.tap(retry);
    await t.pumpAndSettle();
    expect(find.byType(Image), findsOneWidget);
    expect(pc.calls, hasLength(3));
    expect(pc.calls.last, {
      'id': 'task',
      'source': 'index.php?m=file&f=read&t=png&fileID=7',
    });
    expect(controller.text, raw);
  });

  testWidgets('多图正文限制并发，失败不阻塞后续图片，重复引用只下载一次', (t) async {
    final gate = Completer<void>();
    pc.response = () async {
      final n = pc.calls.length;
      await gate.future;
      if (n == 1) throw const FormatException();
      return {'dataUrl': png};
    };
    controller.text = [
      1,
      2,
      3,
      4,
      5,
      5,
    ].map((id) => '<img src="{$id.png}">').join();
    await show(t);
    expect(pc.calls, hasLength(2));
    gate.complete();
    await t.pumpAndSettle();
    expect(pc.calls, hasLength(5));
    expect(find.byType(Image), findsNWidgets(5));
    expect(find.textContaining('重试'), findsOneWidget);
  });

  testWidgets('切换绑定后拒绝旧图片回执，切换任务重新按 ID 读取', (t) async {
    final reply = Completer<RowData>();
    pc.response = () => reply.future;
    controller.text = '<img src="{42.jpg}">';
    await show(t);
    pc.owner = 'other';
    reply.complete({'dataUrl': png});
    await t.pumpAndSettle();
    expect(find.byType(Image), findsNothing);
    pc.response = null;
    await show(t, id: 'other');
    await t.pumpAndSettle();
    expect(pc.calls.last, {'id': 'other', 'source': '{42.jpg}'});
    expect(find.byType(Image), findsOneWidget);
  });
}
