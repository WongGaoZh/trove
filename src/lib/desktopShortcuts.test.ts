import { describe, expect, it } from "vitest";
import { defaultShortcut, isWindowsDesktop, shortcutMatches } from "./desktopShortcuts";

describe("desktop shortcuts", () => {
  const key = { key: "s", metaKey: false, ctrlKey: true, altKey: false, shiftKey: false };
  it("recognizes the Windows WebView user agent", () => {
    expect(isWindowsDesktop("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Edg/130.0")).toBe(true);
    expect(isWindowsDesktop("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)")).toBe(false);
  });
  it("uses Ctrl for Windows and Command for macOS", () => {
    expect(defaultShortcut("S", true)).toBe("Ctrl+S");
    expect(defaultShortcut("S", false)).toBe("⌘S");
    expect(shortcutMatches(key, defaultShortcut("S", true))).toBe(true);
    expect(shortcutMatches(key, defaultShortcut("S", false))).toBe(false);
  });
  it("matches the exact modifiers for Windows shortcuts", () => {
    expect(shortcutMatches({ ...key, key: "T", shiftKey: true }, defaultShortcut("Shift+T", true))).toBe(true);
    expect(shortcutMatches({ ...key, shiftKey: true }, defaultShortcut("S", true))).toBe(false);
  });
});
