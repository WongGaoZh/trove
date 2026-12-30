export type ContextMenuTarget = "collection" | "folder" | "request" | "tab" | "toolbar";

export interface ContextMenuItem {
  id: string;
  label?: string;
  disabled?: boolean;
}
const separator = (id = "separator"): ContextMenuItem => ({ id });

/**
 * Keep menu contents in one place so tree rows, request tabs and the request
 * toolbar expose the same actions. Separators are represented as items to make
 * rendering and testing deterministic.
 */
export function buildContextMenu(target: ContextMenuTarget, windows = false): ContextMenuItem[] {
  const fileManager = windows ? "资源管理器" : "Finder";
  if (target === "folder") {
    return [
      { id: "new-request", label: "新建请求…" },
      { id: "new-folder", label: "新建文件夹…" },
      { id: "run", label: "运行" },
      { id: "copy", label: "复制" },
      { id: "paste", label: "粘贴" },
      { id: "toggle", label: "展开 / 折叠" },
      { id: "folder-settings", label: "文件夹设置" },
      { id: "reveal", label: `在 ${fileManager} 中显示` },
      { id: "open-terminal", label: "在终端中打开" },
      { id: "reload-collection", label: "重新加载集合" },
      separator(),
      { id: "rename", label: "重命名…" },
      { id: "delete", label: "删除…" },
    ];
  }

  if (target === "collection") {
    return [
      { id: "new-request", label: "新建请求…" },
      { id: "new-folder", label: "新建文件夹…" },
      { id: "run", label: "运行" },
      { id: "paste", label: "粘贴" },
      { id: "import-postman", label: "导入 Postman JSON…" },
      { id: "import-postman-native-git-v3", label: "导入 Postman Git v3…" },
      { id: "export-postman", label: "导出为 Postman JSON…" },
      { id: "reveal", label: `在 ${fileManager} 中显示根文件` },
      { id: "open-terminal", label: "在终端中打开" },
      { id: "reload-collection", label: "重新加载集合" },
    ];
  }

  if (target === "tab") {
    return [
      { id: "close-tab", label: "关闭" },
      { id: "close-others", label: "关闭其他" },
      { id: "close-right", label: "关闭右侧" },
      { id: "close-all", label: "关闭全部" },
      { id: "reopen", label: "重新打开已关闭的请求" },
      separator(),
      { id: "copy-path", label: "复制路径" },
    ];
  }

  return [
    { id: "send", label: "发送请求" },
    { id: "reveal", label: `在 ${fileManager} 中显示` },
    { id: "copy-path", label: "复制路径" },
    { id: "copy-curl", label: "复制为 cURL" },
    { id: "copy", label: "复制" },
    { id: "generate-code", label: "生成代码" },
    { id: "open-terminal", label: "在终端中打开" },
    { id: "info", label: "请求信息" },
    { id: "settings", label: "打开 Settings" },
    { id: "reload", label: "重新加载请求" },
    separator(),
    { id: "clone", label: "克隆…" },
    { id: "rename", label: "重命名…" },
    { id: "delete", label: "删除…" },
    separator("separator-2"),
    { id: "close-tab", label: "关闭页签" },
  ];
}

function slashPath(path: string): string {
  return path.replace(/\\/g, "/");
}

function normalizePath(path: string): string | null {
  const normalized = slashPath(path);
  const absolute = normalized.startsWith("/");
  const parts: string[] = [];
  for (const part of normalized.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") {
      if (!parts.length) return null;
      parts.pop();
      continue;
    }
    parts.push(part);
  }
  return `${absolute ? "/" : ""}${parts.join("/")}` || (absolute ? "/" : "");
}

export function pathIsWithin(root: string, candidate: string): boolean {
  const normalizedRoot = normalizePath(root);
  const normalizedCandidate = normalizePath(candidate);
  if (!normalizedRoot || !normalizedCandidate || !normalizedRoot.startsWith("/")) return false;
  if (!normalizedCandidate.startsWith("/")) return false;
  return (
    normalizedCandidate === normalizedRoot ||
    normalizedCandidate.startsWith(`${normalizedRoot.replace(/\/+$/, "")}/`)
  );
}

export function itemAbsolutePath(collectionRoot: string, kind: string, path: string): string {
  const normalizedPath = slashPath(path);
  if ((kind === "request" || kind === "unsupported") && /^(?:\/|[A-Za-z]:\/)/.test(normalizedPath)) return normalizedPath;
  return `${slashPath(collectionRoot).replace(/\/+$/, "")}/${normalizedPath.replace(/^\/+/, "")}`;
}

export function itemParentPath(kind: string, path: string): string {
  const normalized = slashPath(path).replace(/\/+$/, "");
  if (kind === "folder") return normalized.replace(/^\/+/, "");
  const lastSlash = normalized.lastIndexOf("/");
  if (lastSlash < 0) return "";
  return normalized.slice(0, lastSlash).replace(/^\/+/, "");
}

export function parentDirectory(path: string): string {
  const normalized = slashPath(path).replace(/\/+$/, "");
  const slash = normalized.lastIndexOf("/");
  if (slash === 0) return "/";
  if (slash === 2 && /^[A-Za-z]:/.test(normalized)) return normalized.slice(0, 3);
  if (/^\/\/\?\/[A-Za-z]:$/.test(normalized.slice(0, slash))) return normalized.slice(0, slash + 1);
  return slash > 0 ? normalized.slice(0, slash) : normalized;
}

export function toNativeDesktopPath(path: string, windows: boolean): string {
  return windows ? path.replace(/\//g, "\\") : path;
}
