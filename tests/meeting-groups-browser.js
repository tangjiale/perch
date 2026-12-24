// 在全新 tests/meetings.html 中执行，使用隔离的工作空间模拟数据。
(async () => {
  const tick = () => new Promise(resolve => setTimeout(resolve, 100));
  const click = async el => { el.click(); await tick(); };
  const button = text => [...document.querySelectorAll("button")].find(el => el.textContent.trim() === text);
  const first = selector => document.querySelector(selector);
  const check = (ok, reason) => { if (!ok) throw Error(reason); };
  const fill = async (input, value) => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await tick();
  };
  for (const name of ["产品", "研发"]) {
    await click(button("新建分组"));
    await fill(first('[aria-label="分组名称"]'), name);
    await click(button("保存分组"));
  }
  const move = async target => {
    await click(first('[title="移动到分组"]'));
    await click(first('[aria-label="目标分组"]'));
    await click([...document.querySelectorAll('[role="option"]')].find(el => el.textContent.includes(target)));
    await click(button("确认移动"));
  };
  await move("产品");
  check(first(".meeting-group .meeting-list-item"), "未移入分组");
  await click(first(".meeting-group-toggle"));
  check(!first(".meeting-list-item"), "折叠失败");
  const search = first('[aria-label="搜索会议"]');
  await fill(search,"产品迭代");
  check(first(".meeting-list-item"), "折叠分组无法搜索");
  await fill(search,"");
  check(!first(".meeting-list-item"), "清空搜索未恢复折叠");
  await click(first(".meeting-group-toggle"));
  await move("未分组");
  check(first(".meeting-list > .meeting-entry"), "移回未分组失败");
  await click(button("新建"));
  const rows = [...document.querySelectorAll(".meeting-list > .meeting-entry strong")];
  check(rows.length === 2 && rows[0].textContent === "未命名会议", "未分组排序失败");
  check(first(".meeting-list").firstElementChild.matches(".meeting-group"), "分组未置顶");
  return [...document.querySelectorAll("[aria-label^='拖动排序']")].map(el => el.getBoundingClientRect().toJSON());
})()
