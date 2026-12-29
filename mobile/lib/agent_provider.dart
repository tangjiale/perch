import 'package:flutter/cupertino.dart';

import 'perch_ui.dart';

// 与 PC 的 agent-hub/ProviderIcons.tsx 共用品牌映射。PNG 从同目录 SVG 导出，保留蒙版和滤镜。
const _providers = {
  'codex': ('Codex', 'codex'),
  'claude': ('Claude Code', 'claude'),
  'antigravity': ('Antigravity', 'antigravity'),
  'grok': ('Grok', 'grok'),
  'opencode': ('OpenCode', 'opencode'),
  'opencode_go': ('OpenCode Go', 'opencode'),
  'dsh': ('DSH Harness', 'deepseek'),
  'deepseek_api': ('DeepSeek API', 'deepseek'),
  'kimi': ('Kimi Code', 'kimi'),
  'pi': ('Pi', 'pi'),
  'glm_coding_plan': ('GLM Coding Plan', 'glm'),
  'minimax': ('MiniMax', 'minimax'),
  'zcode': ('zcode', 'glm'),
};

String agentName(String? type) {
  final id = type?.trim() ?? '';
  return _providers[id.toLowerCase()]?.$1 ?? (id.isEmpty ? 'Agent' : id);
}

class AgentIcon extends StatelessWidget {
  const AgentIcon(this.type, {super.key});
  final String? type;

  @override
  Widget build(BuildContext context) {
    final icon = _providers[type?.trim().toLowerCase()]?.$2;
    if (icon == null) {
      return SizedBox.square(
        dimension: 34,
        child: Icon(
          CupertinoIcons.circle,
          color: PerchInk.ink.resolveFrom(context),
          size: 16,
        ),
      );
    }
    return Container(
      width: 34,
      height: 34,
      padding: const EdgeInsets.all(5),
      decoration: BoxDecoration(
        color: PerchInk.surface.resolveFrom(context),
        border: Border.all(
          color: PerchInk.rule.resolveFrom(context),
          width: .5,
        ),
        borderRadius: BorderRadius.circular(11),
      ),
      child: Image.asset(
        'assets/agents/$icon.png',
        excludeFromSemantics: true,
        filterQuality: FilterQuality.medium,
      ),
    );
  }
}
