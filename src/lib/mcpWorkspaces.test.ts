import { describe, expect, it } from "vitest";
import { shareWorkspace } from "./mcpWorkspaces";

describe("shareWorkspace", () => {
  it("shares read only and preserves existing names when a name collides", () => {
    const shared = { demo: { path: "/old", edit: true, run: false } };
    expect(shareWorkspace(shared, { name: "demo", path: "/new" }, ["demo"])).toEqual({
      ...shared,
      "demo-2": { path: "/new", edit: false, run: false },
    });
    expect(shared).toEqual({ demo: { path: "/old", edit: true, run: false } });
  });

  it("does not duplicate a shared path", () => {
    const shared = { existing: { path: "/same", edit: false, run: true } };
    expect(shareWorkspace(shared, { name: "other", path: "/same" }, [])).toEqual(shared);
  });
});
