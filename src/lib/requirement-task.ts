import { createSchedule } from "./schedule";
import type { Requirement, Task } from "./types";

export function requirementTask(item: Requirement, timezone: string): Task {
  if (item.convertedAt != null || item.taskId) throw Error("该需求已经转为任务。");
  return {
    // 重新打开窗口仍使用相同 UUID，沿用禅道创建执行的提交保护。
    id: item.id,
    title: item.title,
    notes: item.description,
    status: "todo",
    priority: item.priority,
    projectId: item.projectId || undefined,
    schedule: createSchedule(item.estimatedStart ?? "", "", timezone, false),
    source: "local",
    sortOrder: Date.now(),
    attachments: item.attachments?.length ? item.attachments : undefined,
  };
}

// 禅道新执行尚无可上传图片的执行 ID。只发文字和占位说明，图片作为本地任务附件保留。
export function prepareRemoteRequirement(task: Task): Task {
  const template = document.createElement("template");
  template.innerHTML = task.notes;
  const files = [...(task.attachments ?? [])];
  template.content.querySelectorAll("img").forEach((image, index) => {
    const src = image.getAttribute("src") ?? "";
    const match = /^data:image\/(png|jpeg|webp|gif);base64,/i.exec(src);
    if (!match) throw Error("需求中存在无法识别的图片，请移除后重试。");
    const name = `需求图片-${index + 1}.${match[1]}`;
    files.push({ name, dataUrl: "data:application/octet-stream;base64," + src.slice(match[0].length) });
    image.replaceWith(`[${name}，保存在栖点本地]`);
  });
  return { ...task, notes: template.innerHTML, attachments: files };
}
