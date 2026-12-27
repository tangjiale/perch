import { listen, type EventCallback } from "@tauri-apps/api/event";

// 每个事件独立注册。只重试订阅，不重放事件或业务操作。
export function subscribeNative<T>(name: string, handler: EventCallback<T>) {
  let stopped = false;
  let dispose: (() => void) | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  async function register(attempt: number) {
    try {
      const off = await listen<T>(name, event => {
        if (!stopped) handler(event);
      });
      if (stopped) off();
      else dispose = off;
    } catch {
      if (stopped) return;
      if (attempt < 2) {
        timer = setTimeout(() => void register(attempt + 1), 500 * (attempt + 1));
      } else {
        console.warn("原生事件订阅失败", name);
      }
    }
  }
  void register(0);
  return () => {
    stopped = true;
    clearTimeout(timer);
    dispose?.();
  };
}
