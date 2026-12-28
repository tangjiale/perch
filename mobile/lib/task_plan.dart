import 'package:timezone/data/latest.dart' as database;
import 'package:timezone/timezone.dart' as tz;
import 'desktop.dart';

// 用 UTC 容器存放表单上的日历数字，实际时区仅在读写时转换。
DateTime wallTime(DateTime t) =>
    DateTime.utc(t.year, t.month, t.day, t.hour, t.minute);
DateTime dateOnly(DateTime t) => DateTime.utc(t.year, t.month, t.day);

class TaskPlan {
  static bool _initialized = false;
  String zone;
  bool allDay;
  DateTime? start, end;
  bool edited = false;
  TaskPlan(RowData? schedule, {required bool remote})
    : zone = schedule?['timezone'] ?? 'Asia/Shanghai',
      allDay = remote || schedule?['kind'] == 'all_day' {
    if (!_initialized) {
      database.initializeTimeZones();
      _initialized = true;
    }
    DateTime? read(String key) {
      final t = DateTime.tryParse(schedule?[key] ?? '');
      if (t == null) return null;
      if (schedule?['kind'] == 'all_day') {
        return key == 'end'
            ? dateOnly(t).subtract(const Duration(days: 1))
            : dateOnly(t);
      }
      final location = tz.timeZoneDatabase.locations[zone];
      final local = location == null ? t : tz.TZDateTime.from(t, location);
      return allDay ? dateOnly(local) : wallTime(local);
    }

    start = read('start');
    end = read('end');
  }
  DateTime get now => wallTime(
    tz.TZDateTime.now(tz.timeZoneDatabase.locations[zone] ?? tz.UTC),
  );
  static Iterable<String> get zones => tz.timeZoneDatabase.locations.keys;
  String label(DateTime? v) => v == null
      ? '未设置'
      : v
            .toIso8601String()
            .substring(0, allDay ? 10 : 16)
            .replaceFirst('T', ' ');

  void forExecution() {
    allDay = true;
    start = dateOnly(start ?? now);
    if (end != null) end = dateOnly(end!);
    edited = true;
  }

  // 用时区规则验证当地时间唯一，避免夏令时切换时被自动归到另一小时。
  String timed(DateTime value) {
    final loc = tz.getLocation(zone);
    final offsets = {
      for (final days in [-1, 0, 1])
        tz.TZDateTime.from(value.add(Duration(days: days)), loc).timeZoneOffset,
    };
    final possible = offsets
        .map((o) => tz.TZDateTime.from(value.subtract(o), loc))
        .where((t) => wallTime(t) == value)
        .toList();
    if (possible.length != 1) {
      throw const FormatException('该时区的时间不存在或有重复，请重新选择');
    }
    return possible.single.toUtc().toIso8601String();
  }

  RowData? serialize({required bool requireBoth, required bool remind}) {
    if (requireBoth && (start == null || end == null)) {
      throw const FormatException('禅道执行需要填写开始和结束日期');
    }
    if (remind && end == null) throw const FormatException('到期提醒需要设置结束时间');
    if (start == null && end != null) {
      throw const FormatException('请先填写开始日期或时间');
    }
    if (start == null) return null;
    if (end != null && (end!.isBefore(start!) || (!allDay && end == start))) {
      throw FormatException(allDay ? '结束日期不能早于开始日期' : '结束时间必须晚于开始时间');
    }
    if (!zones.contains(zone)) throw const FormatException('请选择有效时区');
    return {
      'kind': allDay ? 'all_day' : 'timed',
      'timezone': zone,
      'start': allDay ? label(start) : timed(start!),
      if (end != null)
        'end': allDay ? label(end!.add(const Duration(days: 1))) : timed(end!),
    };
  }
}
