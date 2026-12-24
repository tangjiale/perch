import type { Connection, ZentaoBug, ZentaoBugCreateOptions } from "./types";

type ExecutionOption = ZentaoBugCreateOptions["executions"][number];

/**
 * 筛选当前产品下可选的禅道迭代 / 执行。
 * 禅道允许执行不关联具体产品（productIds 为空或缺失），这类执行可用于同项目下任意产品。
 */
export function filterExecutionsForProduct(
  executions: ExecutionOption[] | undefined,
  productId: string,
): ExecutionOption[] {
  if (!productId) return [];
  return (executions ?? []).filter(
    (item) => !item.productIds?.length || item.productIds.includes(productId),
  );
}

/** 切换产品时保留兼容的迭代 / 执行，不兼容则清空。 */
export function resolveExecutionAfterProductChange(
  executions: ExecutionOption[] | undefined,
  nextProductId: string,
  currentExecutionId: string,
): string {
  if (!currentExecutionId) return "";
  return filterExecutionsForProduct(executions, nextProductId).some(
    (item) => item.id === currentExecutionId,
  )
    ? currentExecutionId
    : "";
}

/** 判断当前用户是否可以删除指定 BUG（禅道 BUG 仅创建人可删除）。 */
export function canDeleteBug({
  bug,
  connections,
  historyCreatedByAccount,
}: {
  bug: Pick<ZentaoBug, "source" | "revision" | "connectionId" | "openedBy">;
  connections: Pick<Connection, "id" | "enabled" | "syncAccount" | "loginAccount">[];
  historyCreatedByAccount?: string | null;
}): boolean {
  if (bug.source === "local") return bug.revision !== undefined;
  const connection = connections.find((item) => item.id === bug.connectionId);
  if (!connection || connection.enabled === false) return false;
  const currentAccount = (connection.syncAccount || connection.loginAccount || "").trim();
  const creatorAccount = (bug.openedBy || historyCreatedByAccount || "").trim();
  return Boolean(currentAccount && creatorAccount && currentAccount === creatorAccount);
}
