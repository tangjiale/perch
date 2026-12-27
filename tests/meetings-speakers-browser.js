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
  const dialog = () => document.querySelector("dialog[open]");
  const action = (label) => button(label, dialog());
  const nameInput = () => dialog()?.querySelector('input:not([type="checkbox"])');
  const fill = (input, text) => {
    const type = input instanceof HTMLTextAreaElement ? HTMLTextAreaElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(type.prototype, "value").set.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  };
  const marks = () => window.__calls.filter((call) => call.name === "meeting_mark_speaker");
  const row = (text) => [...document.querySelectorAll(".meeting-segment")].find((item) => item.querySelector("textarea").value.includes(text));
  const speaker = (text) => row(text)?.querySelector(".meeting-segment-speaker");
  const chooseSpeaker = async (trigger, label) => {
    trigger.click();
    const option = () => {
      const menu = document.getElementById(trigger.getAttribute("aria-controls"));
      return [...(menu?.querySelectorAll('[role="option"]') ?? [])].find(el => el.textContent.trim() === label);
    };
    await until(option, "打开参会人下拉名单：" + label);
    if (dialog()) throw new Error("选择参会人时不应弹窗");
    option().click();
  };
  const native = window.__TAURI_INTERNALS__;
  const original = native.invoke;
  const profiles = [{ id: "profile-1", name: "已登记的晓林", revision: 1 }];
  let conflict = false;
  let delayMark = false;
  let releaseMark;
  let blockedPush;
  let releaseDiarize;
  native.invoke = async (name, args) => {
    if (name === "meeting_realtime_push" && blockedPush) await blockedPush;
    if (name === "meeting_diarize" && args.syncNames) {
      const m = window.__meetings.find(meeting => meeting.id === args.id);
      if (args.revision !== m.revision) throw "版本不匹配";
      const match = m.segments.find(s => s.speaker === "local-speaker:1");
      if (match) {
        match.speaker = m.segments[0].speaker;
        m.revision++;
      }
      return structuredClone({ meeting: m, assigned: match ? 1 : 0 });
    }
    if (name === "meeting_diarize") await new Promise((resolve) => { releaseDiarize = resolve; });
    switch (name) {
      case "meeting_speaker_profiles":
        return structuredClone(profiles);
      case "meeting_speaker_profile_rename": {
        const profile = profiles.find((item) => item.id === args.profileId && item.revision === args.revision);
        if (!profile) throw "说话人档案已变化";
        profile.name = args.name;
        profile.revision++;
        return structuredClone(profile);
      }
      case "meeting_speaker_profile_delete": {
        const index = profiles.findIndex((item) => item.id === args.profileId && item.revision === args.revision);
        if (index === -1) throw "说话人档案已变化";
        profiles.splice(index, 1);
        return;
      }
      case "meeting_mark_speaker": {
        window.__calls.push({ name, args: structuredClone(args) });
        const { request } = args;
        const meeting = window.__meetings.find((item) => item.id === args.id);
        const session = window.__realtimeSessions.get(request.sessionId);
        const label = request.name ?? profiles.find((item) => item.id === request.profileId).name;
        const segment = (session?.lines ?? meeting.segments).find((item) => item.id === request.segmentId);
        if (!segment) throw "片段已变化";
        if (session) {
          if (segment.startMs !== request.startMs
            && Math.min(segment.endMs, request.endMs) <= Math.max(segment.startMs, request.startMs)) throw "片段已变化";
          segment.speaker ??= `manual:${request.segmentId}`;
          session.speakerNames = { ...session.speakerNames, [segment.speaker]: label };
          session.onEvent.onmessage({ type: "delta", meetingId: args.id, workspaceId: args.workspaceId,
            sessionId: request.sessionId, lines: structuredClone(session.lines), speakerNames: session.speakerNames });
        } else {
          if (segment.startMs !== request.startMs || segment.endMs !== request.endMs) throw "片段已变化";
          if (conflict) {
            conflict = false;
            meeting.revision++;
          }
          if (meeting.revision !== request.revision) throw "会议已被修改，请刷新后重试";
          segment.speaker ??= `manual:${request.segmentId}`;
          meeting.speakerNames[segment.speaker] = label;
          meeting.revision++;
        }
        const saved = structuredClone(meeting);
        if (delayMark) await new Promise((resolve) => { releaseMark = resolve; });
        if (request.remember && request.sampleRange?.startMs === 14000) {
          profiles.push({ id: "new", name: label, revision: 1 });
          return { meeting: saved, remembered: true };
        }
        return { meeting: saved, warning: request.remember ? "已标记本次发言。未记住声纹，音频不足。" : undefined };
      }
      case "meeting_realtime_stop": {
        const session = window.__realtimeSessions.get(args.sessionId);
        const result = await original(name, args);
        const meeting = window.__meetings.find((item) => item.id === args.id);
        Object.assign(meeting.speakerNames, session?.speakerNames);
        return { ...result, speakerNames: structuredClone(meeting.speakerNames) };
      }
      default:
        return original(name, args);
    }
  };

  await until(() => speaker("本周先完成"), "已有转录");
  const roster = () => document.querySelector(".meeting-roster");
  const names = () => [...roster().querySelectorAll("input")];
  assert(names().length === 2 && roster().textContent.includes("说话人 2 人"), "顶部按发言人计数");
  names()[0].click();
  fill(names()[0], "甲方");
  fill(names()[1], "乙方");
  await until(() => button("保存全部修改"), "可批量保存");
  assert(!dialog() && speaker("本周先完成").textContent.includes("甲方") && speaker("下周三").textContent.includes("乙方"), "原位修改同步两人的发言，无弹窗");
  button("保存全部修改").click();
  await until(() => !button("保存全部修改"), "批量保存结束");
  assert(window.__meetings[0].speakerNames.speaker_0 === "甲方" && window.__meetings[0].speakerNames.speaker_1 === "乙方", "一次保存两人姓名");
  names()[1].focus();
  fill(names()[1], " 甲方 ");
  await until(() => button("保存全部修改"), "同名草稿");
  names()[1].blur();
  await until(() => names().length === 1, "合并同名说话人");
  assert(roster().textContent.includes("说话人 1 人") && roster().textContent.includes("2 段"), "合并人数与段数");
  document.querySelector('[aria-label="筛选说话人"]').click();
  await until(() => [...document.querySelectorAll('[role=option]')].some(el => el.textContent.includes("甲方 · 2 段")), "合并筛选项");
  [...document.querySelectorAll('[role=option]')].find(el => el.textContent.includes("甲方 · 2 段")).click();
  await until(() => !document.querySelector('[role=option]'), "关闭筛选");
  assert(speaker("本周先完成") && speaker("下周三"), "同名筛选覆盖全部编号");
  names()[0].focus();
  fill(names()[0], "合并姓名");
  await until(() => speaker("下周三")?.textContent.includes("合并姓名"), "合并后统一改名");
  button("保存全部修改").click();
  await until(() => !button("保存全部修改"), "保存合并姓名");
  assert(Object.values(window.__meetings[0].speakerNames).every(name => name === "合并姓名"), "合并改名保存至两个原始编号");
  document.querySelector('[aria-label="筛选说话人"]').click();
  await until(() => document.querySelector('[role=option]'), "打开筛选");
  [...document.querySelectorAll('[role=option]')].find(el => el.textContent.includes("全部说话人")).click();
  await until(() => !document.querySelector('[role=option]'), "恢复全部");
  await chooseSpeaker(speaker("本周先完成"), "更多标记选项…");
  await until(() => dialog()?.querySelector("h2")?.textContent === "标记说话人", "标记弹窗");
  assert(!dialog().querySelector('input[type="checkbox"]'), "模型未就绪时隐藏记住声纹");
  action("取消").click();

  window.__speakerModel.state = "ready";
  window.__meetingSpeechPreferences.localSpeakerDiarization = true;
  delete window.__meetings[0].segments[1].speaker;
  document.querySelector(".meeting-speech-link").click();
  await until(() => [...document.querySelectorAll("a")].some((item) => item.textContent === "返回会议"), "语音设置页");
  [...document.querySelectorAll("a")].find((item) => item.textContent === "返回会议").click();
  await until(() => !button("继续录音")?.disabled && !!speaker("本周先完成"), "重新读取已安装模型");

  await until(() => button("识别说话人") && !button("识别说话人").disabled, "可以开始识别");
  button("识别说话人").click();
  await until(() => releaseDiarize && document.body.textContent.includes("正在后台识别说话人"), "后台识别提示");
  const progress = document.querySelector(".meeting-retranscribe-bar .feedback-progress");
  const root = document.documentElement;
  const initialTheme = root.dataset.theme;
  for (const theme of ["light", "dark"]) {
    root.dataset.theme = theme;
    const style = getComputedStyle(progress);
    assert(progress.querySelector("svg") && style.color === (theme === "light" ? "rgb(8, 78, 153)" : "rgb(166, 213, 255)")
      && style.backgroundColor !== "rgba(0, 0, 0, 0)", theme + " 主题后台进度有独立颜色、底色和图标");
    progress.style.maxWidth = "215px";
    assert(progress.scrollWidth <= progress.clientWidth && progress.clientHeight > 42, "窄屏进度自动换行");
    progress.style.removeProperty("max-width");
  }
  if (initialTheme) root.dataset.theme = initialTheme;
  else delete root.dataset.theme;
  assert(!button("继续录音").disabled && !speaker("本周先完成").disabled, "后台识别不锁住录音和发言标记");
  fill(document.querySelector('[aria-label="会议名称"]'), "未保存标题");
  await until(() => !button("保存修改").disabled, "允许校对");
  releaseDiarize();
  await until(() => document.body.textContent.includes("所有转录片段均已标记"), "识别结果返回");
  assert(document.querySelector('[aria-label="会议名称"]').value === "未保存标题", "后台识别保留编辑中的标题");
  fill(row("本周先完成").querySelector("textarea"), "未保存校对内容");
  await until(() => speaker("未保存校对内容"), "转录草稿");
  await chooseSpeaker(speaker("未保存校对内容"), "更多标记选项…");
  await until(() => !!nameInput(), "保存段标记弹窗");
  fill(nameInput(), "历史段姓名");
  conflict = true;
  action("保存标记").click();
  await until(() => dialog()?.textContent.includes("已读取最新会议"), "版本冲突并回读");
  assert(nameInput().value === "历史段姓名" && marks().length === 1, "版本冲突保留姓名且不自动重放");
  action("保存标记").click();
  await until(() => !dialog() && speaker("未保存校对内容")?.textContent.includes("历史段姓名"), "最新 revision 标记成功");
  await until(() => speaker("下周三")?.textContent.includes("历史段姓名"), "同步本场姓名");
  assert(marks()[1].args.request.remember === false, "不登记声纹也能同步本场其他匹配片段");
  assert(marks()[1].args.request.revision > marks()[0].args.request.revision
    && document.querySelector('[aria-label="会议名称"]').value === "未保存标题"
    && !button("保存修改").disabled, "专用标记保留未保存标题与转录草稿");
  button("保存修改").click();
  await until(() => !button("继续录音").disabled, "保存草稿后可继续录音");

  button("继续录音").click();
  await until(() => !!button("结束录音") && window.__micActive, "正在录音");
  const sessionId = window.__lastRealtimeSession;
  const session = window.__realtimeSessions.get(sessionId);
  const emit = (event) => session.onEvent.onmessage({ type: "delta", sessionId, workspaceId: session.workspaceId, meetingId: session.id, ...event });
  emit({ text: "只有文字的临时预览" });
  await until(() => row("只有文字的临时预览"), "无段 ID 的临时预览");
  assert(!speaker("只有文字的临时预览"), "无真实片段时显示文字，不提供标记按钮");
  const line = { id: `realtime:${sessionId}:0`, startMs: session.startMs, endMs: session.startMs + 100, text: "实时转写片段" };
  window.__emitRealtime([line]);
  await until(() => speaker("实时转写片段"), "实时段标记按钮");
  const savedButton = speaker("未保存校对内容");
  assert(savedButton && !savedButton.disabled, "录音中已落库段依然能标记");
  await chooseSpeaker(savedButton, "更多标记选项…");
  await until(() => dialog() && nameInput(), "录音中已落库段弹窗");
  fill(nameInput(), "录音中改历史段");
  delayMark = true;
  action("保存标记").click();
  await until(() => !!releaseMark, "保存段的标记响应暂缓");
  assert(window.__micActive && marks().at(-1).args.request.revision !== undefined, "录音中向已落库段提交 revision，麦克风继续采集");
  window.__emitAudio(0.2);
  await until(() => window.__calls.some((call) => call.name === "meeting_realtime_push"), "标记期间保存了新的音频");
  delayMark = false;
  releaseMark();
  releaseMark = undefined;
  await until(() => !dialog(), "旧版本标记响应结束");
  const latestRevision = window.__meetings[0].revision;
  await chooseSpeaker(speaker("未保存校对内容"), "更多标记选项…");
  await until(() => !!nameInput(), "重新打开已落库段");
  fill(nameInput(), "用最新版本标记");
  action("保存标记").click();
  await until(() => !dialog(), "用最新 revision 提交已落库段");
  assert(marks().at(-1).args.request.revision === latestRevision, "分片保存的新版本未被延迟的标记响应覆盖");

  await chooseSpeaker(speaker("实时转写片段"), "更多标记选项…");
  await until(() => !!dialog()?.querySelector('[aria-label="选择已保存说话人或手填名字"]'), "读取已保存说话人");
  const latestRange = { ...session.lines[0] };
  window.__emitRealtime([{ ...latestRange, startMs: latestRange.endMs, endMs: latestRange.endMs + 100, text: "替换为相邻发言" }]);
  await until(() => dialog()?.textContent.includes("转录片段已变化"), "识别复用 ID 的相邻发言");
  assert(action("保存标记").disabled, "同 ID 指向相邻段时提示重新选择并禁止提交");
  action("取消").click();
  window.__emitRealtime([latestRange]);
  await until(() => speaker("实时转写片段"), "重新选择原实时段");
  await chooseSpeaker(speaker("实时转写片段"), "更多标记选项…");
  await until(() => !!dialog()?.querySelector('[aria-label="选择已保存说话人或手填名字"]'), "重新加载说话人选项");
  window.__emitRealtime([{ ...latestRange, startMs: latestRange.startMs + 5 }]);
  await until(() => !!speaker("实时转写片段"), "更新为明显重叠的时间范围");
  dialog().querySelector('[aria-label="选择已保存说话人或手填名字"]').click();
  await until(() => !![...document.querySelectorAll('[role="option"]')].find((item) => item.textContent.includes(profiles[0].name)), "GlassSelect 说话人选项");
  [...document.querySelectorAll('[role="option"]')].find((item) => item.textContent.includes(profiles[0].name)).click();
  await until(() => !nameInput() && action("保存标记") && !action("保存标记").disabled, "选择档案后隐藏姓名输入");
  action("保存标记").click();
  await until(() => !dialog() && speaker("实时转写片段")?.textContent.includes(profiles[0].name), "delta 展示档案姓名");
  assert(marks().at(-1).args.request.profileId === "profile-1"
    && marks().at(-1).args.request.sessionId === sessionId
    && marks().at(-1).args.request.startMs === latestRange.startMs
    && marks().at(-1).args.request.endMs === latestRange.endMs
    && marks().at(-1).args.request.revision === undefined, "实时段按 sessionId 选择已保存说话人");

  await chooseSpeaker(speaker("实时转写片段"), "更多标记选项…");
  await until(() => !!dialog()?.querySelector('input[type="checkbox"]'), "声纹模型就绪");
  fill(nameInput(), "已确认的实时姓名");
  dialog().querySelector('input[type="checkbox"]').click();
  delayMark = true;
  action("保存标记").click();
  await until(() => !!releaseMark, "实时标记已发出");
  const before = window.__audioChunks.size;
  const recognized = session.chunks;
  let resumePush;
  blockedPush = new Promise((resolve) => { resumePush = resolve; });
  window.__emitAudio(4);
  await until(() => window.__audioChunks.size === before + 25, "识别等待期间持续落盘");
  assert(window.__micActive && session.chunks === recognized, "登记声纹和实时识别同时等待时，麦克风仍在录音");
  blockedPush = undefined;
  resumePush();
  await until(() => session.chunks === recognized + 25, "识别恢复后按顺序追上已保存的音频");
  window.__disconnectMicrophone();
  await until(() => !window.__micActive, "关闭模拟麦克风");
  assert(!window.__calls.some((call) => call.name === "meeting_realtime_stop"), "收尾等待已发出的实时标记");
  delayMark = false;
  releaseMark();
  await until(() => !dialog() && !button("继续录音")?.disabled
    && window.__meetings[0].segments.some((segment) => segment.id === line.id
      && window.__meetings[0].speakerNames[segment.speaker] === "已确认的实时姓名"), "录音结束后实时标记落库");
  assert(marks().at(-1).args.request.remember && document.body.textContent.includes("音频不足")
    && speaker("实时转写片段").textContent.includes("已确认的实时姓名"), "声纹失败提示可重试，实时姓名保留在落库转录");
  await chooseSpeaker(speaker("实时转写片段"), "更多标记选项…");
  await until(() => nameInput()?.value === "已确认的实时姓名", "落库后可再次标记");
  fill(nameInput(), "暂停后更改姓名");
  action("保存标记").click();
  await until(() => !dialog() && speaker("实时转写片段").textContent.includes("暂停后更改姓名"), "停止录音后更改段姓名");
  assert(marks().at(-1).args.request.revision !== undefined && !marks().at(-1).args.request.sessionId, "录音结束后改用最新落库 revision");

  button("继续录音").click();
  await until(() => !!button("结束录音") && window.__micActive, "再次继续录音");
  const nextId = window.__lastRealtimeSession;
  const nextSession = window.__realtimeSessions.get(nextId);
  const nextLine = { id: `realtime:${nextId}:0`, startMs: nextSession.startMs, endMs: nextSession.startMs + 100, text: "收尾时有变化" };
  window.__emitRealtime([nextLine]);
  await until(() => speaker(nextLine.text), "展开收尾期间的实时段");
  await chooseSpeaker(speaker(nextLine.text), "更多标记选项…");
  await until(() => !!nameInput(), "收尾期间的标记弹窗");
  fill(nameInput(), "需复核的姓名");
  window.__emitRealtime([{ ...nextLine, endMs: nextLine.endMs + 20 }]);
  window.__disconnectMicrophone();
  await until(() => !window.__micActive && dialog()?.textContent.includes("转录片段已变化"), "已落库范围变化");
  assert(action("保存标记").disabled && nameInput().value === "需复核的姓名", "收尾改变段范围时保留输入并提示重新选择");
  action("取消").click();

  button("说话人管理").click();
  await until(() => !!action("改名"), "说话人列表");
  action("改名").click();
  await until(() => !!nameInput(), "档案改名表单");
  fill(nameInput(), "改名后的晓林");
  await until(() => action("保存姓名") && !action("保存姓名").disabled, "档案姓名可保存");
  action("保存姓名").click();
  await until(() => !!action("移除") && dialog().textContent.includes("改名后的晓林"), "档案改名");
  action("移除").click();
  await until(() => !!action("确认移除"), "确认移除档案");
  assert(profiles.length === 1, "发出确认前保留档案");
  action("确认移除").click();
  await until(() => dialog().textContent.includes("暂无已保存说话人"), "档案已移除");
  assert(profiles.length === 0, "档案改名后用最新档案 revision 确认移除");
  dialog().querySelector('[aria-label="关闭"]')?.click();
  if (dialog()) dialog().dispatchEvent(new Event("cancel", { cancelable: true }));
  await until(() => !dialog(), "关闭管理");
  await chooseSpeaker(speaker("未保存校对内容"), "更多标记选项…");
  await until(() => !!nameInput(), "登记声纹");
  fill(nameInput(), "选段登记测试");
  dialog().querySelector('input[type="checkbox"]').click();
  action("保存标记").click();
  await until(() => !dialog() && button("重新选段登记"), "声纹未登记可重试");
  button("重新选段登记").click();
  await until(() => dialog()?.querySelector('input[type="range"]'), "重试自动开启选段");
  assert(nameInput().value === "选段登记测试" && profiles.length === 0, "失败不虚构档案，重试保留姓名");
  fill(dialog().querySelector('input[type="range"]'), "14000");
  await until(() => action("试听选段（9.0 秒）"), "更改声纹选段");
  action("试听选段（9.0 秒）").click();
  await until(() => dialog()?.querySelector("audio"), "加载试听");
  action("保存标记").click();
  await until(() => !dialog() && !button("重新选段登记"), "登记完成");
  const req = marks().at(-1).args.request;
  assert(req.startMs === 12000 && req.sampleRange.startMs === 14000 && req.sampleRange.endMs === 23000,
    "试听选区与整段标注范围独立");
  delayMark = true;
  releaseMark = undefined;
  await chooseSpeaker(speaker("未保存校对内容"), "陈舟");
  await until(() => !!releaseMark, "快捷标记等待响应");
  assert(button("标记重点").disabled && button("继续录音").disabled &&
    document.querySelector('[aria-label="会议名称"]').disabled, "快捷标记期间保护会议编辑与其他写入");
  assert(document.querySelector(".meeting-list-item")?.disabled, "快捷标记期间暂时禁止切换会议");
  delayMark = false;
  releaseMark();
  await until(() => speaker("未保存校对内容").textContent.includes("陈舟"), "直接切换参会人");
  assert(!dialog() && marks().at(-1).args.request.name === "陈舟" && !marks().at(-1).args.request.remember,
    "选择参会人直接保存，无弹窗且不登记声纹");
  button("说话人管理").click();
  await until(() => dialog()?.textContent.includes("选段登记测试"), "管理中显示新声纹");
  return { passed: true, checks };
})();
