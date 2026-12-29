part of 'main.dart';

class _Appearance extends StatelessWidget {
  const _Appearance(this.value, this.change);
  final Brightness? value;
  final ValueChanged<Brightness?> change;
  @override
  Widget build(BuildContext context) => PerchPanel(
    padding: const EdgeInsets.all(12),
    child: Row(
      children: [
        for (final mode in [null, Brightness.light, Brightness.dark])
          Expanded(child: _option(context, mode)),
      ],
    ),
  );
  Widget _option(BuildContext context, Brightness? mode) {
    final label = switch (mode) {
      null => '跟随系统',
      Brightness.light => '浅色',
      Brightness.dark => '深色',
    };
    final chosen = value == mode;
    return Semantics(
      selected: chosen,
      child: PressFeedback(
        child: CupertinoButton(
          padding: const EdgeInsets.symmetric(horizontal: 4),
          onPressed: () => change(mode),
          child: Column(
            children: [
              AnimatedScale(
                scale: chosen || MediaQuery.disableAnimationsOf(context)
                    ? 1
                    : .95,
                duration: PerchMotion.duration(context),
                curve: PerchMotion.spring,
                child: AnimatedContainer(
                  duration: PerchMotion.duration(context),
                  curve: PerchMotion.settle,
                  height: 64,
                  padding: const EdgeInsets.all(2),
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(14),
                    border: Border.all(
                      width: 2,
                      color: chosen
                          ? PerchInk.accent.resolveFrom(context)
                          : const Color(0x00000000),
                    ),
                  ),
                  child: ClipRRect(
                    borderRadius: BorderRadius.circular(10),
                    child: Stack(
                      fit: StackFit.expand,
                      children: [
                        PerchSky(night: mode == Brightness.dark, compact: true),
                        if (mode == null)
                          const ClipRect(
                            clipper: _RightHalf(),
                            child: PerchSky(night: true, compact: true),
                          ),
                        Positioned(
                          right: 5,
                          bottom: 5,
                          child: AnimatedScale(
                            duration: PerchMotion.duration(context),
                            curve: PerchMotion.spring,
                            scale: chosen ? 1 : 0,
                            child: DecoratedBox(
                              decoration: BoxDecoration(
                                shape: BoxShape.circle,
                                color: PerchInk.surface.resolveFrom(context),
                              ),
                              child: Icon(
                                CupertinoIcons.checkmark_circle_fill,
                                size: 18,
                                color: PerchInk.accent.resolveFrom(context),
                              ),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
              const SizedBox(height: 6),
              Text(
                label,
                textAlign: TextAlign.center,
                style: TextStyle(
                  fontSize: 14,
                  color: (chosen ? PerchInk.accent : PerchInk.ink).resolveFrom(
                    context,
                  ),
                  fontWeight: chosen ? FontWeight.w600 : FontWeight.w400,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _RightHalf extends CustomClipper<Rect> {
  const _RightHalf();
  @override
  Rect getClip(Size size) =>
      Rect.fromLTWH(size.width / 2, 0, size.width / 2, size.height);
  @override
  bool shouldReclip(_RightHalf oldClipper) => false;
}

class _DeviceInfo extends StatelessWidget {
  const _DeviceInfo(this.pc);
  final Desktop pc;
  @override
  Widget build(BuildContext context) {
    final name = pc.machineName;
    final label = pc.owner == null
        ? '未绑定电脑'
        : pc.connected
        ? '已连接'
        : pc.revoked
        ? '已撤销授权'
        : '电脑离线';
    final tone = pc.connected ? PerchInk.teal : PerchInk.muted;
    return Padding(
      padding: const EdgeInsets.all(16),
      child: Row(
        children: [
          DeviceArt(connected: pc.connected, width: 90),
          const SizedBox(width: 16),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  name ?? label,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontWeight: FontWeight.w600,
                    fontSize: 18,
                    color: PerchInk.ink.resolveFrom(context),
                  ),
                ),
                if (name != null)
                  Padding(
                    padding: const EdgeInsets.only(top: 5),
                    child: _Meta(CupertinoIcons.circle_fill, label, tone),
                  ),
                if (pc.owner != null)
                  Padding(
                    padding: const EdgeInsets.only(top: 5),
                    child: Text(
                      pc.phoneCode == null
                          ? pc.deviceLabel.split('\n').last
                          : '本机配对编号  ${pc.phoneCode}',
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        color: PerchInk.muted.resolveFrom(context),
                        fontSize: 12,
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
