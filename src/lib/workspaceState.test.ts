import { describe, expect, it } from "vitest";
import {
  normalizeWorkspacePath,
  removeRecentWorkspace,
  upsertRecentWorkspace,
  workspaceDisplayName,
} from "./workspaceState";

describe("workspace recent state", () => {
  it("normalizes separators and trailing slashes for identity", () => {
    expect(normalizeWorkspacePath("C:\\work\\trove\\")).toBe("C:/work/trove");
    expect(normalizeWorkspacePath("///")).toBe("/");
  });

  it("moves an opened Workspace to the front without duplicating it", () => {
    const entries = [
      { path: "/work/one", name: "One" },
      { path: "/work/two", name: "Two" },
    ];

    expect(upsertRecentWorkspace(entries, { path: "/work/one/", name: "Renamed" })).toEqual([
      { path: "/work/one", name: "Renamed" },
      { path: "/work/two", name: "Two" },
    ]);
  });

  it("removes only the recent entry and derives a fallback display name", () => {
    const entries = [
      { path: "/work/one", name: "One" },
      { path: "/work/two", name: "Two" },
    ];

    expect(removeRecentWorkspace(entries, "/work/one/")).toEqual([
      { path: "/work/two", name: "Two" },
    ]);
    expect(workspaceDisplayName("/work/two/")).toBe("two");
  });
});
