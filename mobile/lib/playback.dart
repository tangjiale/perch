part of 'main.dart';

class Playback extends StatefulWidget {
  const Playback(this.pc, this.row, {super.key});
  final Desktop pc;
  final RowData row;
  @override
  State<Playback> createState() => _PlaybackState();
}

class _PlaybackState extends State<Playback> {
  final player = AudioPlayer();
  late final int total = widget.row['durationMs'];
  int offset = 0, cursor = 0, end = 0, epoch = 0;
  bool playing = false;
  String error = '';
  @override
  void initState() {
    super.initState();
    player.onPositionChanged.listen((d) {
      if (mounted && playing) {
        setState(() => cursor = (offset + d.inMilliseconds).clamp(0, total));
      }
    });
    player.onPlayerComplete.listen((_) {
      if (!mounted || !playing) return;
      if (end < total) {
        unawaited(play(end));
      } else {
        setState(() {
          cursor = 0;
          playing = false;
        });
      }
    });
  }

  Future<void> play(int start) async {
    final n = ++epoch;
    setState(() {
      playing = true;
      offset = cursor = start;
      end = (start + 20000).clamp(0, total);
      error = '';
    });
    try {
      final audio = await widget.pc.post('/audio', {
        'id': widget.row['id'],
        'startMs': offset,
        'endMs': end,
      });
      if (mounted && epoch == n) {
        await player.play(
          BytesSource(
            base64Decode(audio['audioBase64']),
            mimeType: 'audio/wav',
          ),
        );
      }
    } catch (_) {
      if (mounted && epoch == n) {
        setState(() {
          playing = false;
          error = '无法读取录音，请确认电脑在线';
        });
      }
    }
  }

  void pause() {
    epoch++;
    unawaited(player.stop());
    setState(() => playing = false);
  }

  @override
  void dispose() {
    epoch++;
    unawaited(player.dispose());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Column(
    children: [
      Row(
        children: [
          CupertinoButton(
            onPressed: playing
                ? pause
                : () => play(cursor >= total ? 0 : cursor),
            child: Icon(
              playing ? CupertinoIcons.pause_fill : CupertinoIcons.play_fill,
            ),
          ),
          Expanded(
            child: CupertinoSlider(
              value: cursor.toDouble(),
              max: total.toDouble(),
              onChangeStart: (_) => pause(),
              onChanged: (n) => setState(() => cursor = n.toInt()),
            ),
          ),
          Text(clock(cursor ~/ 1000)),
        ],
      ),
      if (error.isNotEmpty) Text(error),
    ],
  );
}
