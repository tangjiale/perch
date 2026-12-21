import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { taskPageKey } from "../lib/task-page";
import { requirementTask } from "../lib/requirement-task";
import type { PageProps, Requirement, Task } from "../lib/types";
import Requirements from "./Requirements";
import { TaskEditor } from "./Work";

export default function RequirementPool(props: PageProps & { workspaceId: string; search: string }) {
  const { workspaceId, data, refresh, notify } = props;
  const client = useQueryClient();
  const [conversion, setConversion] = useState<{ task: Task; revision: number }>();

  function convert(item: Requirement) {
    if (item.projectId && !data.projects.some(p => p.id === item.projectId)) {
      notify("关联项目已失效，请刷新后重新选择项目。");
      return;
    }
    try {
      const task = requirementTask(item, Intl.DateTimeFormat().resolvedOptions().timeZone);
      setConversion({ task, revision: item.revision });
    } catch (error) {
      notify(error instanceof Error ? error.message : "请检查需求的预估开始时间。");
    }
  }

  async function refreshAfterSave() {
    const [result] = await Promise.all([
      refresh(),
      client.invalidateQueries({ queryKey: ["requirements", workspaceId] }, { throwOnError: true }),
      client.invalidateQueries({ queryKey: taskPageKey(workspaceId) }),
    ]);
    return result;
  }

  return <>
    <Requirements {...props} onConvert={convert} />
    {conversion && <TaskEditor task={conversion.task} data={data} notify={notify}
      requirementOrigin={{ id: conversion.task.id, revision: conversion.revision, workspaceId }}
      onClose={() => setConversion(undefined)} refresh={refreshAfterSave} />}
  </>;
}
