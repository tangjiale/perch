import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:flutter_markdown_plus/flutter_markdown_plus.dart';
import 'package:url_launcher/url_launcher.dart';
import 'package:flutter/cupertino.dart';
import 'package:flutter/services.dart';
import 'package:path_provider/path_provider.dart';
import 'perch_ui.dart';

const _repo = 'tangjiale/perch';
const altstoreSourceUrl =
    'https://tangjiale.github.io/perch/altstore-source.json';
const _limit = 200 * 1024 * 1024;
const _plistLimit = 1024 * 1024;
const _channel = MethodChannel('perch/update');

List<int> _parts(String version) {
  if (!RegExp(r'^\d{1,9}\.\d{1,9}\.\d{1,9}$').hasMatch(version)) {
    throw const FormatException();
  }
  return version.split('.').map(int.parse).toList();
}

bool newer(String version, String installed) {
  final next = _parts(version), current = _parts(installed);
  for (var i = 0; i < 3; i++) {
    if (next[i] != current[i]) return next[i] > current[i];
  }
  return false;
}

class Release {
  final String version, notes, digest;
  final Uri url;
  final Uri? manifestUrl;
  final int bytes;
  Release(
    this.version,
    this.notes,
    this.digest,
    this.url,
    this.bytes, {
    this.manifestUrl,
  });

  static Uri? _findIosManifest(List assets, String tag, String version) {
    for (final name in [
      'Perch_${version}_manifest.plist',
      'Perch_manifest.plist',
    ]) {
      for (final a in assets) {
        if (a['name'] != name || a['state'] != 'uploaded') continue;
        final size = a['size'];
        if (size is! int || size < 1 || size > _plistLimit) continue;
        return Uri.https('github.com', '/$_repo/releases/download/$tag/$name');
      }
    }
    return null;
  }

  static Release? parse(Map data, String installed, {required bool ios}) {
    final tag = data['tag_name'] as String;
    if (data['draft'] != false ||
        data['prerelease'] != false ||
        !tag.startsWith('v')) {
      throw const FormatException();
    }
    final version = tag.substring(1);
    if (!newer(version, installed)) return null;
    final suffix = ios ? 'unsigned.ipa' : 'arm64-v8a.apk';
    final assets = data['assets'] as List;
    for (final name in [
      if (!ios) 'Perch_$version.apk',
      'Perch_${version}_$suffix',
      'Perch_$suffix',
    ]) {
      for (final a in assets) {
        if (a['name'] != name || a['state'] != 'uploaded') continue;
        final bytes = a['size'] as int;
        final digest = a['digest'];
        if (bytes < 1 ||
            bytes > _limit ||
            digest is! String ||
            !RegExp(r'^sha256:[0-9a-f]{64}$').hasMatch(digest)) {
          continue;
        }
        return Release(
          version,
          (data['body'] as String? ?? '').trim(),
          digest,
          Uri.https('github.com', '/$_repo/releases/download/$tag/$name'),
          bytes,
          manifestUrl: ios ? _findIosManifest(assets, tag, version) : null,
        );
      }
    }
    throw const FormatException('最新正式版暂未提供可校验的本平台安装包');
  }
}

Future<HttpClientResponse> _get(HttpClient client, Uri uri) async {
  for (var i = 0; i < 5; i++) {
    if (uri.scheme != 'https' ||
        uri.userInfo.isNotEmpty ||
        uri.port != 443 ||
        !(uri.host == 'github.com' ||
            uri.host == 'api.github.com' ||
            uri.host.endsWith('.githubusercontent.com'))) {
      throw const FormatException();
    }
    final request = await client
        .getUrl(uri)
        .timeout(const Duration(seconds: 15));
    request.followRedirects = false;
    final response = await request.close().timeout(const Duration(seconds: 20));
    if (response.statusCode == 200) return response;
    final target = response.headers.value(HttpHeaders.locationHeader);
    if (!response.isRedirect || target == null) {
      throw const HttpException('GitHub 不可用');
    }
    uri = uri.resolve(target);
    await response.drain<void>().timeout(const Duration(seconds: 10));
  }
  throw const FormatException();
}

Future<bool> verified(File file, Release release) async =>
    await file.exists() &&
    await file.length() == release.bytes &&
    'sha256:${await sha256.bind(file.openRead()).first}' == release.digest;

class AppUpdates extends ChangeNotifier {
  AppUpdates({bool? ios}) : _ios = ios ?? Platform.isIOS;
  final bool _ios;
  String version = '', build = '', message = '', iosInstaller = 'share';
  Release? release;
  bool busy = false, ready = false, _closed = false;
  double? progress;
  String? dismissed;
  DateTime? checked;
  HttpClient? _client;
  bool get isIos => _ios;
  String get label => version.isEmpty ? '版本与更新' : '栖点 $version · 构建 $build';
  bool get showNotice => release != null && dismissed != release!.version;
  bool _altStoreAvailable = false;
  bool get showAltStoreOption =>
      _ios &&
      _altStoreAvailable &&
      iosInstaller != 'altstore' &&
      release != null;

  bool get supportsIosOnlineUpdate {
    if (!_ios || release == null) return false;
    switch (iosInstaller) {
      case 'livecontainer':
      case 'livecontainer_secondary':
      case 'livecontainer_external':
      case 'sidestore':
      case 'altstore':
        return true;
      default:
        return false;
    }
  }

  String get primaryActionLabel {
    if (!_ios) return ready ? '继续安装' : '下载并安装';
    if (!supportsIosOnlineUpdate) {
      return ready ? '分享 IPA' : '下载并分享 IPA';
    }
    switch (iosInstaller) {
      case 'livecontainer':
        return ready ? '继续在 LiveContainer 中安装' : '下载并更新';
      case 'sidestore':
        return '在 SideStore 中在线更新';
      case 'altstore':
        return '在 AltStore 中在线更新';
      default:
        return '在 LiveContainer 中在线更新';
    }
  }

  Future<void> copySourceUrl() async {
    await Clipboard.setData(const ClipboardData(text: altstoreSourceUrl));
    message = '已复制订阅源地址，可在 LiveContainer「源」或 AltStore 中粘贴添加';
    _refresh();
  }

  void dismiss() {
    dismissed = release?.version;
    _refresh();
  }

  void _refresh() {
    if (!_closed) notifyListeners();
  }

  @override
  void dispose() {
    _closed = true;
    _client?.close(force: true);
    super.dispose();
  }

  Future<void> check({bool automatic = false}) async {
    if (busy ||
        _closed ||
        (automatic &&
            checked != null &&
            DateTime.now().difference(checked!) < const Duration(hours: 6))) {
      return;
    }
    busy = true;
    message = '正在检查 GitHub 最新正式版…';
    _refresh();
    try {
      if (version.isEmpty) {
        final info = await _channel.invokeMapMethod<String, String>('version');
        if (_closed) return;
        version = info!['version']!;
        build = info['build']!;
        _altStoreAvailable = info['altStoreAvailable'] == 'true';
        iosInstaller = info['iosInstaller'] ?? 'share';
        _refresh();
      }
      final client = _client = HttpClient()
        ..userAgent = 'Perch-Mobile/$version';
      final response = await _get(
        client,
        Uri.https('api.github.com', '/repos/$_repo/releases/latest'),
      );
      final bytes = BytesBuilder(copy: false);
      await for (final chunk in response.timeout(const Duration(seconds: 15))) {
        if (bytes.length + chunk.length > 2 * 1024 * 1024) {
          throw const FormatException();
        }
        bytes.add(chunk);
      }
      final next = Release.parse(
        jsonDecode(utf8.decode(bytes.takeBytes())) as Map,
        version,
        ios: _ios,
      );
      if (next?.digest != release?.digest) ready = false;
      release = next;
      checked = DateTime.now();
      message = next == null ? '已是最新版本' : '发现新版本 ${next.version}';
    } catch (e) {
      release = null;
      ready = false;
      message = version.isEmpty
          ? '无法读取当前版本'
          : e is FormatException && e.message.isNotEmpty
          ? e.message
          : '检查失败，请确认能访问 GitHub 后重试';
    } finally {
      _finish();
    }
  }

  void _finish() {
    _client?.close(force: true);
    _client = null;
    busy = false;
    progress = null;
    _refresh();
  }

  Future<void> openAltStore(bool Function() canOpen) async {
    if (busy || _closed || !showAltStoreOption || !canOpen()) return;
    busy = true;
    try {
      await _openUpdater(release!, mode: 'altstore');
    } finally {
      _finish();
    }
  }

  Future<void> _openUpdater(Release item, {required String mode}) async {
    message = '正在打开安装器…';
    _refresh();
    try {
      await _channel
          .invokeMethod<String>('open_updater', {
            'mode': mode,
            'ipaUrl': item.url.toString(),
          })
          .timeout(const Duration(seconds: 10));
      message = mode.startsWith('livecontainer')
          ? '请在 LiveContainer 中确认替换现有「栖点」，请勿卸载。'
          : '请在安装器中确认覆盖安装「栖点」';
    } catch (_) {
      message = '无法打开安装器，请使用下方的分享 IPA 备用入口';
    }
  }

  Future<void> update(
    bool Function() canOpen, {
    bool forceShare = false,
  }) async {
    final item = release;
    if (busy || item == null || _closed) return;
    final online = _ios && !forceShare && supportsIosOnlineUpdate;
    if (online && !canOpen()) return;
    if (online && iosInstaller != 'livecontainer') {
      busy = true;
      try {
        await _openUpdater(item, mode: iosInstaller);
      } finally {
        _finish();
      }
      return;
    }
    busy = true;
    message = '正在校验安装包…';
    _refresh();
    try {
      final dir = await getTemporaryDirectory();
      final file = File('${dir.path}/updates/Perch.${_ios ? "ipa" : "apk"}');
      await file.parent.create(recursive: true);
      if (!await verified(file, item)) {
        if (_closed) return;
        ready = false;
        final client = _client = HttpClient()
          ..userAgent = 'Perch-Mobile/$version';
        final response = await _get(client, item.url);
        final partial = File('${file.path}.part');
        var count = 0;
        final sink = partial.openWrite();
        try {
          await sink.addStream(
            response.timeout(const Duration(seconds: 30)).map((chunk) {
              count += chunk.length;
              if (count > item.bytes) throw const FormatException();
              final percent = count * 100 ~/ item.bytes;
              if (progress != percent / 100) {
                progress = percent / 100;
                message = '正在下载 $percent%';
                _refresh();
              }
              return chunk;
            }),
          );
        } finally {
          await sink.close();
        }
        if (!await verified(partial, item)) throw const FormatException();
        await partial.rename(file.path);
      }
      ready = true;
      message = '已下载，点击继续';
      // 用户离开页面、切到后台或开始录音后，不主动弹出安装器。
      if (_closed || !canOpen()) return;
      if (online) {
        await _openUpdater(item, mode: iosInstaller);
        return;
      }
      final result = await _channel.invokeMethod<String>('install', {
        'version': item.version,
      });
      message = result == 'permission'
          ? '请允许栖点安装应用，返回后点击继续安装'
          : _ios
          ? '可分享至 LiveContainer / AltStore 替换安装，请勿卸载栖点'
          : '已打开系统安装器，若已取消可继续安装';
    } on PlatformException catch (e) {
      message = e.message ?? '无法打开安装包';
    } catch (_) {
      message = '下载或校验失败，请检查网络和剩余空间后重试';
    } finally {
      _finish();
    }
  }
}

class UpdatePage extends StatelessWidget {
  const UpdatePage(this.updates, this.canOpen, {super.key});
  final AppUpdates updates;
  final bool Function() canOpen;

  @override
  Widget build(BuildContext context) => CupertinoPageScaffold(
    navigationBar: const CupertinoNavigationBar(middle: Text('版本与更新')),
    child: SafeArea(
      child: ListenableBuilder(
        listenable: updates,
        builder: (context, _) {
          final u = updates, item = u.release;
          return ListView(
            padding: const EdgeInsets.all(24),
            children: [
              const SizedBox(height: 24),
              const Center(
                child: ColorGlyph(
                  CupertinoIcons.arrow_down_circle_fill,
                  PerchInk.accent,
                  size: 76,
                ),
              ),
              const SizedBox(height: 14),
              Text(
                u.label,
                textAlign: TextAlign.center,
                style: const TextStyle(
                  fontSize: 20,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(height: 12),
              Text(
                u.message,
                textAlign: TextAlign.center,
                style: TextStyle(
                  color: PerchInk.muted.resolveFrom(context),
                  fontSize: 15,
                ),
              ),
              if (u.progress != null)
                Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 20,
                    vertical: 12,
                  ),
                  child: PerchProgress(
                    u.progress!,
                    PerchInk.accent.resolveFrom(context),
                  ),
                )
              else if (u.busy)
                const Padding(
                  padding: EdgeInsets.all(12),
                  child: CupertinoActivityIndicator(),
                ),
              if (item != null) ...[
                const SizedBox(height: 22),
                PerchPanel(
                  padding: const EdgeInsets.all(16),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Text(
                        'GitHub 正式版 ${item.version} · ${(item.bytes / 1048576).toStringAsFixed(1)} MB',
                      ),
                      if (item.notes.isNotEmpty)
                        Padding(
                          padding: const EdgeInsets.symmetric(vertical: 14),
                          child: _ReleaseNotes(item.notes),
                        ),
                      if (u.isIos)
                        Text(
                          u.iosInstaller == 'livecontainer'
                              ? '栖点将从 GitHub 下载并校验安装包。请在 LiveContainer 弹窗中点「确定」，再选择替换现有「栖点」。请勿卸载。'
                              : u.supportsIosOnlineUpdate
                              ? '安装器将下载更新，请确认替换现有「栖点」。请勿卸载。'
                              : '此 IPA 未签名，下载后可分享至 LiveContainer 或重新签名覆盖安装。请勿卸载。',
                        ),
                    ],
                  ),
                ),
                const SizedBox(height: 18),
                PressFeedback(
                  child: CupertinoButton.filled(
                    borderRadius: BorderRadius.circular(16),
                    onPressed: u.busy
                        ? null
                        : () {
                            if (!canOpen()) return;
                            u.update(
                              () =>
                                  context.mounted &&
                                  ModalRoute.of(context)?.isCurrent == true &&
                                  canOpen(),
                            );
                          },
                    child: Text(u.primaryActionLabel),
                  ),
                ),
                if (u.showAltStoreOption)
                  CupertinoButton(
                    onPressed: u.busy ? null : () => u.openAltStore(canOpen),
                    child: const Text('在 AltStore 中在线更新'),
                  ),
                if (u.supportsIosOnlineUpdate)
                  CupertinoButton(
                    onPressed: u.busy
                        ? null
                        : () {
                            if (!canOpen()) return;
                            u.update(
                              () =>
                                  context.mounted &&
                                  ModalRoute.of(context)?.isCurrent == true &&
                                  canOpen(),
                              forceShare: true,
                            );
                          },
                    child: Text(u.ready ? '分享已下载的 IPA' : '下载并分享 IPA（手动备用）'),
                  ),
              ],
              if (u.isIos)
                CupertinoButton(
                  onPressed: u.busy ? null : () => u.copySourceUrl(),
                  child: const Text('复制订阅源地址（LiveContainer / AltStore）'),
                ),
              CupertinoButton(
                onPressed: u.busy ? null : () => u.check(),
                child: const Text('检查更新'),
              ),
            ],
          );
        },
      ),
    ),
  );
}

class _ReleaseNotes extends StatelessWidget {
  const _ReleaseNotes(this.notes);
  final String notes;

  @override
  Widget build(BuildContext context) {
    final ink = PerchInk.ink.resolveFrom(context);
    final heading = TextStyle(
      color: ink,
      fontSize: 17,
      fontWeight: FontWeight.w600,
    );
    final body = TextStyle(color: ink, fontSize: 15, height: 1.5);
    return MarkdownBody(
      data: notes,
      styleSheetTheme: MarkdownStyleSheetBaseTheme.cupertino,
      styleSheet: MarkdownStyleSheet(
        h1: heading.copyWith(fontSize: 20),
        h2: heading,
        h3: heading,
        p: body,
        listBullet: body,
        listIndent: 20,
        blockSpacing: 10,
        a: TextStyle(color: PerchInk.accent.resolveFrom(context)),
      ),
      imageBuilder: (_, _, alt) => Text(alt ?? '[图片]'),
      onTapLink: (_, link, _) async {
        final uri = Uri.tryParse(link ?? '');
        if (uri == null ||
            uri.scheme != 'https' ||
            uri.host.isEmpty ||
            uri.userInfo.isNotEmpty) {
          return;
        }
        try {
          await launchUrl(uri, mode: LaunchMode.externalApplication);
        } catch (_) {}
      },
    );
  }
}
