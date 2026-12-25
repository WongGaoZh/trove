import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { parse } from "yaml";
import {
  RequestDocumentError,
  updateRequestDocument,
  updateRequestName,
} from "./requestDocument";

function fixture(name: string): string {
  return readFileSync(
    fileURLToPath(
      new URL(`../../fixtures/yaml-roundtrip/${name}`, import.meta.url),
    ),
    "utf8",
  );
}

describe("updateRequestDocument", () => {
  it("persists assertion lines under runtime assertions", () => {
    const output = updateRequestDocument(
      "info:\n  name: Assertions\nhttp:\n  method: GET\n  url: https://example.test\n",
      {
        method: "GET",
        url: "https://example.test",
        headers: [],
        params: [],
        body: null,
        beforeScript: "",
        afterScript: "",
        assertions: "status == 200\nbody.ok == true",
      },
    );
    expect(parse(output).runtime.assertions).toEqual(["status == 200", "body.ok == true"]);
  });

  it("persists path parameter rows as path types", () => {
    const output = updateRequestDocument(
      "info:\n  name: Path\nhttp:\n  method: GET\n  url: https://example.test/events/:eventId\n",
      {
        method: "GET",
        url: "https://example.test/events/:eventId",
        headers: [],
        params: [
          { name: "eventId", value: "evt-1", kind: "path", disabled: false },
          { name: "page", value: "1", kind: "query", disabled: false },
        ],
        body: null,
        beforeScript: "",
        afterScript: "",
      },
    );

    expect(parse(output).http.params).toEqual([
      { name: "eventId", value: "evt-1", type: "path" },
      { name: "page", value: "1", type: "query" },
    ]);
  });

  it("updates the form fields and keeps comments, inherited-looking fields and unknown fields", () => {
    const source = fixture("request-form.yml");

    const output = updateRequestDocument(source, {
      method: "POST",
      url: "{{baseUrl}}/orders/v2",
      headers: [
        { name: "X-Keep", value: "new-value", disabled: false },
        { name: "X-New", value: "1", disabled: true },
      ],
      params: [
        { name: "page", value: "2", disabled: false },
        { name: "size", value: "20", disabled: true },
      ],
      body: { type: "text", data: "hello" },
      beforeScript: "// new pre",
      afterScript: "",
    });

    const after = parse(output);
    expect(after.info.name).toBe("表单请求");
    expect(after.http.method).toBe("POST");
    expect(after.http.url).toBe("{{baseUrl}}/orders/v2");
    expect(after.http.headers).toEqual([
      {
        name: "X-Keep",
        value: "new-value",
        description: "keep this description",
      },
      { name: "X-New", value: "1", disabled: true },
    ]);
    expect(after.http.params).toEqual([
      { name: "page", value: "2", type: "query" },
      { name: "size", value: "20", type: "query", disabled: true },
    ]);
    expect(after.http.body).toEqual({ type: "text", data: "hello" });
    expect(after.runtime.scripts).toEqual([
      { type: "before-request", code: "// new pre" },
      { type: "tests", code: 'test("keep me", () => {});\n' },
    ]);
    expect(after.settings).toEqual({ timeout: 0 });
    expect(after["x-local-note"]).toEqual({ keep: true });
    expect(output).toContain("# Request form fixture: keep this comment on form save.");
    expect(output).not.toContain("// old pre");
    expect(output).not.toContain("// old post");
  });

  it("returns the original text when every form value is unchanged", () => {
    const source = fixture("request-form.yml");

    const output = updateRequestDocument(source, {
      method: "GET",
      url: "{{baseUrl}}/orders",
      headers: [
        { name: "X-Keep", value: "keep-me", disabled: false },
        { name: "X-Disabled", value: "old", disabled: true },
      ],
      params: [{ name: "page", value: "1", disabled: false }],
      body: { type: "json", data: '{"orderId": "A-1"}\n' },
      beforeScript: "// old pre\n",
      afterScript: "// old post\n",
    });

    expect(output).toBe(source);
  });

  it("keeps every existing script entry when both stages are left alone", () => {
    const source = `info:\n  name: Scripts\nhttp:\n  method: GET\n  url: https://old.example\nruntime:\n  scripts:\n    - type: before-request\n      code: first()\n    - type: before-request\n      code: second()\n    - type: after-response\n      code: after()\n`;

    const output = updateRequestDocument(source, {
      method: "GET",
      url: "https://new.example",
      headers: [],
      params: [],
      body: null,
      beforeScript: null,
      afterScript: null,
    });

    const after = parse(output);
    expect(after.http.url).toBe("https://new.example");
    expect(after.runtime.scripts).toEqual([
      { type: "before-request", code: "first()" },
      { type: "before-request", code: "second()" },
      { type: "after-response", code: "after()" },
    ]);
  });

  it("removes empty headers, params, body and script stages without touching tests", () => {
    const source = fixture("request-form.yml");

    const output = updateRequestDocument(source, {
      method: "GET",
      url: "{{baseUrl}}/orders",
      headers: [],
      params: [],
      body: { type: "none", data: "" },
      beforeScript: "",
      afterScript: "",
    });

    const after = parse(output);
    expect(after.http).not.toHaveProperty("headers");
    expect(after.http).not.toHaveProperty("params");
    expect(after.http).not.toHaveProperty("body");
    expect(after.runtime.scripts).toEqual([
      { type: "tests", code: 'test("keep me", () => {});\n' },
    ]);
  });

  it("adds script stages when the request has no runtime scripts yet", () => {
    const source = `info:\n  name: New\nhttp:\n  method: GET\n  url: https://example.com\n`;

    const output = updateRequestDocument(source, {
      method: "GET",
      url: "https://example.com",
      headers: [],
      params: [],
      body: null,
      beforeScript: "const token = 1;",
      afterScript: "console.log(res.getStatus());",
    });

    expect(parse(output).runtime.scripts).toEqual([
      { type: "before-request", code: "const token = 1;" },
      { type: "after-response", code: "console.log(res.getStatus());" },
    ]);
  });

  it("adds headers and params to a request that had none", () => {
    const source = `info:\n  name: New\nhttp:\n  method: GET\n  url: https://example.com\n`;

    const output = updateRequestDocument(source, {
      method: "GET",
      url: "https://example.com",
      headers: [{ name: "X-New", value: "1", disabled: false }],
      params: [{ name: "page", value: "1", disabled: false }],
      body: null,
      beforeScript: "",
      afterScript: "",
    });

    const after = parse(output);
    expect(after.http.headers).toEqual([{ name: "X-New", value: "1" }]);
    expect(after.http.params).toEqual([
      { name: "page", value: "1", type: "query" },
    ]);
    expect(output).not.toContain("disabled:");
  });

  it("keeps an unsupported body when the caller passes null", () => {
    const source = fixture("request-form.yml");

    const output = updateRequestDocument(source, {
      method: "GET",
      url: "{{baseUrl}}/orders",
      headers: [],
      params: [],
      body: null,
      beforeScript: "",
      afterScript: "",
    });

    expect(parse(output).http.body).toEqual({
      type: "json",
      data: '{"orderId": "A-1"}\n',
    });
  });

  it("rejects invalid YAML without returning replacement text", () => {
    expect(() =>
      updateRequestDocument("http: [", {
        method: "GET",
        url: "https://example.com",
        headers: [],
        params: [],
        body: null,
        beforeScript: "",
        afterScript: "",
      }),
    ).toThrow(RequestDocumentError);
  });

  it("rejects invalid form body JSON without returning replacement text", () => {
    expect(() =>
      updateRequestDocument(fixture("request-form.yml"), {
        method: "GET",
        url: "{{baseUrl}}/orders",
        headers: [],
        params: [],
        body: { type: "multipart-form", data: "[not json" },
        beforeScript: "",
        afterScript: "",
      }),
    ).toThrow(RequestDocumentError);
  });
});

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
