import { describe, expect, it } from "vitest";
import {
  CollectionDocumentError,
  updateCollectionScripts,
} from "./collectionDocument";

const SOURCE = `# collection comment
opencollection: 1.0.0

info:
  name: Demo
request:
  headers:
    - name: X-Demo
      value: keep
  scripts:
    - type: before-request
      code: old pre
`;

describe("updateCollectionScripts", () => {
  it("updates only request.scripts and keeps unrelated collection fields", () => {
    const output = updateCollectionScripts(SOURCE, [
      { type: "before-request", code: "new pre" },
      { type: "after-response", code: "new post" },
    ]);

    expect(output).toContain("# collection comment");
    expect(output).toContain("name: Demo");
    expect(output).toContain("X-Demo");
    expect(output).toContain("new pre");
    expect(output).toContain("new post");
    expect(output).not.toContain("old pre");
  });

  it("removes the scripts block when both editors are empty", () => {
    const output = updateCollectionScripts(SOURCE, []);

    expect(output).not.toContain("scripts:");
    expect(output).toContain("X-Demo");
  });

  it("rejects invalid YAML without returning replacement text", () => {
    expect(() => updateCollectionScripts("request: [", [])).toThrow(
      CollectionDocumentError,
    );
  });
});
