import 'package:flutter/cupertino.dart';

/// 让颜色随当前页面主题变化，包括手动选择的浅色和深色。
abstract final class PerchInk {
  static const accent = CupertinoDynamicColor.withBrightness(
    color: Color(0xff286d84),
    darkColor: Color(0xff89cede),
  );
  static const ink = CupertinoDynamicColor.withBrightness(
    color: Color(0xff142738),
    darkColor: Color(0xffeef5f9),
  );
  static const muted = CupertinoDynamicColor.withBrightness(
    color: Color(0xff627585),
    darkColor: Color(0xffa2b4c3),
  );
  static const canvas = CupertinoDynamicColor.withBrightness(
    color: Color(0xfff1f5f8),
    darkColor: Color(0xff0d151e),
  );
  static const surface = CupertinoDynamicColor.withBrightness(
    color: Color(0xfffdfeff),
    darkColor: Color(0xff182430),
  );
  static const rule = CupertinoDynamicColor.withBrightness(
    color: Color(0xffdee7ee),
    darkColor: Color(0xff30414f),
  );
  static const teal = CupertinoDynamicColor.withBrightness(
    color: Color(0xff008273),
    darkColor: Color(0xff52dec2),
  );
  static const blue = CupertinoDynamicColor.withBrightness(
    color: Color(0xff3069d3),
    darkColor: Color(0xff83b4ff),
  );
  static const coral = CupertinoDynamicColor.withBrightness(
    color: Color(0xffd14245),
    darkColor: Color(0xffff8a87),
  );
  static const orange = CupertinoDynamicColor.withBrightness(
    color: Color(0xffb26412),
    darkColor: Color(0xffffb867),
  );
  static const violet = CupertinoDynamicColor.withBrightness(
    color: Color(0xff7851c9),
    darkColor: Color(0xffbea0ff),
  );

  static CupertinoDynamicColor module(int k) => switch (k) {
    1 => teal,
    2 => coral,
    3 => blue,
    4 => violet,
    _ => accent,
  };
  static bool dark(BuildContext c) =>
      CupertinoTheme.brightnessOf(c) == Brightness.dark;
  static bool solid(BuildContext c) =>
      MediaQuery.highContrastOf(c) || MediaQuery.disableAnimationsOf(c);
}

class ColorGlyph extends StatelessWidget {
  const ColorGlyph(this.icon, this.color, {this.size = 32, super.key});
  final IconData icon;
  final CupertinoDynamicColor color;
  final double size;
  @override
  Widget build(BuildContext context) {
    final tone = color.resolveFrom(context);
    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: tone.withValues(alpha: PerchInk.dark(context) ? .155 : .10),
        borderRadius: BorderRadius.circular(size * .32),
      ),
      child: Icon(icon, size: size * .56, color: tone),
    );
  }
}

class PerchPanel extends StatelessWidget {
  const PerchPanel({
    required this.child,
    this.padding = EdgeInsets.zero,
    super.key,
  });
  final EdgeInsetsGeometry padding;
  final Widget child;
  @override
  Widget build(BuildContext context) => DecoratedBox(
    decoration: BoxDecoration(
      color: PerchInk.surface.resolveFrom(context),
      borderRadius: BorderRadius.circular(19),
      boxShadow: const [
        BoxShadow(
          color: Color(0x070f4663),
          blurRadius: 14,
          offset: Offset(0, 4),
        ),
        BoxShadow(
          color: Color(0x070f4663),
          blurRadius: 2,
          offset: Offset(0, 1),
        ),
      ],
    ),
    child: Padding(padding: padding, child: child),
  );
}

abstract final class PerchMotion {
  static const settle = Cubic(.2, .9, .3, 1);
  static const spring = Cubic(.22, 1.12, .36, 1);
  static Duration duration(BuildContext context, [int ms = 220]) =>
      MediaQuery.disableAnimationsOf(context)
      ? Duration.zero
      : Duration(milliseconds: ms);
}

/// 只监听指针，点击与辅助功能交给内部原生按钮。
class PressFeedback extends StatefulWidget {
  const PressFeedback({required this.child, super.key});
  final Widget child;
  @override
  State<PressFeedback> createState() => _PressFeedbackState();
}

class _PressFeedbackState extends State<PressFeedback> {
  bool down = false;
  void update(bool value) {
    if (value != down) setState(() => down = value);
  }

  @override
  Widget build(BuildContext context) => Listener(
    onPointerDown: (_) => update(true),
    onPointerUp: (_) => update(false),
    onPointerCancel: (_) => update(false),
    child: AnimatedScale(
      duration: PerchMotion.duration(context, down ? 100 : 220),
      curve: down ? PerchMotion.settle : PerchMotion.spring,
      scale: down ? .975 : 1,
      child: widget.child,
    ),
  );
}

/// 只动画新内容。切换电脑、列表或筛选时，不让旧内容继续响应点击。
class Reveal extends StatelessWidget {
  const Reveal({required this.child, this.offset = 10, super.key});
  final Widget child;
  final double offset;
  @override
  Widget build(BuildContext context) {
    if (MediaQuery.disableAnimationsOf(context)) return child;
    return TweenAnimationBuilder<double>(
      tween: Tween(begin: 0, end: 1),
      duration: PerchMotion.duration(context, 260),
      curve: PerchMotion.settle,
      builder: (_, t, child) => Transform.translate(
        offset: Offset(0, offset * (1 - t)),
        child: Opacity(opacity: .36 + .64 * t, child: child),
      ),
      child: child,
    );
  }
}
