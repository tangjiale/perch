import type { QueryClient } from "@tanstack/react-query";
import type { StorageInfo } from "./types";

export function workspaceKey(info: StorageInfo) {
  return JSON.stringify([info.workspaceId, info.dataRoot, info.generationId]);
}

export async function switchWorkspace(client: QueryClient, next: StorageInfo) {
  // 切换已在原生端提交，阻止旧查询晚到后覆盖新身份和快照。
  await client.cancelQueries();
  client.setQueryData(["storage"], next);
  client.removeQueries({ type: "inactive", predicate: q => q.queryKey[0] !== "storage" });
  await client.resetQueries({ predicate: q => q.queryKey[0] !== "storage" });
}
