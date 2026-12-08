import { describe, expect, it } from "vitest";
import { parseCurlCommand } from "./curlImport";

describe("parseCurlCommand", () => {
  it("parses method, URL, repeated headers, and a JSON body", () => {
    const result = parseCurlCommand(
      String.raw`curl -X POST 'https://example.test/items' \
        -H 'Content-Type: application/json; charset=utf-8' \
        -H 'X-Trace: first' -H 'X-Trace: second' \
        --data-raw '{"name":"Trove"}'`,
    );

    expect(result).toEqual({
      ok: true,
      method: "POST",
      url: "https://example.test/items",
      headers: [
        { name: "Content-Type", value: "application/json; charset=utf-8" },
        { name: "X-Trace", value: "first" },
        { name: "X-Trace", value: "second" },
      ],
      body: { type: "json", data: '{"name":"Trove"}' },
      warnings: [],
    });
  });

  it("understands shell quotes and escaped double quotes across continued lines", () => {
    const result = parseCurlCommand(
      String.raw`curl --url "https://example.test/search?q=hello world" \
        -H "X-Note: it's fine" \
        -d "{\"message\":\"line one\nline two\"}"`,
    );
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.url).toBe("https://example.test/search?q=hello world");
      expect(result.headers).toEqual([
        { name: "X-Note", value: "it's fine" },
      ]);
      expect(result.body).toEqual({
        type: "text",
        data: '{"message":"line one\\nline two"}',
      });
    }
  });

  it("uses the last body flag and infers text when Content-Type is not JSON", () => {
    const result = parseCurlCommand(
      "curl https://example.test/submit -H 'Content-Type: text/plain' " +
        "--data first --data-binary 'last value'",
    );

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.body).toEqual({ type: "text", data: "last value" });
    }
  });

  it("sets GET for --get and records ignored transport options as warnings", () => {
    const result = parseCurlCommand(
      "curl --get --location --compressed --insecure https://example.test/items",
    );

    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.method).toBe("GET");
      expect(result.url).toBe("https://example.test/items");
      expect(result.warnings).toEqual([
        "已忽略传输选项 --location",
        "已忽略传输选项 --compressed",
        "已忽略传输选项 --insecure",
      ]);
    }
  });

  it("returns a readable error for an unknown semantic option", () => {
    const result = parseCurlCommand(
      "curl --cert /tmp/client.pem https://example.test/items",
    );

    expect(result).toEqual({
      ok: false,
      error: "不支持会改变请求语义的选项 --cert",
      warnings: [],
    });
  });

  it("returns a readable error when the command has no URL", () => {
    const result = parseCurlCommand("curl --request POST --data '{}'");

    expect(result).toEqual({
      ok: false,
      error: "cURL 命令缺少 URL",
      warnings: [],
    });
  });

  it("parses --json as a JSON body and supplies its content type", () => {
    const result = parseCurlCommand(
      `curl --json '{"name":"Trove"}' https://example.test/items`,
    );

    expect(result).toEqual({
      ok: true,
      method: "POST",
      url: "https://example.test/items",
      headers: [{ name: "Content-Type", value: "application/json" }],
      body: { type: "json", data: '{"name":"Trove"}' },
      warnings: [],
    });
  });

  it("maps -A to a User-Agent header like Bruno", () => {
    const result = parseCurlCommand(
      `curl -A 'Trove/1.0' https://example.test/items`,
    );

    expect(result.ok && result.headers).toEqual([
      { name: "User-Agent", value: "Trove/1.0" },
    ]);
  });

  it("parses data-urlencode into an OpenCollection form-urlencoded body", () => {
    const result = parseCurlCommand(
      `curl --data-urlencode 'q=hello world' --data-urlencode 'tag=one' https://example.test/search`,
    );

    expect(result).toEqual({
      ok: true,
      method: "POST",
      url: "https://example.test/search",
      headers: [],
      body: {
        type: "form-urlencoded",
        data: [
          { name: "q", value: "hello world" },
          { name: "tag", value: "one" },
        ],
      },
      warnings: [],
    });
  });

  it("parses form fields and file paths without reading the local file", () => {
    const result = parseCurlCommand(
      `curl -F 'name=Trove' --form 'attachment=@/tmp/report.txt;type=text/plain' https://example.test/upload`,
    );

    expect(result).toEqual({
      ok: true,
      method: "POST",
      url: "https://example.test/upload",
      headers: [],
      body: {
        type: "multipart-form",
        data: [
          { name: "name", type: "text", value: "Trove" },
          {
            name: "attachment",
            type: "file",
            value: "/tmp/report.txt",
            contentType: "text/plain",
          },
        ],
      },
      warnings: [],
    });
  });

  it("maps cookies, basic credentials, and URL query values", () => {
    const result = parseCurlCommand(
      `curl -b 'session=abc' -u 'alice:p@ss:word' 'https://example.test/items?page=2&sort=asc'`,
    );

    expect(result).toEqual({
      ok: true,
      method: "GET",
      url: "https://example.test/items?page=2&sort=asc",
      headers: [{ name: "Cookie", value: "session=abc" }],
      body: null,
      auth: { type: "basic", username: "alice", password: "p@ss:word" },
      params: [
        { name: "page", value: "2" },
        { name: "sort", value: "asc" },
      ],
      warnings: [],
    });
  });

  it("uses --get data as query values and keeps --head as HEAD", () => {
    const result = parseCurlCommand(
      `curl --get --data-urlencode 'q=hello world' --head https://example.test/items?existing=1`,
    );

    expect(result).toEqual({
      ok: true,
      method: "HEAD",
      url: "https://example.test/items?existing=1&q=hello%20world",
      headers: [],
      body: null,
      params: [
        { name: "existing", value: "1" },
        { name: "q", value: "hello%20world" },
      ],
      warnings: [],
    });
  });

  it("keeps repeated data flags when --get moves them to the query", () => {
    const result = parseCurlCommand(
      `curl --get -d 'name=John' -d 'age=30' https://example.test/items`,
    );

    expect(result).toMatchObject({
      ok: true,
      url: "https://example.test/items?name=John&age=30",
      params: [
        { name: "name", value: "John" },
        { name: "age", value: "30" },
      ],
      body: null,
    });
  });

  it("keeps a data-urlencode value without an equals sign as a bare query key", () => {
    const result = parseCurlCommand(
      `curl -G --data-urlencode hello https://example.test/items`,
    );

    expect(result).toMatchObject({
      ok: true,
      url: "https://example.test/items?hello",
      params: [{ name: "hello", value: "" }],
      body: null,
    });
  });

  it("preserves digest and NTLM auth modes while warning about execution support", () => {
    const digest = parseCurlCommand(
      `curl --digest --user 'alice:secret' https://example.test/digest`,
    );
    const ntlm = parseCurlCommand(
      `curl --ntlm -u 'CORP\\alice:secret' https://example.test/ntlm`,
    );

    expect(digest).toMatchObject({
      ok: true,
      auth: { type: "digest", username: "alice", password: "secret" },
    });
    expect(digest.ok && digest.warnings).toContain(
      "认证模式 digest 已保留，但当前执行器可能不支持",
    );
    expect(ntlm).toMatchObject({
      ok: true,
      auth: { type: "ntlm", username: "CORP\\alice", password: "secret" },
    });
    expect(ntlm.ok && ntlm.warnings).toContain(
      "认证模式 ntlm 已保留，但当前执行器可能不支持",
    );
  });
});
