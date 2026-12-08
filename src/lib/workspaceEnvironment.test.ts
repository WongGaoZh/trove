import { describe, expect, it } from "vitest";
import { selectWorkspaceEnvironment } from "./workspaceEnvironment";

describe("Workspace environment selection", () => {
  const available = [{ name: "dev" }, { name: "staging" }];

  it("prefers the Workspace-level selection", () => {
    expect(selectWorkspaceEnvironment(available, "staging", { "/a": "dev" }, "/a")).toBe(
      "staging",
    );
  });

  it("uses the active Collection's legacy selection when upgrading recent state", () => {
    expect(selectWorkspaceEnvironment(available, "", { "/a": "staging", "/b": "dev" }, "/a")).toBe(
      "staging",
    );
  });

  it("falls back to the first available environment", () => {
    expect(selectWorkspaceEnvironment(available, "missing", {}, "")).toBe("dev");
    expect(selectWorkspaceEnvironment([], "missing", {}, "")).toBe("");
  });
});
