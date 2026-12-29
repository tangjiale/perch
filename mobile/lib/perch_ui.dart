import 'package:flutter/cupertino.dart';

/// 让颜色随当前页面主题变化，包括手动选择的浅色和深色。
abstract final class PerchInk {
  static const accent = CupertinoDynamicColor.withBrightness(
    color: Color(0xff286d84),
    darkColor: Color(0xff89cede),
  );
  static const ink = CupertinoDynamicColor.withBrightness(
    color: Color(0xff192b38),
    darkColor: Color(0xffeef5f9),
  );
  static const muted = CupertinoDynamicColor.withBrightness(
    color: Color(0xff596d7d),
    darkColor: Color(0xffa2b4c3),
  );
  static const canvas = CupertinoDynamicColor.withBrightness(
    color: Color(0xfff4f6f8),
    darkColor: Color(0xff10171f),
  );
  static const surface = CupertinoDynamicColor.withBrightness(
    color: Color(0xfffdfeff),
    darkColor: Color(0xff1b2631),
  );
  static const rule = CupertinoDynamicColor.withBrightness(
    color: Color(0xffdce4ea),
    darkColor: Color(0xff30414f),
  );
  static const teal = CupertinoDynamicColor.withBrightness(
    color: Color(0xff08796f),
    darkColor: Color(0xff52dec2),
  );
  static const blue = CupertinoDynamicColor.withBrightness(
    color: Color(0xff3069d3),
    darkColor: Color(0xff83b4ff),
  );
  static const coral = CupertinoDynamicColor.withBrightness(
    color: Color(0xffbf4146),
    darkColor: Color(0xffff8a87),
  );
  static const orange = CupertinoDynamicColor.withBrightness(
    color: Color(0xffa4570d),
    darkColor: Color(0xffffb867),
  );
  static const violet = CupertinoDynamicColor.withBrightness(
    color: Color(0xff7851c9),
    darkColor: Color(0xffbea0ff),
  );

  static CupertinoDynamicColor module(int k) => switch (k) {
    1 => teal,
    2 => blue,
    _ => accent,
  };
  static bool dark(BuildContext c) =>
      CupertinoTheme.brightnessOf(c) == Brightness.dark;
  static bool solid(BuildContext c) =>
      MediaQuery.highContrastOf(c) || MediaQuery.disableAnimationsOf(c);
}

/// 保留系统中西文字体和动态字号，取消默认西文负字距对中文正文的挤压。
abstract final class PerchType {
  static const _base = CupertinoTextThemeData(primaryColor: PerchInk.accent);
  static final theme = _base.copyWith(
    textStyle: _base.textStyle.copyWith(
      color: PerchInk.ink,
      fontSize: 16,
      letterSpacing: 0,
      height: 1.35,
    ),
    actionTextStyle: _base.actionTextStyle.copyWith(
      fontSize: 16,
      letterSpacing: 0,
      fontWeight: FontWeight.w500,
    ),
    navTitleTextStyle: _base.navTitleTextStyle.copyWith(
      color: PerchInk.ink,
      letterSpacing: 0,
      fontWeight: FontWeight.w600,
    ),
    navActionTextStyle: _base.navActionTextStyle.copyWith(
      fontSize: 16,
      letterSpacing: 0,
    ),
    tabLabelTextStyle: _base.tabLabelTextStyle.copyWith(
      fontSize: 11,
      letterSpacing: 0,
    ),
  );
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
        color: tone.withValues(alpha: PerchInk.dark(context) ? .16 : .08),
        borderRadius: BorderRadius.circular(size * .33),
      ),
      child: Icon(icon, size: size * .56, color: tone),
    );
  }
}

class PerchPanel extends StatelessWidget {
  static const radius = 16.0;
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
      borderRadius: BorderRadius.circular(radius),
      border: MediaQuery.highContrastOf(context)
          ? Border.all(color: PerchInk.muted.resolveFrom(context))
          : null,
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
  Offset origin = Offset.zero;
  void update(bool value) {
    if (value != down) setState(() => down = value);
  }

  @override
  Widget build(BuildContext context) => Listener(
    onPointerDown: (event) {
      origin = event.position;
      update(true);
    },
    onPointerMove: (event) {
      // 滚动时释放按压状态，避免滑动列表时卡片跟随手指持续缩小。
      if (down && (event.position - origin).distanceSquared > 100) {
        update(false);
      }
    },
    onPointerUp: (_) => update(false),
    onPointerCancel: (_) => update(false),
    child: AnimatedScale(
      duration: PerchMotion.duration(context, down ? 100 : 220),
      curve: down ? PerchMotion.settle : PerchMotion.spring,
      scale: down && !MediaQuery.disableAnimationsOf(context) ? .975 : 1,
      child: widget.child,
    ),
  );
}

/// 只动画新内容。切换电脑、列表或筛选时，不让旧内容继续响应点击。
class Reveal extends StatelessWidget {
  const Reveal({required this.child, this.offset = 7, super.key});
  final Widget child;
  final double offset;
  @override
  Widget build(BuildContext context) {
    if (MediaQuery.disableAnimationsOf(context)) return child;
    return TweenAnimationBuilder<double>(
      tween: Tween(begin: 0, end: 1),
      duration: PerchMotion.duration(context, 240),
      curve: PerchMotion.settle,
      builder: (_, t, child) => Transform.translate(
        offset: Offset(0, offset * (1 - t)),
        child: Opacity(opacity: .55 + .45 * t, child: child),
      ),
      child: child,
    );
  }
}

/// 用量、待办数等读数共用轻微的上移反馈。只保留当前值供显示和读屏。
class NumberFeedback extends StatelessWidget {
  const NumberFeedback({required this.child, super.key});
  final Text child;

  @override
  Widget build(BuildContext context) {
    if (MediaQuery.disableAnimationsOf(context)) return child;
    return AnimatedSwitcher(
      duration: PerchMotion.duration(context),
      switchInCurve: PerchMotion.spring,
      layoutBuilder: (current, _) => current!,
      transitionBuilder: (child, animation) => SlideTransition(
        position: Tween(
          begin: const Offset(0, .18),
          end: Offset.zero,
        ).animate(animation),
        child: child,
      ),
      child: child,
    );
  }
}

class PerchProgress extends StatelessWidget {
  const PerchProgress(this.fraction, this.tone, {super.key});
  final double fraction;
  final Color tone;

  @override
  Widget build(BuildContext context) {
    final radius = BorderRadius.circular(4);
    Widget fill(double progress) => FractionallySizedBox(
      alignment: Alignment.centerLeft,
      widthFactor: progress.clamp(0.0, 1.0),
      child: DecoratedBox(
        decoration: BoxDecoration(color: tone, borderRadius: radius),
      ),
    );
    final duration = PerchMotion.duration(context, 320);
    return Container(
      height: 7,
      decoration: BoxDecoration(
        color: PerchInk.rule.resolveFrom(context),
        borderRadius: radius,
      ),
      child: duration == Duration.zero
          ? fill(fraction)
          : TweenAnimationBuilder<double>(
              duration: duration,
              curve: PerchMotion.settle,
              tween: Tween(begin: 0, end: fraction),
              builder: (_, progress, _) => fill(progress),
            ),
    );
  }
}
