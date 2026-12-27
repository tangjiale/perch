import React, { useState } from "react";
import { createRoot } from "react-dom/client";
import { MemoryRouter } from "react-router-dom";
import Settings from "../src/features/Settings";
import { emptySnapshot } from "../src/lib/api";
import type { StorageInfo } from "../src/lib/types";
import { workspaceKey } from "../src/lib/workspace-switch";
import "../src/styles.css";
import "../src/glass.css";
import "../src/theme.css";

function Fixture() {
  const [info, setInfo] = useState<StorageInfo>({
    dataRoot: "/mock/perch", defaultRoot: "/mock/perch", workspaceId: "fixture-workspace", version: "test",
  });
  return <Settings key={workspaceKey(info)} data={emptySnapshot}
    refresh={async () => { window.dispatchEvent(new Event("fixture-restored")); }}
    info={info} onInfo={async next => { if (next) setInfo(next); }}
    notify={text => { document.documentElement.dataset.notice = text; }} />;
}

createRoot(document.getElementById("root")!).render(
  <MemoryRouter initialEntries={["/settings?tab=storage"]}>
    <main style={{ height: "100vh", overflow: "auto", padding: "28px 36px", maxWidth: 1400, margin: "auto" }}>
      <Fixture />
    </main>
  </MemoryRouter>,
);
