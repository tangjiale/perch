const syncBusyPattern = /正在同步|等待当前同步完成/;

export function isSyncBusyError(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error);
  return syncBusyPattern.test(message);
}

interface RetryOptions {
  delayMs?: number;
  aborted?: () => boolean;
}

/**
 * 禅道同步占用连接时，写操作会立即失败；保持按钮加载状态并等待同步结束后重试。
 * 其他错误与主动取消照常抛出。
 */
export async function retryWhileSyncing<T>(
  operation: () => Promise<T>,
  { delayMs = 1000, aborted }: RetryOptions = {},
): Promise<T> {
  for (;;) {
    try {
      return await operation();
    } catch (error) {
      if (!isSyncBusyError(error) || aborted?.()) throw error;
      await new Promise((resolve) => setTimeout(resolve, delayMs));
      if (aborted?.()) throw error;
    }
  }
}
