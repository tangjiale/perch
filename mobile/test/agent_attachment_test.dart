import 'dart:async';
import 'dart:convert';

import 'package:flutter/cupertino.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/agent_feed.dart';
import 'package:perch_mobile/agent_timeline.dart';
import 'package:perch_mobile/desktop.dart';

class _PC extends Desktop {
  final calls = <RowData>[];
  bool denied = false;
  bool invalid = false;
  Completer<void>? wait;
  @override
  Future<dynamic> post(String path, RowData body) async {
    calls.add(body);
    if (denied) throw const AgentRequestError(403);
    if (path == '/agent/image') {
      return {
        'bytes':
            'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
      };
    }
    expect(path, '/agent/attachment');
    await wait?.future;
    return {
      'offset': invalid ? 42 : body['offset'],
      'size': 3,
      'bytes': base64Encode(body['offset'] == 0 ? [1, 2] : [3]),
    };
  }
}

void main() {
  const name = '传感触发式图像采集装置V2.0与服务器通信接口说明.pdf';
  const channel = MethodChannel('perch/agent-files');
  final previews = <MethodCall>[];
  late _PC pc;
  late AgentFeed feed;
  Future<void> show(WidgetTester t, {bool image = false}) async {
    pc = _PC();
    feed = AgentFeed(pc, AgentMemory()..selected = 'chat', () {})
      ..detail = {'mobileActions': true};
    addTearDown(feed.dispose);
    previews.clear();
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(channel, (call) async {
      previews.add(call);
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    await t.binding.setSurfaceSize(const Size(320, 640));
    addTearDown(() => t.binding.setSurfaceSize(null));
    await t.pumpWidget(
      CupertinoApp(
        home: CupertinoPageScaffold(
          child: AgentMessage(feed, {
            'id': 'msg',
            'role': 'user',
            'content': '文档是这个',
            'createdAt': 1,
            'attachments': <RowData>[
              {
                'name': image ? '预览.png' : name,
                'id': 'file',
                'size': 106496,
                'isImage': image,
              },
            ],
          }),
        ),
      ),
    );
    await t.pumpAndSettle();
  }

  testWidgets('窄屏文件大小单行，点击才按会话、消息和附件编号分段读取并预览', (t) async {
    await show(t);
    expect(pc.calls, isEmpty);
    expect(t.widget<Text>(find.text('104 KB')).maxLines, 1);
    await t.tap(find.text(name));
    await t.pumpAndSettle();
    expect(pc.calls, [
      for (final offset in [0, 2])
        {
          'id': 'chat',
          'messageId': 'msg',
          'attachment': 'file',
          'offset': offset,
        },
    ]);
    expect(previews.single.method, 'preview');
    expect(previews.single.arguments['name'], name);
    expect(previews.single.arguments['bytes'], [1, 2, 3]);
    expect(t.takeException(), isNull);
  });
  testWidgets('中途切换会话不继续读取也不弹出旧文件', (t) async {
    await show(t);
    pc.wait = Completer<void>();
    await t.tap(find.text(name));
    await t.pump();
    feed.memory.selected = 'other';
    pc.wait!.complete();
    await t.pumpAndSettle();
    expect(pc.calls, hasLength(1));
    expect(previews, isEmpty);
  });
  testWidgets('权限不足或附件分段不连续时不打开文件', (t) async {
    await show(t);
    pc.denied = true;
    await t.tap(find.text(name));
    await t.pumpAndSettle();
    expect(find.textContaining('允许此手机访问 Agent'), findsOneWidget);
    pc.denied = false;
    pc.invalid = true;
    await t.tap(find.text(name));
    await t.pumpAndSettle();
    expect(find.textContaining('读取附件失败'), findsOneWidget);
    expect(previews, isEmpty);
  });
  testWidgets('图片附件使用受管缩略图，点击可放大', (t) async {
    await show(t, image: true);
    expect(pc.calls.single, {
      'id': 'chat',
      'messageId': 'msg',
      'attachment': 'file',
    });
    await t.tap(
      find.ancestor(
        of: find.byType(Image),
        matching: find.byType(CupertinoButton),
      ),
    );
    await t.pumpAndSettle();
    expect(find.byType(InteractiveViewer), findsOneWidget);
    expect(previews, isEmpty);
  });
}
