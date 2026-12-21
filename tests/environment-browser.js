(async () => {
  if (location.pathname !== "/tests/tools.html" || !window.__calls) throw Error("仅限模拟工具页");
  const check = (ok, msg) => { if (!ok) throw Error(msg); };
  const wait = () => new Promise(resolve => setTimeout(resolve, 80));
  const click = async text => {
    const target = [...document.querySelectorAll("button")].find(b =>
      b.title === text || b.getAttribute("aria-label") === text || b.textContent.startsWith(text));
    check(target && !target.disabled, text);
    target.click();
    await wait();
  };
  const rows = () => [...document.querySelectorAll(".env-row")].map(el => el.textContent).join();
  const lastRead = () => window.__calls.filter(c => c.name === "environment_reveal").at(-1)?.args.names;
  await click("隐藏变量 SYSTEM_VAR");
  check(!rows().includes("SYSTEM_VAR"), "隐藏整行");
  await click("显示全部变量值");
  check(lastRead().join() === "MY_VAR,EMPTY" && rows().includes("test-value-MY_VAR") && rows().includes("（空值）"), "只请求可见值");
  await click("隐藏全部变量值");
  check(!rows().includes("test-value"), "遮住值");
  await click("返回工具列表");
  await click("环境变量");
  check(!rows().includes("SYSTEM_VAR"), "重新进入后仍隐藏");
  await click("显示隐藏项");
  check(rows().includes("SYSTEM_VAR") && !rows().includes("test-value"), "恢复显示时遮住值");
  await click("收起隐藏项");
  check(!rows().includes("SYSTEM_VAR"), "收起隐藏项");
  await click("显示隐藏项");
  await click("取消隐藏 SYSTEM_VAR");
  await click("显示全部变量值");
  check(lastRead().length === 3 && rows().includes("test-value-SYSTEM_VAR"), "取消隐藏");
  await click("刷新");
  check(!rows().includes("test-value") && rows().includes("SYSTEM_VAR"), "刷新后遮住全部值");
  await click("立即生效");
  check(document.querySelector(".env-command [role=status]")?.textContent.includes("已在系统终端"), "加载成功提示");
  check(JSON.stringify(window.__calls.at(-1)) === JSON.stringify({name:"environment_apply",args:{revision:"fixture"}}), "仅传递配置版本");
  window.__applyError = "终端正在运行任务，未发送命令。";
  await click("立即生效");
  check(document.querySelector(".env-command [role=alert]")?.textContent === window.__applyError, "未发送时提示原因");
  window.__applyError = "";
  return "通过";
})()
