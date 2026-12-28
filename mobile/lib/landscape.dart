import 'package:flutter/cupertino.dart';

import 'perch_ui.dart';

/// 同一片山景用于首页、主题缩略图与设备屏幕，前景文字一侧保持留白。
class PerchSky extends StatelessWidget {
  const PerchSky({this.night, this.compact = false, super.key});
  final bool? night;
  final bool compact;
  @override
  Widget build(BuildContext context) => RepaintBoundary(
    child: CustomPaint(
      painter: _Landscape(night ?? PerchInk.dark(context), compact),
      size: Size.infinite,
    ),
  );
}

class _Landscape extends CustomPainter {
  const _Landscape(this.dark, this.compact);
  final bool dark, compact;
  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) return;
    final w = size.width, h = size.height;
    final rect = Offset.zero & size;
    final base = dark ? const Color(0xff0d151e) : const Color(0xfff1f5f8);
    final brush = Paint();
    canvas.save();
    canvas.clipRect(rect);
    canvas.drawRect(
      rect,
      brush
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: dark
              ? const [Color(0xff132840), Color(0xff23415b), Color(0xff233c50)]
              : const [Color(0xffcdebf5), Color(0xffedf7f6), Color(0xfff1f5f8)],
          stops: const [0, .64, 1],
        ).createShader(rect),
    );
    final r = (compact ? w * .088 : w * .047).clamp(0.0, h * .145);
    final sun = Offset(w * (compact ? .69 : .61), h * (compact ? .35 : .46));
    final glow = dark ? const Color(0xffcbebff) : const Color(0xffffd490);
    canvas.drawCircle(
      sun,
      r * 3,
      brush
        ..shader = RadialGradient(
          colors: [
            glow.withValues(alpha: dark ? .2 : .56),
            glow.withValues(alpha: 0),
          ],
        ).createShader(Rect.fromCircle(center: sun, radius: r * 3)),
    );
    brush.shader = null;
    if (dark) {
      canvas.drawPath(
        Path.combine(
          PathOperation.difference,
          Path()..addOval(Rect.fromCircle(center: sun, radius: r)),
          Path()..addOval(
            Rect.fromCircle(
              center: sun + Offset(r * .48, -r * .36),
              radius: r * .9,
            ),
          ),
        ),
        brush..color = glow,
      );
      for (final (x, y) in const [
        (.26, .22),
        (.49, .42),
        (.7, .17),
        (.72, .4),
        (.34, .36),
        (.92, .24),
        (.42, .16),
        (.57, .26),
      ]) {
        canvas.drawCircle(Offset(w * x, h * y), r * .055, brush..color = glow);
      }
    } else {
      canvas.drawCircle(sun, r, brush..color = const Color(0xffffce82));
    }
    // 由远及近，山脊之间保留浅色薄雾。
    canvas.save();
    canvas.scale(w / 400, h / 160);
    void ridge(Path path, int day, int night) {
      path
        ..lineTo(410, 165)
        ..lineTo(-10, 165)
        ..close();
      canvas.drawPath(path, brush..color = Color(dark ? night : day));
    }

    ridge(
      Path()
        ..moveTo(-10, 67)
        ..quadraticBezierTo(28, 39, 89, 74)
        ..cubicTo(157, 113, 176, 53, 218, 82)
        ..quadraticBezierTo(254, 106, 300, 61)
        ..quadraticBezierTo(330, 36, 362, 61)
        ..lineTo(410, 79),
      0xffb9dfe6,
      0xff345873,
    );
    ridge(
      Path()
        ..moveTo(-10, 119)
        ..quadraticBezierTo(50, 86, 125, 98)
        ..cubicTo(183, 116, 192, 74, 235, 93)
        ..cubicTo(304, 121, 352, 37, 410, 53),
      0xff8fc9d4,
      0xff2a505f,
    );
    ridge(
      Path()
        ..moveTo(-10, 104)
        ..cubicTo(160, 129, 169, 101, 213, 115)
        ..cubicTo(278, 144, 332, 72, 410, 88),
      0xff65a8b8,
      0xff19394a,
    );
    if (!dark && !compact) {
      for (final (x, y, s) in const [
        (174.0, 62.0, 1.0),
        (189.0, 55.0, .67),
        (202.0, 65.0, .52),
      ]) {
        canvas.drawPath(
          Path()
            ..moveTo(x - 6 * s, y - 2 * s)
            ..quadraticBezierTo(x - 2 * s, y - 2 * s, x, y + 1 * s)
            ..quadraticBezierTo(x + s, y - 3 * s, x + 6 * s, y - 4 * s),
          Paint()
            ..color = const Color(0xff42758a)
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1.45 * s
            ..strokeCap = StrokeCap.round,
        );
      }
    }
    canvas.restore();
    if (!compact) {
      canvas.drawRect(
        rect,
        brush
          ..shader = LinearGradient(
            colors: [
              base,
              base.withValues(alpha: .9),
              base.withValues(alpha: .02),
            ],
            stops: const [0, .22, .67],
          ).createShader(rect),
      );
      canvas.drawRect(
        rect,
        brush
          ..shader = LinearGradient(
            colors: [base.withValues(alpha: 0), base],
            begin: const Alignment(0, .03),
            end: Alignment.bottomCenter,
          ).createShader(rect),
      );
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(_Landscape old) =>
      old.dark != dark || old.compact != compact;
}

class DeviceArt extends StatelessWidget {
  const DeviceArt({required this.connected, this.width = 152, super.key});
  final bool connected;
  final double width;
  @override
  Widget build(BuildContext context) {
    final edge = PerchInk.accent.resolveFrom(context);
    Widget screen(double w, double h, double radius, Widget child) => Container(
      width: w,
      height: h,
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(radius),
        color: edge,
        boxShadow: [
          BoxShadow(
            color: edge.withValues(alpha: .19),
            blurRadius: 12,
            offset: const Offset(0, 6),
          ),
        ],
      ),
      padding: const EdgeInsets.all(3.5),
      child: ClipRRect(
        borderRadius: BorderRadius.circular(radius - 3),
        child: child,
      ),
    );
    return SizedBox(
      width: width,
      height: width * .72,
      child: FittedBox(
        child: SizedBox(
          width: 160,
          height: 115,
          child: Stack(
            children: [
              Positioned(
                left: 54,
                bottom: 6,
                child: Container(
                  width: 24,
                  height: 30,
                  color: edge.withValues(alpha: .55),
                ),
              ),
              Positioned(
                left: 39,
                bottom: 3,
                child: Container(
                  width: 54,
                  height: 5,
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(4),
                    color: edge,
                  ),
                ),
              ),
              Positioned(
                top: 14,
                left: 2,
                child: screen(128, 79, 10, const PerchSky(compact: true)),
              ),
              Positioned(
                right: 5,
                bottom: 2,
                child: screen(
                  43,
                  77,
                  10,
                  ColoredBox(
                    color: PerchInk.surface.resolveFrom(context),
                    child: Icon(
                      connected
                          ? CupertinoIcons.check_mark_circled_solid
                          : CupertinoIcons.qrcode,
                      color: connected
                          ? PerchInk.teal.resolveFrom(context)
                          : edge,
                      size: 26,
                    ),
                  ),
                ),
              ),
              Positioned(
                top: 0,
                right: 0,
                child: Icon(
                  CupertinoIcons.wifi,
                  size: 23,
                  color: PerchInk.teal.resolveFrom(context),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
