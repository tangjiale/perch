import codexIcon from "./icons/codex.svg";
import claudeIcon from "./icons/claude.svg";
import antigravityIcon from "./icons/antigravity.svg";
import grokIcon from "./icons/grok.svg";
import opencodeIcon from "./icons/opencode.svg";
import deepseekIcon from "./icons/deepseek.svg";
import glmIcon from "./icons/glm.svg";

interface IconProps {
  agentType: string;
  size?: number;
  className?: string;
}

const PROVIDER_ICON_MAP: Record<string, string> = {
  codex: codexIcon,
  claude: claudeIcon,
  antigravity: antigravityIcon,
  grok: grokIcon,
  opencode: opencodeIcon,
  opencode_go: opencodeIcon,
  dsh: deepseekIcon,
  deepseek_api: deepseekIcon,
  glm_coding_plan: glmIcon,
  zcode: glmIcon,
};

/** 各家 Agent / 订阅的官方本地静态 SVG 图标（零远程请求、无 mask/filter ID 冲突）。 */
export function ProviderIcon({ agentType, size = 16, className = "" }: IconProps) {
  const src = PROVIDER_ICON_MAP[agentType];
  if (!src) {
    return (
      <svg
        width={size}
        height={size}
        viewBox="0 0 24 24"
        fill="none"
        xmlns="http://www.w3.org/2000/svg"
        className={`ah-provider-icon ah-icon-${agentType} ${className}`.trim()}
        aria-hidden="true"
      >
        <circle cx="12" cy="12" r="7" stroke="currentColor" strokeWidth="1.8" />
      </svg>
    );
  }
  return (
    <img
      src={src}
      width={size}
      height={size}
      alt=""
      aria-hidden="true"
      draggable={false}
      className={`ah-provider-icon ah-icon-${agentType} ${className}`.trim()}
      style={{
        width: size,
        height: size,
        display: "inline-block",
        flexShrink: 0,
        objectFit: "contain",
      }}
    />
  );
}

export const AGENT_DISPLAY_NAMES: Record<string, string> = {
  codex: "Codex",
  claude: "Claude Code",
  antigravity: "Antigravity",
  grok: "Grok",
  opencode: "OpenCode",
  dsh: "DSH Harness",
  opencode_go: "OpenCode Go",
  glm_coding_plan: "GLM Coding Plan",
  deepseek_api: "DeepSeek API",
};
