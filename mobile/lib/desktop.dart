import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'package:crypto/crypto.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

typedef RowData = Map<String, dynamic>;
String newId() {
  final r = Random.secure();
  final b = List.generate(16, (_) => r.nextInt(256));
  b[6] = (b[6] & 15) | 64;
  b[8] = (b[8] & 63) | 128;
  final h = b.map((v) => v.toRadixString(16).padLeft(2, '0')).join();
  return [
    h.substring(0, 8),
    h.substring(8, 12),
    h.substring(12, 16),
    h.substring(16, 20),
    h.substring(20),
  ].join('-');
}

RowData parseQr(String raw) {
  const invalid = FormatException('无效配对码');
  final map = jsonDecode(raw);
  if (map is! RowData ||
      map['urls'] is! List ||
      map['pin'] is! String ||
      map['code'] is! String ||
      !RegExp(r'^[0-9a-f]{64}$').hasMatch(map['pin']) ||
      (map['code'] as String).trim().isEmpty) {
    throw invalid;
  }
  final urls = map['urls'] as List;
  if (urls.isEmpty || urls.length > 8) throw invalid;
  for (final address in urls) {
    if (address is! String) throw invalid;
    final u = Uri.tryParse(address);
    if (u == null ||
        u.scheme != 'https' ||
        u.host.isEmpty ||
        u.port < 1 ||
        u.port > 65535 ||
        u.userInfo.isNotEmpty ||
        u.hasQuery ||
        u.hasFragment ||
        !['', '/'].contains(u.path)) {
      throw invalid;
    }
  }
  return {
    'urls': urls.toSet().toList(),
    'pin': map['pin'],
    'code': map['code'],
  };
}

class _NotSent extends HttpException {
  const _NotSent() : super('无法建立连接');
}

class _Unauthorized extends HttpException {
  const _Unauthorized() : super('授权失效');
}

class Desktop {
  static const storage = FlutterSecureStorage();
  RowData? _credentials;
  String? get owner => _credentials?['owner'];
  String? get machineName => _name(_credentials?['machineName']);

  // 名称仅用于展示。UUIDv7 的前缀含时间，取随机尾部方便区分同名电脑。
  String get deviceLabel {
    final id = owner ?? '';
    final name = machineName;
    if (name == null) return '设备标识  $id';
    final suffix = id.length > 8 ? id.substring(id.length - 8) : id;
    return '$name\n设备标识  $suffix';
  }

  static String? _name(Object? raw) {
    if (raw is! String) return null;
    final name = raw
        .replaceAll(
          RegExp(r'[\x00-\x1f\x7f-\x9f\u2028-\u202e\u2066-\u2069]'),
          ' ',
        )
        .trim();
    return name.isEmpty ? null : String.fromCharCodes(name.runes.take(64));
  }

  // 名称写回与解绑串行，防止迟到的重连回执把已删除的绑定重新写入。
  Future<void> _writes = Future.value();
  Future<void> _persist(Future<void> Function() action) {
    final result = _writes.then((_) => action());
    _writes = result.catchError((Object _) {});
    return result;
  }

  String? _base;
  int _connection = 0;
  bool _revoked = false;
  bool get revoked => _revoked;

  void _changeConnection(String? url, {bool revoked = false}) {
    _connection++;
    _base = url;
    _revoked = revoked;
  }

  bool get connected => _base != null;
  Future<void> init() async {
    final start = _connection;
    final raw = await storage.read(key: 'desktop');
    if (_connection != start) return;
    if (raw != null) _credentials = jsonDecode(raw) as RowData;
  }

  Future<void> forget() async {
    await _persist(() async {
      await storage.delete(key: 'desktop');
      _credentials = null;
      _changeConnection(null);
    });
  }

  Future<void> pair(String raw) async {
    if (_credentials != null) throw StateError('请先解除原电脑绑定');
    final qr = parseQr(raw);
    for (final String url in qr['urls']) {
      try {
        final data =
            await _send(url, qr, '/pair', {
                  'code': qr['code'],
                  'name': Platform.isIOS ? 'iPhone' : 'Android',
                })
                as RowData;
        if (data['token'] is! String || data['owner'] is! String) {
          throw const FormatException();
        }
        final creds = {
          'urls': qr['urls'],
          'pin': qr['pin'],
          'token': data['token'],
          'owner': data['owner'],
          'machineName': ?_name(data['machineName']),
        };
        await storage.write(key: 'desktop', value: jsonEncode(creds));
        _credentials = creds;
        _changeConnection(url);
        return;
      } on _NotSent {
        continue;
      }
    }
    throw const SocketException('无法连接电脑');
  }

  Future<void> connect() async {
    final c = _credentials;
    if (c == null) return;
    final start = _connection;
    for (final String url in c['urls']) {
      if (_connection != start) return;
      try {
        final probe = await _send(url, c, '/list', {
          'kind': 'task',
          'probe': true,
        });
        if (_connection != start || !identical(c, _credentials)) return;
        _changeConnection(url);
        // 旧桌面返回数组，缺失或无效的名称不清空已有显示名。
        final name = probe is RowData ? _name(probe['machineName']) : null;
        if (name != null && name != machineName) {
          await _persist(() async {
            if (!identical(c, _credentials)) return;
            await storage.write(
              key: 'desktop',
              value: jsonEncode({...c, 'machineName': name}),
            );
            c['machineName'] = name;
          });
        }
        return;
      } on _Unauthorized {
        if (_connection == start) _changeConnection(null, revoked: true);
        return;
      } on IOException {
        continue;
      } on TimeoutException {
        continue;
      }
    }
    if (start == _connection) _changeConnection(null);
  }

  Future<dynamic> post(String path, RowData body) async {
    final url = _base, c = _credentials, start = _connection;
    if (url == null || c == null) throw const SocketException('电脑离线');
    try {
      final result = await _send(url, c, path, body);
      if (!identical(c, _credentials)) throw StateError('设备已变更');
      // 分片和完成回执决定本地密文能否清理，不能仅凭 HTTP 成功推进队列。
      if (path == '/chunk' &&
          (result is! RowData ||
              result['nextSeq'] is! int ||
              result['nextSeq'] <= body['seq'])) {
        throw StateError('录音片段回执无效');
      }
      if (path == '/finish' &&
          (result is! RowData ||
              result['id'] != body['id'] ||
              result['mobileUpload'] is! RowData ||
              result['mobileUpload']['finished'] != true ||
              result['mobileUpload']['capture'] != body['capture'] ||
              result['mobileUpload']['nextSeq'] != body['count'])) {
        throw StateError('录音完成回执无效');
      }
      return result;
    } on IOException catch (e) {
      if (start == _connection) {
        _changeConnection(null, revoked: e is _Unauthorized);
      }
      rethrow;
    } on TimeoutException {
      if (start == _connection) _changeConnection(null);
      rethrow;
    }
  }

  Future<dynamic> _send(
    String url,
    RowData c,
    String path,
    RowData body,
  ) async {
    // 只信任扫码时确认的证书，禁止将令牌重定向到其他主机。
    final client = HttpClient(context: SecurityContext(withTrustedRoots: false))
      ..findProxy = ((_) => 'DIRECT')
      ..connectionTimeout = const Duration(seconds: 5)
      ..badCertificateCallback = (cert, host, port) =>
          sha256.convert(cert.der).toString() == c['pin'];
    try {
      // 仅建立通道失败时才可切换地址。写出配对码之后若中断，结果未知，不能重放。
      final HttpClientRequest req;
      try {
        req = await client
            .postUrl(Uri.parse(url).resolve(path))
            .timeout(const Duration(seconds: 6));
      } on IOException {
        throw const _NotSent();
      } on TimeoutException {
        throw const _NotSent();
      }
      req.followRedirects = false;
      req.headers.contentType = ContentType.json;
      if (c['token'] != null) {
        req.headers.set('Authorization', 'Bearer ${c['token']}');
      }
      req.add(utf8.encode(jsonEncode(body)));
      final res = await req.close().timeout(
        Duration(seconds: path == '/pair' ? 100 : 30),
      );
      if (res.statusCode == 401) throw const _Unauthorized();
      if (res.statusCode < 200 || res.statusCode >= 300) {
        throw StateError('请求未确认 (${res.statusCode})');
      }
      final raw = await res
          .transform(utf8.decoder)
          .join()
          .timeout(const Duration(seconds: 30));
      return raw.isEmpty ? null : jsonDecode(raw);
    } finally {
      client.close(force: true);
    }
  }
}
