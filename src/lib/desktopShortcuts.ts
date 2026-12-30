export function isWindowsDesktop(userAgent: string): boolean {
  return /Windows/i.test(userAgent);
}

export function defaultShortcut(key: string, windows: boolean): string {
  return windows ? `Ctrl+${key}` : `⌘${key}`;
}

export function shortcutParts(shortcut: string): string[] {
  return shortcut.toLowerCase().replace(/⌘/g, "meta+").replace(/ctrl/g, "control")
    .split("+").map(part => part.trim());
}

export function shortcutMatches(event: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">, shortcut: string): boolean {
  const parts = shortcutParts(shortcut);
  if (parts.includes("alt") !== event.altKey || parts.includes("meta") !== event.metaKey ||
      parts.includes("control") !== event.ctrlKey || parts.includes("shift") !== event.shiftKey) return false;
  const key = parts[parts.length - 1];
  return Boolean(key) && event.key.toLowerCase() === key.toLowerCase();
}
