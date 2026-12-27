import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { expect, it } from "vitest";
import { switchWorkspace, workspaceKey } from "./workspace-switch";

const old = { workspaceId: "A", generationId: "1", dataRoot: "/old", defaultRoot: "/old", version: "test" };
const next = { ...old, generationId: "2", dataRoot: "/new" };

it("同一工作空间还原后重建常驻视图，旧请求无法覆盖新身份", async () => {
  expect(workspaceKey(old)).not.toBe(workspaceKey({ ...old, generationId: "2" }));
  const client = new QueryClient();
  let finish!: (value: typeof old) => void;
  const pending = client.fetchQuery({
    queryKey: ["storage"],
    queryFn: () => new Promise<typeof old>(resolve => { finish = resolve; }),
  }).catch(() => undefined);
  client.setQueryData(["assignment-notifications", "A"], { generation: "1" });
  await switchWorkspace(client, next);
  finish(old);
  await pending;
  expect(client.getQueryData(["storage"])).toEqual(next);
  expect(client.getQueryData(["assignment-notifications", "A"])).toBeUndefined();
  client.clear();
});

it("新快照加载失败时保留已提交的身份，清空旧快照并报告读取错误", async () => {
  const client = new QueryClient();
  client.setQueryData(["workspace"], "旧数据");
  const observer = new QueryObserver(client, {
    queryKey: ["workspace"], retry: false, staleTime: Infinity,
    queryFn: async () => { throw new Error("读取失败"); },
  });
  const unsubscribe = observer.subscribe(() => {});
  await switchWorkspace(client, next);
  expect(client.getQueryData(["storage"])).toEqual(next);
  expect(observer.getCurrentResult().data).toBeUndefined();
  expect(observer.getCurrentResult().error?.message).toBe("读取失败");
  unsubscribe();
  client.clear();
});
