export interface SharedWorkspace {
  path: string;
  edit: boolean;
  run: boolean;
}

export interface DiscoveredWorkspace {
  name: string;
  path: string;
  active: boolean;
  available: boolean;
}

export function shareWorkspace(
  shared: Record<string, SharedWorkspace>,
  workspace: Pick<DiscoveredWorkspace, "name" | "path">,
  aliases: string[],
): Record<string, SharedWorkspace> {
  if (Object.values(shared).some((entry) => entry.path === workspace.path)) return shared;
  const base = workspace.name.trim().replace(/[\\/]/g, "-") || "workspace";
  let name = base === "." || base === ".." ? "workspace" : base;
  const stem = name;
  for (let suffix = 2; name in shared || aliases.includes(name); suffix++) {
    name = `${stem}-${suffix}`;
  }
  return { ...shared, [name]: { path: workspace.path, edit: false, run: false } };
}
