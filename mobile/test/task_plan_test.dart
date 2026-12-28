import 'package:flutter_test/flutter_test.dart';
import 'package:perch_mobile/task_plan.dart';

void main() {
  test('本地任务按选定时区读写，保存 UTC 时间', () {
    final plan = TaskPlan({
      'kind': 'timed',
      'timezone': 'Asia/Shanghai',
      'start': '2026-01-01T01:00:00Z',
    }, remote: false);
    expect(plan.label(plan.start), '2026-01-01 09:00');
    plan.end = DateTime.utc(2026, 1, 1, 10, 30);
    final output = plan.serialize(requireBoth: false, remind: true)!;
    expect(DateTime.parse(output['end']), DateTime.utc(2026, 1, 1, 2, 30));
    expect(output['timezone'], 'Asia/Shanghai');
  });
  test('拒绝夏令时切换时不存在或有歧义的时间', () {
    final plan = TaskPlan(null, remote: false)..zone = 'America/New_York';
    for (final v in [
      DateTime.utc(2026, 3, 8, 2, 30),
      DateTime.utc(2026, 11, 1, 1, 30),
    ]) {
      plan.start = v;
      expect(
        () => plan.serialize(requireBoth: false, remind: false),
        throwsFormatException,
      );
    }
  });
}
