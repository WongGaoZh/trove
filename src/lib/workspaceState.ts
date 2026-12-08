export interface WorkspacePathEntry {
  path: string;
}

export function normalizeWorkspacePath(path: string): string {
  const normalized = path.replace(/\\/g, "/").replace(/\/+$/, "");
  return normalized || "/";
}

export function upsertRecentWorkspace<T extends WorkspacePathEntry>(
  entries: T[],
  entry: T,
): T[] {
  const path = normalizeWorkspacePath(entry.path);
  return [
    { ...entry, path },
    ...entries.filter(
      (candidate) => normalizeWorkspacePath(candidate.path) !== path,
    ),
  ];
}

export function removeRecentWorkspace<T extends WorkspacePathEntry>(
  entries: T[],
  path: string,
): T[] {
  const target = normalizeWorkspacePath(path);
  return entries.filter(
    (candidate) => normalizeWorkspacePath(candidate.path) !== target,
  );
}

export function workspaceDisplayName(path: string): string {
  const normalized = normalizeWorkspacePath(path);
  return normalized.split("/").filter(Boolean).pop() || "My Workspace";
}
