import type { ZentaoBugCreateOptions } from "./types";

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
