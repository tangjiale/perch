(async () => {
  if (location.pathname !== "/tests/requirements.html") throw Error("仅限需求池隔离页面");
  const wait = (ms = 110) => new Promise(resolve => setTimeout(resolve, ms));
  const check = (condition, message) => { if (!condition) throw Error(message); };
  const get = selector => document.querySelector(selector);
  async function click(target) {
    const el = typeof target === "string"
      ? [...document.querySelectorAll("button")].find(b => b.textContent.trim() === target)
      : target;
    check(el && !el.disabled, "操作不可用：" + target);
    el.click();
    await wait();
  }
  const fill = (selector, value) => {
    const el = get(selector);
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(el, value);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  };
  const files = async (selector, list) => {
    const data = new DataTransfer();
    list.forEach(file => data.items.add(file));
    const input = get(selector);
    input.files = data.files;
    input.dispatchEvent(new Event("change", { bubbles: true }));
    await wait(220);
  };
  const filter = (label) => [...document.querySelectorAll('[aria-label="转换状态"] button')]
    .find(button => button.textContent.trim().startsWith(label));
  check(filter("待转换").getAttribute("aria-pressed") === "true", "默认只看待转换");
  await click("新建需求");
  fill("dialog input[required]", "不排期需求");
  await wait();
  await click("保存需求");
  check(!window.items[0].projectId && !window.items[0].estimatedStart, "可不填写项目和时间");
  await click("新建需求");
  fill("dialog input[required]", "整理导出规则");
  fill("dialog input[type=datetime-local]", "2027-01-12T09:30");
  await wait();
  const combo = get('[aria-label="关联项目"]');
  combo.click();
  await wait();
  const option = [...document.querySelectorAll('[role=option]')].find(el => el.textContent.includes("测试项目"));
  check(option, "可选择项目");
  option.click();
  await wait();
  const editor = get(".tiptap");
  editor.focus();
  document.execCommand("insertHTML", false, "<p><strong>验收</strong>规则</p>");
  await wait();
  const png = Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/aZkAAAAASUVORK5CYII="), c => c.charCodeAt(0));
  await files("input[accept^='image/']", [new File([png], "截图.png", { type: "image/png" })]);
  await files("input[multiple]", [new File(["data"], "说明.txt"), new File(["file"], "示例.csv")]);
  check(get(".tiptap img") && document.querySelectorAll(".requirement-file").length === 2, "插图和多附件");
  await click("保存需求");
  const item = window.items[0];
  check(item.description.includes("<strong>验收</strong>") && item.description.includes("data:image/png") && item.attachments.length === 2, "保留富文本及附件");
  check(item.projectId === "p" && item.estimatedStart === "2027-01-12T09:30", "保存计划信息");
  await click(get(".requirement-detail"));
  check(get("dialog .tiptap img") && get(".tiptap").contentEditable === "false", "详情只读预览图片");
  await click(get('[aria-label="另存 说明.txt"]'));
  check(window.downloaded.dataUrl.endsWith("ZGF0YQ=="), "导出原始字节");
  await click("编辑需求");
  await click("保存需求");
  check(window.items[0].description === item.description && window.items[0].attachments.length === 2, "未编辑时保留原文和附件");
  await click("转为任务");
  check(get("dialog h2").textContent === "新建任务" && get("dialog input[required]").value === item.title, "预填任务标题");
  check(get("dialog input[type=datetime-local]").value === item.estimatedStart, "预填开始时间");
  check(get("dialog .tiptap img") && get("dialog .requirement-file"), "转任务带入图片附件");
  await click("取消");
  check(!window.items[0].taskId && !window.tasks.length, "取消不产生任务");
  await click("转为任务");
  window.failTask = true;
  await click("保存");
  check(get("dialog [role=alert]") && !window.tasks.length && !window.items[0].taskId, "失败时不转换");
  window.failTask = false;
  await click("保存");
  const task = window.tasks[0];
  check(task.requirementOrigin.revision === 2 && task.attachments.length === 2 && task.notes === item.description && task.projectId === "p", "成功转换");
  check(!get(".requirement-actions").textContent.includes("查看任务"), "转换后离开待转换列表");
  await click(filter("已转换"));
  check(get(".requirement-actions").textContent.includes("查看任务"), "成功后关联任务");
  const {prepareRemoteRequirement} = await import("/src/lib/requirement-task.ts");
  const remote = prepareRemoteRequirement(task);
  check(!remote.notes.includes("data:image") && remote.attachments.length === 3 && remote.notes.includes("验收"), "禅道转换不发本地文件");
  await click(get(".requirement-actions button[title=删除需求]"));
  await click("确认删除");
  check(window.tasks.length === 1 && window.items.length === 1, "删除原需求保留任务");
  await click(filter("待转换"));
  await click("转为任务");
  check(!get("dialog input[type=datetime-local]").value, "无预估日期的本地需求不自动排期");
  await click("保存");
  check(window.tasks.length === 2 && !window.tasks[1].schedule && !window.tasks[1].projectId, "无项目无排期成功转换");
  return "需求池图文、文件及转任务测试通过";
})()
