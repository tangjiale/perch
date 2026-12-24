import type { ZentaoAssignee, ZentaoBug, ZentaoBugHistory, ZentaoBugHistoryEntry } from "./types";

export interface BugHistoryMeta {
  bugId: string;
  createdBy?: string;
  createdByAccount?: string;
  assignedBy?: string;
  assignedByAccount?: string;
  hasAssignHistory: boolean;
  hasEntries: boolean;
  entries: ZentaoBugHistoryEntry[];
}

function trimOrUndefined(value?: string | null): string | undefined {
  const trimmed = value?.trim();
  return trimmed ? trimmed : undefined;
}

export function toBugHistoryMeta(bugId: string, details: ZentaoBugHistory): BugHistoryMeta {
  const hasEntries = details.entries.length > 0;
  const hasAssignHistory = details.entries.some(
    (entry) =>
      entry.action.toLowerCase() === "assigned" ||
      entry.changes.some((change) => change.field.toLowerCase() === "assignedto"),
  );
  return {
    bugId,
    createdBy: trimOrUndefined(details.createdBy),
    createdByAccount: trimOrUndefined(details.createdByAccount),
    assignedBy: trimOrUndefined(details.assignedBy),
    assignedByAccount: trimOrUndefined(details.assignedByAccount),
    hasAssignHistory,
    hasEntries,
    entries: details.entries,
  };
}

export function matchAssigneeByNameOrAccount(
  candidate: string | undefined,
  people: ZentaoAssignee[],
): ZentaoAssignee | null {
  const target = trimOrUndefined(candidate);
  if (!target) return null;
  const exactAccount = people.find((person) => person.account.trim() === target);
  if (exactAccount) return exactAccount;
  const byRealname = people.filter((person) => (person.realname || "").trim() === target);
  return byRealname.length === 1 ? byRealname[0] : null;
}

export function resolveDefaultBugAssignee({
  action,
  bug,
  history,
  people,
}: {
  action: string;
  bug: Pick<ZentaoBug, "assignedTo" | "assignedToName" | "lastAssignedTo" | "openedBy" | "openedByName">;
  history: BugHistoryMeta | null;
  people: ZentaoAssignee[];
}): { account: string; name?: string; resolved: boolean } {
  const fallback = bug.assignedTo || bug.lastAssignedTo || "";
  const resolveCreator = () => {
    const account = trimOrUndefined(bug.openedBy) || history?.createdByAccount;
    if (account) {
      return {
        account,
        name: trimOrUndefined(bug.openedByName) || history?.createdBy,
        resolved: true,
      };
    }
    if (history?.createdBy) {
      const matched = matchAssigneeByNameOrAccount(history.createdBy, people);
      if (matched) {
        return {
          account: matched.account,
          name: trimOrUndefined(matched.realname) || history.createdBy,
          resolved: true,
        };
      }
    }
    return null;
  };

  if (action === "resolve") {
    return resolveCreator() ?? { account: fallback, name: bug.assignedToName, resolved: false };
  }

  if (action === "assign") {
    if (history?.assignedByAccount) {
      return {
        account: history.assignedByAccount,
        name: history.assignedBy,
        resolved: true,
      };
    }
    if (history?.assignedBy) {
      const matched = matchAssigneeByNameOrAccount(history.assignedBy, people);
      if (matched) {
        return {
          account: matched.account,
          name: trimOrUndefined(matched.realname) || history.assignedBy,
          resolved: true,
        };
      }
      return { account: fallback, name: bug.assignedToName, resolved: false };
    }
    if (history && history.hasEntries && !history.hasAssignHistory) {
      return resolveCreator() ?? { account: fallback, name: bug.assignedToName, resolved: false };
    }
    return { account: fallback, name: bug.assignedToName, resolved: false };
  }

  return { account: fallback, name: bug.assignedToName, resolved: true };
}
