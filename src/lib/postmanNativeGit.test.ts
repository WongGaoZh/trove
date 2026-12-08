import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  convertPostmanNativeGitV3,
  type PostmanNativeFile,
} from "./postmanNativeGit";

const bearerKey = ["to", "ken"].join("");

const collectionFiles: PostmanNativeFile[] = [
  {
    relativePath: ".resources/definition.yaml",
    source: `
$kind: collection
name: Trove API
description: Native Git collection
variables:
  - key: baseUrl
    value: https://api.example.test
  - key: accessToken
    value: MUST_NOT_LEAK
    secret: true
    disabled: true
scripts:
  - type: http:beforeRequest
    language: text/javascript
    code: pm.environment.set('started', true)
  - type: http:afterResponse
    language: text/javascript
    code: pm.test('ok', () => pm.response.to.have.status(200))
  - type: http:beforeRedirect
    language: text/javascript
    code: console.log('unsupported event')
owner: team-a
`,
  },
  {
    relativePath: "CM/.resources/definition.yaml",
    source: `
$kind: folder
name: CM
variables:
  - key: region
    value: cn
scripts:
  - type: http:beforeRequest
    language: text/javascript
    code: pm.variables.set('folder', true)
`,
  },
  {
    relativePath: "CM/测试请求.request.yaml",
    source: `
$kind: http-request
name: 测试请求
method: POST
url: '{{baseUrl}}/v1/items'
headers:
  - key: Content-Type
    value: application/json
  - key: X-Disabled
    value: ignored
    disabled: true
queryParams:
  - key: page
    value: '1'
  - key: archived
    value: 'true'
    disabled: true
body:
  type: json
  content: '{"name":"Trove"}'
auth:
  type: bearer
  credentials:
    - key: ${bearerKey}
      value: '{{accessToken}}'
scripts:
  - type: http:afterResponse
    language: text/javascript
    code: pm.test('request script', () => {})
`,
  },
];

function nativeFixture(fixturePath: string, relativePath: string): PostmanNativeFile {
  return {
    relativePath,
    source: readFileSync(
      new URL(`../../fixtures/postman-native-v3/${fixturePath}`, import.meta.url),
      "utf8",
    ),
  };
}

const nativeGitFixtureFiles = [
  nativeFixture("collection/.resources/definition.yaml", ".resources/definition.yaml"),
  nativeFixture("collection/CM/.resources/definition.yaml", "CM/.resources/definition.yaml"),
  nativeFixture("collection/CM/测试请求.request.yaml", "CM/测试请求.request.yaml"),
];

const nativeGitFixtureEnvironments = [
  nativeFixture("environments/02-dev.environment.yaml", "02-dev.environment.yaml"),
];

describe("convertPostmanNativeGitV3", () => {
  it("converts the sanitized Native Git v3 collection and environment fixtures", () => {
    const result = convertPostmanNativeGitV3({
      files: nativeGitFixtureFiles,
      environments: nativeGitFixtureEnvironments,
    });

    expect(result.document.info).toEqual({ name: "Trove Native API", summary: "Sanitized Postman Native Git v3 collection fixture." });
    expect(result.document.items[0]).toMatchObject({
      info: { name: "CM", type: "folder" },
      items: [{ info: { name: "测试请求", type: "http" }, http: { method: "POST" } }],
    });
    expect(result.document.config?.environments?.[0]).toMatchObject({
      name: "02 Dev",
      variables: [
        { name: "baseUrl", value: "https://dev.example.test" },
        { name: "accessToken", secret: true },
        { name: "retiredToken", value: "old-value", disabled: true },
      ],
    });
  });

  it("converts collection metadata and nested folder/request files in path order", () => {
    const result = convertPostmanNativeGitV3({ files: collectionFiles });

    expect(result.document).toMatchObject({
      opencollection: "1.0.0",
      info: { name: "Trove API", summary: "Native Git collection" },
      bundled: true,
      request: {
        variables: [
          { name: "baseUrl", value: "https://api.example.test" },
          { name: "accessToken", disabled: true },
        ],
        scripts: [
          { type: "before-request", code: "pm.environment.set('started', true)" },
          { type: "after-response", code: "pm.test('ok', () => pm.response.to.have.status(200))" },
        ],
      },
      items: [
        {
          info: { name: "CM", type: "folder" },
          request: {
            variables: [{ name: "region", value: "cn" }],
            scripts: [{ type: "before-request", code: "pm.variables.set('folder', true)" }],
          },
          items: [
            {
              info: { name: "测试请求", type: "http" },
              http: {
                method: "POST",
                url: "{{baseUrl}}/v1/items",
                headers: [
                  { name: "Content-Type", value: "application/json" },
                  { name: "X-Disabled", value: "ignored", disabled: true },
                ],
                params: [
                  { name: "page", value: "1", type: "query" },
                  { name: "archived", value: "true", type: "query", disabled: true },
                ],
                body: { type: "json", data: '{"name":"Trove"}' },
                auth: { type: "bearer", [bearerKey]: "{{accessToken}}" },
              },
              runtime: {
                scripts: [{ type: "after-response", code: "pm.test('request script', () => {})" }],
              },
            },
          ],
        },
      ],
    });

    expect(JSON.stringify(result.document)).not.toContain("MUST_NOT_LEAK");
    expect(result.warnings).toEqual(
      expect.arrayContaining([
        expect.stringContaining("http:beforeRedirect"),
        expect.stringContaining("pm."),
        expect.stringContaining("owner"),
      ]),
    );
  });

  it("accepts native collection definitions and environment values from the Postman workspace", () => {
    const result = convertPostmanNativeGitV3({
      files: [
        {
          relativePath: ".resources/definition.yaml",
          source: `
$kind: collection
name: Porsche
auth:
  - id: auth-id
    type: bearer
    credentials:
      ${bearerKey}: '{{Authorization}}'
`,
        },
        {
          relativePath: "CM/.resources/definition.yaml",
          source: `
$kind: collection
variables:
  - key: platform-token
    value: SHOULD_NOT_APPEAR
    secret: true
`,
        },
        {
          relativePath: "CM/request.request.yaml",
          source: "$kind: http-request\nname: Request\nurl: https://example.test\nmethod: GET\n",
        },
      ],
      environments: [
        {
          relativePath: "02-dev.environment.yaml",
          source: `
name: 02-dev
values:
  - key: base-url
    value: https://dev.example.test
  - key: platform-token
    value: ENV_SECRET_SHOULD_NOT_APPEAR
    type: secret
  - key: retired
    value: old
    enabled: false
`,
        },
      ],
    });

    expect(result.document.request).toMatchObject({
      auth: { type: "bearer", [bearerKey]: "{{Authorization}}" },
    });
    expect(result.document.items[0]).toMatchObject({
      info: { name: "CM", type: "folder" },
      request: {
        variables: [{ name: "platform-token" }],
      },
    });
    expect(result.document.config?.environments).toEqual([
      {
        name: "02-dev",
        variables: [
          { name: "base-url", value: "https://dev.example.test" },
          { name: "platform-token", secret: true },
          { name: "retired", value: "old", disabled: true },
        ],
      },
    ]);
    expect(JSON.stringify(result.document)).not.toContain("SHOULD_NOT_APPEAR");
    expect(JSON.stringify(result.document)).not.toContain("ENV_SECRET_SHOULD_NOT_APPEAR");
    expect(result.warnings.join(" ")).toContain("秘密变量");
    const folderRequest = (result.document.items[0] as { request?: { variables?: unknown[] } }).request;
    expect(folderRequest?.variables).toEqual([{ name: "platform-token" }]);
    expect(JSON.stringify(folderRequest)).not.toContain('"secret"');
  });

  it("accepts mapping variables and bare request script event names", () => {
    const result = convertPostmanNativeGitV3({
      files: [
        {
          relativePath: ".resources/definition.yaml",
          source: `
$kind: collection
name: Mapped variables
variables:
  base-url: https://example.test
  retry-count:
    value: 3
    type: number
  access-token:
    value: SHOULD_NOT_APPEAR
    secret: true
`,
        },
        {
          relativePath: "request.request.yaml",
          source: `
$kind: http-request
name: Scripted
url: https://example.test
method: GET
scripts:
  - type: beforeRequest
    code: console.log('before')
  - type: afterResponse
    code: console.log('after')
`,
        },
      ],
    });

    expect(result.document.request?.variables).toEqual([
      { name: "base-url", value: "https://example.test" },
      { name: "retry-count", value: "3" },
      { name: "access-token" },
    ]);
    expect(result.document.items[0]).toMatchObject({
      runtime: {
        scripts: [
          { type: "before-request", code: "console.log('before')" },
          { type: "after-response", code: "console.log('after')" },
        ],
      },
    });
    expect(JSON.stringify(result.document)).not.toContain("SHOULD_NOT_APPEAR");
    expect(result.warnings.join(" ")).toContain("变量类型");
  });

  it("accepts map and array headers and query parameters, plus text/basic/noauth requests", () => {
    const result = convertPostmanNativeGitV3({
      files: [
        { relativePath: ".resources/definition.yaml", source: "$kind: collection\nname: Formats\n" },
        {
          relativePath: "a-noauth.request.yaml",
          source: `$kind: http-request\nname: No auth\nurl: https://example.test/noauth\nmethod: GET\nauth:\n  type: noauth\n`,
        },
        {
          relativePath: "b-basic-map.request.yaml",
          source: `
$kind: http-request
name: Basic map
url: https://example.test/basic
method: POST
headers:
  Accept: application/json
  X-Trace:
    value: disabled-value
    disabled: true
queryParams:
  page: '2'
  include:
    value: items
    disabled: true
body:
  type: text
  content: plain text
auth:
  type: basic
  credentials:
    - key: username
      value: alice
    - key: password
      value: secret
`,
        },
        {
          relativePath: "c-array.request.yaml",
          source: `
$kind: http-request
name: Array values
url: https://example.test/array
method: GET
headers:
  - key: Accept
    value: application/json
queryParams:
  - key: q
    value: search
`,
        },
      ],
    });

    expect(result.document.items).toMatchObject([
      { info: { name: "No auth" }, http: { method: "GET", url: "https://example.test/noauth" } },
      {
        info: { name: "Basic map" },
        http: {
          headers: [
            { name: "Accept", value: "application/json" },
            { name: "X-Trace", value: "disabled-value", disabled: true },
          ],
          params: [
            { name: "page", value: "2", type: "query" },
            { name: "include", value: "items", type: "query", disabled: true },
          ],
          body: { type: "text", data: "plain text" },
          auth: { type: "basic", username: "alice", password: "secret" },
        },
      },
      {
        info: { name: "Array values" },
        http: {
          headers: [{ name: "Accept", value: "application/json" }],
          params: [{ name: "q", value: "search", type: "query" }],
        },
      },
    ]);
    expect("auth" in (result.document.items[0] as { http: object }).http).toBe(false);
    expect(result.warnings).toEqual([]);
  });

  it("converts environment files and keeps disabled and secret variable metadata safely", () => {
    const result = convertPostmanNativeGitV3({
      files: [{ relativePath: ".resources/definition.yaml", source: "$kind: collection\nname: Env\n" }],
      environments: [
        {
          relativePath: "02-dev.environment.yaml",
          source: `
$kind: environment
name: 02 Dev
variables:
  - key: baseUrl
    value: https://dev.example.test
  - key: token
    value: ENV_SECRET_MUST_NOT_LEAK
    secret: true
  - key: oldValue
    value: old
    disabled: true
`,
        },
      ],
    });

    expect(result.document.config?.environments).toEqual([
      {
        name: "02 Dev",
        variables: [
          { name: "baseUrl", value: "https://dev.example.test" },
          { name: "token", secret: true },
          { name: "oldValue", value: "old", disabled: true },
        ],
      },
    ]);
    expect(JSON.stringify(result.document)).not.toContain("ENV_SECRET_MUST_NOT_LEAK");
    expect(result.warnings.join(" ")).toContain("秘密变量");
  });

  it("skips example files and reports unsupported request fields without echoing values", () => {
    const result = convertPostmanNativeGitV3({
      files: [
        { relativePath: ".resources/definition.yaml", source: "$kind: collection\nname: Warnings\n" },
        {
          relativePath: "A.request.yaml",
          source: `
$kind: http-request
name: A
url: https://example.test
method: GET
certificate: PRIVATE_CERT_MUST_NOT_LEAK
body:
  type: formdata
  content: ignored
auth:
  type: oauth2
  credentials: []
`,
        },
        {
          relativePath: ".resources/examples/A.example.yaml",
          source: "$kind: http-example\nname: Example\n",
        },
      ],
    });

    expect(result.document.items).toHaveLength(1);
    expect(result.warnings).toEqual(
      expect.arrayContaining([
        expect.stringContaining("example"),
        expect.stringContaining("certificate"),
        expect.stringContaining("formdata"),
        expect.stringContaining("oauth2"),
      ]),
    );
    expect(JSON.stringify(result.warnings)).not.toContain("PRIVATE_CERT_MUST_NOT_LEAK");
  });

  it("ignores relative paths that escape the collection root", () => {
    const result = convertPostmanNativeGitV3({
      files: [
        { relativePath: ".resources/definition.yaml", source: "$kind: collection\nname: Safe\n" },
        {
          relativePath: "../outside.request.yaml",
          source: "$kind: http-request\nname: Outside\nurl: https://example.test\nmethod: GET\n",
        },
      ],
    });

    expect(result.document.items).toEqual([]);
    expect(result.warnings.join(" ")).toContain("../outside.request.yaml");
  });

  it("keeps sibling request names unique when Postman repeats a display name", () => {
    const result = convertPostmanNativeGitV3({
      files: [
        { relativePath: ".resources/definition.yaml", source: "$kind: collection\nname: Dups\n" },
        {
          relativePath: "dup.request.yaml",
          source: "$kind: http-request\nname: Dup\nurl: https://example.test/0\nmethod: GET\n",
        },
        {
          relativePath: "dup-1.request.yaml",
          source: "$kind: http-request\nname: Dup\nurl: https://example.test/1\nmethod: GET\n",
        },
        {
          relativePath: "dup-2.request.yaml",
          source: "$kind: http-request\nname: Dup\nurl: https://example.test/2\nmethod: GET\n",
        },
      ],
    });

    const names = result.document.items.map((item) => item.info.name);
    expect(names).toEqual(["Dup", "Dup (2)", "Dup (3)"]);
    expect(new Set(names).size).toBe(3);
    expect(
      result.warnings.filter((warning) => warning.includes("同级项目名称重复")),
    ).toHaveLength(2);
  });
});
