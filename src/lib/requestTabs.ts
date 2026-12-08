export function requestTabKey(collectionRoot: string, requestId: string) {
  return `${collectionRoot}::${requestId}`;
}

export function isCloseTabShortcut(event: {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
}): boolean {
  return (event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "w";
}

export function openTab<T extends { key: string }>(
  tabs: T[],
  tab: T,
): { tabs: T[]; key: string; opened: boolean } {
  const existing = tabs.find((entry) => entry.key === tab.key);
  if (existing) return { tabs, key: existing.key, opened: false };
  return { tabs: [...tabs, tab], key: tab.key, opened: true };
}

export function closeTab<T extends { key: string }>(
  tabs: T[],
  activeKey: string,
  closingKey: string,
): { tabs: T[]; activeKey: string } {
  const index = tabs.findIndex((tab) => tab.key === closingKey);
  if (index < 0) return { tabs, activeKey };
  const remaining = tabs.filter((tab) => tab.key !== closingKey);
  if (closingKey !== activeKey) return { tabs: remaining, activeKey };
  const next = remaining[index] ?? remaining[index - 1] ?? null;
  return { tabs: remaining, activeKey: next?.key ?? "" };
}
