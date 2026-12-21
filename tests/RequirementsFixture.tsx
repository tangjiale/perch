import React, { useState } from "react";
import { createRoot } from "react-dom/client";
import { MemoryRouter } from "react-router-dom";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import RequirementPool from "../src/features/RequirementPool";
import type { Task } from "../src/lib/types";
import { emptySnapshot } from "../src/lib/api";
import "../src/styles.css";
import "../src/glass.css";
import "../src/theme.css";
import "../src/liquid-motion.css";

const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
function Fixture() {
  const [tasks, setTasks] = useState<Task[]>([]);
  return <RequirementPool workspaceId="fixture" search=""
    data={{ ...emptySnapshot, tasks, projects: [
      { id: "p", name: "测试项目", owner: "", source: "local", status: "doing", description: "" },
      { id: "z", name: "远程项目", owner: "", source: "zentao", status: "doing", description: "" },
    ] }}
    refresh={async () => setTasks([...(window as unknown as { tasks: Task[] }).tasks])}
    notify={() => {}} />;
}
createRoot(document.getElementById("root")!).render(
  <MemoryRouter><QueryClientProvider client={client}><Fixture /></QueryClientProvider></MemoryRouter>
);
