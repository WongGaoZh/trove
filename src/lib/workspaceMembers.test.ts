import { describe, expect, it } from "vitest";
import { moveWorkspaceMember } from "./workspaceMembers";

describe("Workspace Collection member ordering", () => {
  it("moves a member within the list without mutating the input", () => {
    const members = ["first", "second", "third"];

    expect(moveWorkspaceMember(members, 1, 1)).toEqual(["first", "third", "second"]);
    expect(members).toEqual(["first", "second", "third"]);
  });

  it("keeps boundary moves unchanged", () => {
    expect(moveWorkspaceMember(["first", "second"], 0, -1)).toEqual(["first", "second"]);
    expect(moveWorkspaceMember(["first", "second"], 1, 1)).toEqual(["first", "second"]);
  });
});
