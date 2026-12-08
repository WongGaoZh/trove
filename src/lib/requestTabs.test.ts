import { describe, expect, it } from "vitest";
import { closeTab, isCloseTabShortcut, openTab, requestTabKey } from "./requestTabs";

interface Tab {
  key: string;
}

function tabs(...keys: string[]): Tab[] {
  return keys.map((key) => ({ key }));
}

describe("requestTabKey", () => {
  it("keeps requests with the same id in different collections apart", () => {
    expect(requestTabKey("/a/one", "staging/login")).not.toBe(
      requestTabKey("/a/two", "staging/login"),
    );
  });
});

describe("isCloseTabShortcut", () => {
  it("recognizes Ctrl/Command W", () => {
    expect(isCloseTabShortcut({ key: "w", metaKey: true, ctrlKey: false })).toBe(true);
    expect(isCloseTabShortcut({ key: "W", metaKey: false, ctrlKey: true })).toBe(true);
  });

  it("does not recognize unrelated keys or plain W", () => {
    expect(isCloseTabShortcut({ key: "w", metaKey: false, ctrlKey: false })).toBe(false);
    expect(isCloseTabShortcut({ key: "s", metaKey: true, ctrlKey: false })).toBe(false);
  });
});

describe("openTab", () => {
  it("adds a tab once and reports the existing tab afterwards", () => {
    const first = openTab(tabs(), { key: "a" });
    expect(first.opened).toBe(true);
    expect(first.tabs.map((tab) => tab.key)).toEqual(["a"]);

    const second = openTab(first.tabs, { key: "a" });
    expect(second.opened).toBe(false);
    expect(second.tabs).toBe(first.tabs);
    expect(second.key).toBe("a");
  });
});

describe("closeTab", () => {
  it("activates the next tab when the active tab closes", () => {
    const result = closeTab(tabs("a", "b", "c"), "b", "b");
    expect(result.tabs.map((tab) => tab.key)).toEqual(["a", "c"]);
    expect(result.activeKey).toBe("c");
  });

  it("falls back to the previous tab when the last active tab closes", () => {
    const result = closeTab(tabs("a", "b", "c"), "c", "c");
    expect(result.tabs.map((tab) => tab.key)).toEqual(["a", "b"]);
    expect(result.activeKey).toBe("b");
  });

  it("leaves the active tab alone when another tab closes", () => {
    const result = closeTab(tabs("a", "b", "c"), "b", "a");
    expect(result.tabs.map((tab) => tab.key)).toEqual(["b", "c"]);
    expect(result.activeKey).toBe("b");
  });

  it("clears the active key when the only tab closes", () => {
    const result = closeTab(tabs("a"), "a", "a");
    expect(result.tabs).toEqual([]);
    expect(result.activeKey).toBe("");
  });

  it("ignores an unknown tab", () => {
    const result = closeTab(tabs("a", "b"), "a", "missing");
    expect(result.tabs.map((tab) => tab.key)).toEqual(["a", "b"]);
    expect(result.activeKey).toBe("a");
  });
});
