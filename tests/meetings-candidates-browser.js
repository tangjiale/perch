// 在全新 /tests/meetings.html 页面通过 agent-browser eval --stdin 执行。
(async () => {
  const checks = [];
  const assert = (value, message) => {
    if (!value) throw new Error(message);
    checks.push(message);
  };
  const until = async (predicate, message) => {
    for (let i = 0; i < 150; i++) {
      if (predicate()) return;
      await new Promise((resolve) => setTimeout(resolve, 30));
    }
    throw new Error(`等待超时：${message}`);
  };
  const button = (label, root = document) => [...(root?.querySelectorAll("button") ?? [])].find((item) => item.textContent.trim() === label);
  await until(() => button("继续录音"), "加载会议");
  const segments = window.__meetings[0].segments;
  segments.push(
    { id: "candidate", startMs: 60000, endMs: 61000, text: "候选", speakerCandidate: "speaker_0" },
    { id: "unknown", startMs: 61000, endMs: 62000, text: "未知" },
  );
  document.querySelector(".meeting-speech-link").click();
  await until(() => [...document.querySelectorAll("a")].some((item) => item.textContent === "返回会议"), "语音设置页");
  [...document.querySelectorAll("a")].find((item) => item.textContent === "返回会议").click();
  await until(() => button("待确认 1 段"), "加载候选");
  assert(button("未知说话人") && button("林晓（待确认）"), "未知和候选分开展示");
  assert(document.body.textContent.includes("说话人 2 人"), "候选和未知不增加人数");
  button("待确认 1 段").click();
  await until(() => document.querySelectorAll(".meeting-segment").length === 1, "筛选候选");
  button("确认本段").click();
  await until(() => document.querySelectorAll(".meeting-segment").length === 4, "确认后恢复全部");
  const saved = window.__meetings[0].segments.find(s => s.id === "candidate");
  assert(saved.speaker === "speaker_0" && !saved.speakerCandidate, "确认本段保存正确编号");
  return checks;
})();
