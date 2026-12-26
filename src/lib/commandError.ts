import type { CommandError } from "./contract";

export function commandMessage(error: unknown): string {
  if (!error || typeof error !== "object" || !("code" in error) || !("message" in error)) {
    return String(error);
  }
  const { code, message } = error as CommandError;
  switch (code) {
    case "conflict": return "磁盘文件已变化。请先复制当前草稿，再重新加载并核对修改。";
    case "credential_unavailable": return "无法读取私有变量，请检查凭证库访问权限。";
    default: return String(message);
  }
}
