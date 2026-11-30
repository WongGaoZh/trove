import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { parse } from "yaml";
import { RequestDocumentError, updateRequestName } from "./requestDocument";

function fixture(name: string): string {
  return readFileSync(
    fileURLToPath(
      new URL(`../../fixtures/yaml-roundtrip/${name}`, import.meta.url),
    ),
    "utf8",
  );
}

describe("updateRequestName", () => {
  it("changes only the request name and preserves everything else", () => {
    const source = fixture("request.yml");
    const expected = fixture("request.edited.yml");

    const output = updateRequestName(source, "登录请求（新）");

    expect(output).toBe(expected);

    const before = parse(source);
    const after = parse(output);
    expect(after.info.name).toBe("登录请求（新）");
    expect(after.http.body.data).toBe(before.http.body.data);
    expect(after.runtime.scripts[0].code).toBe(before.runtime.scripts[0].code);
    expect(after["x-local-note"]).toEqual(before["x-local-note"]);

    expect(output).toContain(
      "# Request fixture: keep this comment on round-trip.",
    );
    expect(output).toContain("# inline comment");
    expect(output).toContain("# JSONC comment must survive editing");
    expect(output).toContain("// Keep this script exactly as written.");

    const beforeLines = source.split("\n");
    const afterLines = output.split("\n");
    expect(afterLines).toHaveLength(beforeLines.length);
    const changedLines = afterLines
      .map((line, index) => (line === beforeLines[index] ? -1 : index))
      .filter((index) => index >= 0);
    expect(changedLines).toHaveLength(1);
    expect(afterLines[changedLines[0]]).toContain("登录请求（新）");
  });

  it("reports a line and column for invalid YAML instead of returning edited text", () => {
    const invalid = "info:\n  name: [unclosed\n";

    expect(() => updateRequestName(invalid, "name")).toThrow(
      RequestDocumentError,
    );

    try {
      updateRequestName(invalid, "name");
    } catch (error) {
      expect(error).toBeInstanceOf(RequestDocumentError);
      const documentError = error as RequestDocumentError;
      expect(documentError.line).toBeGreaterThan(0);
      expect(documentError.column).toBeGreaterThan(0);
    }
  });

  it("keeps the file unchanged when the source cannot be edited", () => {
    const directory = mkdtempSync(join(tmpdir(), "request-document-"));
    const path = join(directory, "request.yml");
    const invalid = "info:\n  name: [unclosed\n";
    writeFileSync(path, invalid);

    let edited: string | null = null;
    try {
      edited = updateRequestName(invalid, "name");
    } catch {
      // The caller must not write when editing fails.
    }
    if (edited !== null) {
      writeFileSync(path, edited);
    }

    expect(readFileSync(path, "utf8")).toBe(invalid);
  });
});
