import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'package:crypto/crypto.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:path_provider/path_provider.dart';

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

enum AuthorizationIssue {
  removed('已移除', '电脑已移除本机'),
  replaced('已替换', '本机授权已被重新配对替换'),
  invalid('授权失效', '授权失效');

  const AuthorizationIssue(this.label, this.message);
  final String label, message;

  static AuthorizationIssue? parse(Object? value) => switch (value) {
    'removed' => removed,
    'replaced' => replaced,
    'invalid' => invalid,
    _ => null,
  };
}

class _Unauthorized extends HttpException {
  const _Unauthorized(this.issue) : super('授权失效');
  final AuthorizationIssue issue;

  static Future<_Unauthorized> read(HttpClientResponse response) async {
    // 仅接受协议中的原因码，旧版错误文案和异常响应都不能证明电脑移除了手机。
    try {
      final raw = await response
          .transform(utf8.decoder)
          .join()
          .timeout(const Duration(seconds: 3));
      final data = jsonDecode(raw);
      if (data is RowData) {
        final issue = AuthorizationIssue.parse(data['reason']);
        if (issue != null) return _Unauthorized(issue);
      }
    } on FormatException {
      // 旧版可能返回空响应或纯文本。
    }
    return const _Unauthorized(AuthorizationIssue.invalid);
  }
}

enum PairingIssue implements Exception {
  localStorage('暂时无法读取本机绑定信息，请解锁手机后重试。'),
  addressStorage('已连接原电脑，但未能保存新地址。请解锁手机后重新扫码。'),
  address('暂时连不上扫码地址，已保留原绑定。请检查局域网或 Tailscale 后重试。'),
  unreachable('未连上电脑，配对请求未发出。请检查本地网络权限，或确认手机和电脑的 Tailscale 都已连接。'),
  declined('电脑未批准配对或配对码已失效，请在电脑上生成新码。'),
  storage('电脑已批准，但手机未能保存绑定。请检查手机安全存储，并在电脑上移除本次授权后重试。');

  const PairingIssue(this.message);
  final String message;
}

class AgentRequestError implements Exception {
  const AgentRequestError(this.status);
  final int status;
}

class Desktop {
  Desktop({File? bindingSlot}) : _slot = bindingSlot;

  // 仅在系统拒绝删除和覆盖旧凭据时切换存储位置。文件只含随机标识，
  // 令牌和地址始终留在安全存储中，重启也不会重新加载已废弃的绑定。
  File? _slot;
  String _storageKey = 'desktop';
  bool _retired = false;
  bool get retiredCredential => _retired;

  static const storage = FlutterSecureStorage();
  RowData? _credentials;
  String? get pairingId => _credentials?['pairingId'];
  String? get owner => _credentials?['owner'];
  String? get machineName => _name(_credentials?['machineName']);
  String? get phoneCode {
    final code = _credentials?['phoneCode'];
    return code is String && RegExp(r'^[a-fA-F0-9]{8}$').hasMatch(code)
        ? code.toUpperCase()
        : null;
  }

  static String? _phoneCode(Object? id) =>
      id is String && RegExp(r'^[a-fA-F0-9]{64}$').hasMatch(id)
      ? id.substring(0, 8).toUpperCase()
      : null;

  // 随机标识仅用于去重，不含凭据。按电脑证书隔离，解绑不清除。
  Future<String>? _seed;
  Future<String> _readSeed({String? backup}) async {
    await _prepareSlot();
    final slot = _slot;
    if (slot == null) return backup ?? newId();
    final file = File('${slot.path}.installation');
    if (await file.exists()) {
      final id = await file.readAsString();
      if (RegExp(r'^[a-f0-9-]{36}$').hasMatch(id)) return id;
    }
    final id = backup ?? newId();
    final tmp = File('${file.path}.tmp');
    await tmp.writeAsString(id, flush: true);
    await tmp.rename(file.path);
    return id;
  }

  Future<String?> _installation(String pin, {bool optional = false}) async {
    final c = _credentials;
    final saved = c?['installation'];
    if (c?['pin'] == pin &&
        saved is String &&
        RegExp(r'^[a-f0-9]{64}$').hasMatch(saved)) {
      return saved;
    }
    try {
      final seed = await (_seed ??= _readSeed());
      return sha256.convert(utf8.encode('$seed:$pin')).toString();
    } catch (_) {
      _seed = null;
      if (optional) return null;
      throw PairingIssue.localStorage;
    }
  }

  // 名称仅用于展示。UUIDv7 的前缀含时间，取随机尾部方便区分同名电脑。
  String get computerLabel {
    final id = (owner ?? '').toUpperCase();
    final suffix = machineName != null && id.length > 8
        ? id.substring(id.length - 8)
        : id;
    return '电脑标识  $suffix';
  }

  String get pairingLabel => '本机配对编号  ${phoneCode ?? "暂不可用"}';
  String get deviceLabel =>
      [?machineName, computerLabel, pairingLabel].join('\n');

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
  int _connection = 0, _binding = 0;
  AuthorizationIssue? get authorizationIssue =>
      AuthorizationIssue.parse(_credentials?['authorizationIssue']);
  bool get revoked => switch (authorizationIssue) {
    AuthorizationIssue.removed || AuthorizationIssue.replaced => true,
    _ => false,
  };
  String get statusLabel =>
      authorizationIssue?.label ??
      (owner == null
          ? '未绑定电脑'
          : connected
          ? '已连接'
          : '电脑离线');
  Future<bool?>? _pendingProbe;
  DateTime? _retryAfter;
  bool get canAutoConnect =>
      authorizationIssue == null &&
      (_retryAfter == null || !DateTime.now().isBefore(_retryAfter!));

  void _changeConnection(String? url) {
    _connection++;
    _base = url;
    // 业务失败后界面会立刻要求刷新，离线时等下一轮定时检查，手动重连不受限。
    _retryAfter = url == null && _credentials != null
        ? DateTime.now().add(const Duration(seconds: 6))
        : null;
    _pendingProbe = null;
  }

  bool get connected => _base != null;
  Future<void> _prepareSlot() async {
    if (Platform.isIOS || Platform.isAndroid) {
      _slot ??= File(
        '${(await getApplicationSupportDirectory()).path}/desktop-slot',
      );
    }
  }

  Future<void> init() async {
    final start = _connection;
    await _prepareSlot();
    final slot = _slot;
    if (slot != null && await slot.exists()) {
      final id = await slot.readAsString();
      if (!RegExp(r'^[a-f0-9-]{36}$').hasMatch(id)) throw StateError('绑定标识损坏');
      _storageKey = 'desktop.$id';
    }
    final raw = await storage.read(key: _storageKey);
    if (_connection != start) return;
    if (raw == null || raw == '{}') return;
    _credentials = jsonDecode(raw) as RowData;
    // 文件丢失时可从本机凭据恢复种子，随后即使解绑也能沿用原安装标识。
    final backup = _credentials?['installationSeed'];
    if (backup is String && RegExp(r'^[a-f0-9-]{36}$').hasMatch(backup)) {
      try {
        await (_seed ??= _readSeed(backup: backup));
      } on IOException {
        _seed = null; // 文件不可用时仍可使用同一证书下已保存的 installation。
      }
    }
  }

  Future<void> forget() async {
    // 立即废弃在途的探测与业务回执。离线解绑不向原电脑发请求。
    _binding++;
    final old = _credentials;
    _retired = false;
    _credentials = null;
    _changeConnection(null);
    try {
      await _persist(() async {
        try {
          await storage.delete(key: _storageKey);
          if (await storage.read(key: _storageKey) == null) return;
        } catch (_) {
          // 部分容器的删除接口不可用，改写为空记录并核实。
        }
        await storage.write(key: _storageKey, value: '{}');
        final saved = await storage.read(key: _storageKey);
        if (saved != null && saved != '{}') throw StateError('本机绑定未清除');
      });
    } catch (_) {
      try {
        final slot = _slot;
        if (slot == null) rethrow;
        final id = newId();
        final tmp = File('${slot.path}.tmp');
        await tmp.writeAsString(id, flush: true);
        await tmp.rename(slot.path);
        _storageKey = 'desktop.$id';
        _retired = true;
      } catch (_) {
        _credentials = old;
        _changeConnection(null);
        rethrow;
      }
    }
  }

  Future<void> pair(
    String raw, {
    bool replace = false,
    void Function()? onRequestSent,
  }) async {
    if (_credentials != null && !replace) throw StateError('请先确认替换原电脑绑定');
    final qr = parseQr(raw);
    final original = _credentials;
    final start = ++_binding;
    final installation = await _installation(qr['pin']);
    final seed = await _seed;
    void checkBinding() {
      if (start != _binding || !identical(original, _credentials)) {
        throw StateError('绑定已变更');
      }
    }

    for (final String url in qr['urls']) {
      checkBinding();
      try {
        final data =
            await _send(url, qr, '/pair', {
                  'code': qr['code'],
                  'installation': installation,
                  'name': Platform.isIOS ? 'iPhone' : 'Android',
                }, onRequestSent: onRequestSent)
                as RowData;
        if (data['token'] is! String || data['owner'] is! String) {
          throw const FormatException();
        }
        final creds = {
          'pairingId': newId(),
          'urls': [
            url,
            for (final other in qr['urls'])
              if (other != url) other,
          ],
          'pin': qr['pin'],
          'installation': installation,
          'installationSeed': ?seed,
          'token': data['token'],
          'owner': data['owner'],
          'phoneCode': ?_phoneCode(data['deviceId']),
          'machineName': ?_name(data['machineName']),
        };
        try {
          await _persist(() async {
            checkBinding();
            final encoded = jsonEncode(creds);
            await storage.write(key: _storageKey, value: encoded);
            if (await storage.read(key: _storageKey) != encoded) {
              throw PairingIssue.storage;
            }
          });
        } catch (_) {
          throw PairingIssue.storage;
        }
        checkBinding();
        _retired = false;
        _credentials = creds;
        _changeConnection(url);
        return;
      } on _NotSent {
        continue;
      }
    }
    throw PairingIssue.unreachable;
  }

  // 自动轮询先检查 canAutoConnect。用户手动重连可再核对 invalid，不复活明确撤权。
  Future<void> connect() async {
    final c = _credentials;
    if (c == null || revoked) return;
    await (_pendingProbe ?? _probe(c));
  }

  // 原证书和令牌仍有效时只刷新地址，不消费配对码，也不改变录音归属。
  Future<bool> refreshAddress(String raw) async {
    final qr = parseQr(raw);
    final c = _credentials;
    if (c == null || revoked || c['pin'] != qr['pin']) return false;
    final result = await _probe(c, scanned: List<String>.from(qr['urls']));
    if (result == null) throw PairingIssue.address;
    return result;
  }

  Future<bool?> _probe(RowData c, {List<String>? scanned, String? verifyAt}) {
    final start = ++_connection;
    if (verifyAt != null) _base = null;
    final pending = _runProbe(c, start, scanned, verifyAt);
    _pendingProbe = pending;
    return pending.whenComplete(() {
      if (identical(_pendingProbe, pending)) _pendingProbe = null;
    });
  }

  // true 为验证通过，false 为已确认授权不可用，null 为暂时离线或结果过期。
  Future<bool?> _runProbe(
    RowData c,
    int start,
    List<String>? scanned,
    String? verifyAt,
  ) async {
    bool current() => start == _connection && identical(c, _credentials);
    final manualCheck = authorizationIssue == AuthorizationIssue.invalid;
    final installation = await _installation(c['pin'], optional: true);
    final seed = await _seed;
    final elapsed = Stopwatch()..start();
    final urls = verifyAt != null ? [verifyAt] : scanned ?? c['urls'];
    for (final String url in urls) {
      // 自动复核限定在发生 401 的原地址。手动重连遇到网络故障仍可尝试备用地址。
      var verifying = verifyAt != null;
      while (current()) {
        final remaining = const Duration(seconds: 12) - elapsed.elapsed;
        if (remaining <= Duration.zero) break;
        try {
          final probe = await _send(url, c, '/list', {
            'kind': 'task',
            'probe': true,
            if (!verifying && !manualCheck) 'installation': ?installation,
          }).timeout(remaining);
          if (!current()) return null;
          if (probe is! List && probe is! RowData) {
            throw const FormatException();
          }
          return _acceptProbe(
            c,
            start,
            url,
            scanned,
            probe,
            installation,
            seed,
          );
        } on _Unauthorized catch (e) {
          if (!current()) return null;
          if (!verifying &&
              !manualCheck &&
              e.issue == AuthorizationIssue.invalid) {
            // 复核只访问本次返回 401 的原地址，不切换候选地址、不发送配对码。
            verifying = true;
            _base = null;
            continue;
          }
          await _deny(c, e.issue);
          return identical(c, _credentials) ? false : null;
        } on IOException {
          break;
        } on TimeoutException {
          break;
        } on FormatException {
          break;
        }
      }
      if (verifying || !current()) break;
    }
    if (current()) _changeConnection(null);
    return null;
  }

  Future<bool?> _acceptProbe(
    RowData c,
    int start,
    String url,
    List<String>? scanned,
    Object probe,
    String? installation,
    String? seed,
  ) async {
    bool current() => start == _connection && identical(c, _credentials);
    // 旧版返回数组，缺失或无效的字段不清空已有显示信息。
    final name = probe is RowData ? _name(probe['machineName']) : null;
    final code = probe is RowData ? _phoneCode(probe['deviceId']) : null;
    final changes = <String, dynamic>{
      if (installation != null && c['installation'] != installation)
        'installation': installation,
      if (seed != null && c['installationSeed'] != seed)
        'installationSeed': seed,
      if (name != null && name != machineName) 'machineName': name,
      if (code != null && code != phoneCode) 'phoneCode': code,
      if (scanned != null || c['urls'].first != url)
        'urls': <String>{
          url,
          ...?scanned,
          ...List<String>.from(c['urls']),
        }.take(8).toList(),
    };
    var addressFailed = false;
    if (changes.isNotEmpty || authorizationIssue != null) {
      try {
        await _persist(() async {
          if (!current()) return;
          final next = {...c, ...changes}..remove('authorizationIssue');
          await storage.write(key: _storageKey, value: jsonEncode(next));
          if (current()) c.addAll(changes);
        });
      } catch (_) {
        // 锁屏时可能无法更新安全存储，仍可继续使用已验证的连接。
        addressFailed = scanned != null;
      }
    }
    if (!current()) return null;
    c.remove('authorizationIssue');
    _changeConnection(url);
    if (addressFailed) throw PairingIssue.addressStorage;
    return true;
  }

  Future<void> _deny(RowData c, AuthorizationIssue issue) async {
    _changeConnection(null);
    c['authorizationIssue'] = issue.name;
    try {
      await _persist(() async {
        if (!identical(c, _credentials)) return;
        await storage.write(key: _storageKey, value: jsonEncode(c));
      });
    } catch (_) {
      // 安全存储暂时只读也不能让当前会话继续轮询。
    }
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
    } on _Unauthorized catch (e) {
      if (start == _connection && identical(c, _credentials)) {
        if (e.issue == AuthorizationIssue.invalid) {
          await _probe(c, verifyAt: url);
        } else {
          await _deny(c, e.issue);
        }
      }
      // 复核只确认连接，绝不代替原业务回执。
      rethrow;
    } on IOException {
      if (start == _connection) _changeConnection(null);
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
    RowData body, {
    void Function()? onRequestSent,
  }) async {
    // 只信任扫码时确认的证书，禁止将令牌重定向到其他主机。
    final probe = body['probe'] == true;
    final client = HttpClient(context: SecurityContext(withTrustedRoots: false))
      ..findProxy = ((_) => 'DIRECT')
      ..connectionTimeout = Duration(seconds: probe ? 3 : 5)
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
      final response = req.close();
      onRequestSent?.call();
      final res = await response.timeout(
        Duration(
          seconds: path == '/pair'
              ? 100
              : probe
              ? 4
              : 30,
        ),
      );
      if (path == '/pair' && (res.statusCode == 403 || res.statusCode == 401)) {
        throw PairingIssue.declined;
      }
      if (res.statusCode == 401) throw await _Unauthorized.read(res);
      if (probe && (res.statusCode < 200 || res.statusCode >= 300)) {
        throw const HttpException('连接探测失败');
      }
      if (res.statusCode == 503 && !path.startsWith('/agent/')) {
        throw const HttpException('电脑服务暂不可用');
      }
      if (res.statusCode < 200 || res.statusCode >= 300) {
        if (path.startsWith('/agent/')) throw AgentRequestError(res.statusCode);
        throw StateError('请求未确认 (${res.statusCode})');
      }
      final raw = await res
          .transform(utf8.decoder)
          .join()
          .timeout(Duration(seconds: probe ? 4 : 30));
      return raw.isEmpty ? null : jsonDecode(raw);
    } finally {
      client.close(force: true);
    }
  }
}
