import type { StorageInfo } from "./types";
import { taskPageKey } from "./task-page";
import { assignmentKey } from "./assignment-notifications";

type Scope = Pick<StorageInfo, "workspaceId" | "generationId">;
export type MobileUpdate = Scope & { kind: string };

export function mobileRefreshKeys(info: Scope, update?: MobileUpdate | null): readonly (readonly string[])[] {
  const { workspaceId, generationId } = info;
  if (!update || update.workspaceId !== workspaceId || update.generationId !== generationId) return [];
  switch (update.kind) {
    case "meeting": return [["meetings"]];
    case "requirement": return [["requirements", workspaceId]];
    case "bug": return [["workspace"], assignmentKey(workspaceId)];
    // 手机将需求转成任务时，两边的关联状态都需要更新。
    case "task": return [["workspace"], taskPageKey(workspaceId), ["requirements", workspaceId], assignmentKey(workspaceId)];
    default: return [];
  }
}
