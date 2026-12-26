import { describe, expect, it } from "vitest";
import { parse } from "yaml";
import {
  ConfigDocumentError,
  updateCollectionConfig,
  updateEnvironmentDocument,
  updateRequestConfig,
} from "./configDocument";
import {
  authModelFromValue,
  settingsModelFromValue,
  type VariableRow,
} from "./configModels";

describe("updateRequestConfig", () => {
  const SOURCE = `info:
  name: Demo
http:
  method: GET
  url: https://example.com
  auth:
    type: bearer
    token: old
settings:
  timeout: 30
  custom: keep
runtime:
  variables:
    - name: requestVar
      value: old
docs: old docs
`;

  it("updates auth, variables, settings and docs while keeping unknown settings", () => {
    const output = updateRequestConfig(SOURCE, {
      auth: authModelFromValue({ type: "basic", username: "u", password: "p" }),
      variables: [
        { name: "requestVar", value: "new", type: "string", secret: false, disabled: false },
      ],
      settings: settingsModelFromValue({
        timeout: 0,
        followRedirects: false,
        maxRedirects: 5,
        forwardAuthorizationHeader: true,
      }),
      docs: "new docs",
    });

    const after = parse(output);
    expect(after.http.auth).toEqual({
      type: "basic",
      username: "u",
      password: "p",
    });
    expect(after.runtime.variables).toEqual([
      { name: "requestVar", value: "new" },
    ]);
    expect(after.settings).toEqual({
      timeout: 0,
      custom: "keep",
      followRedirects: false,
      maxRedirects: 5,
      forwardAuthorizationHeader: true,
    });
    expect(after.docs).toBe("new docs");
  });

  it("removes auth, variables and docs when cleared", () => {
    const output = updateRequestConfig(SOURCE, {
      auth: authModelFromValue(null),
      variables: [],
      settings: settingsModelFromValue({}),
      docs: "",
    });

    const after = parse(output);
    expect(after.http).not.toHaveProperty("auth");
    expect(after.runtime).not.toHaveProperty("variables");
    expect(after).not.toHaveProperty("docs");
    expect(after.settings).toEqual({ custom: "keep" });
  });

  it("keeps a secret variable's existing value when the editor leaves it blank", () => {
    const source = `http:
  method: GET
  url: https://example.com
runtime:
  variables:
    - name: token
      value: keep-me
      secret: true
`;
    const variables: VariableRow[] = [
      { name: "token", value: "", type: "string", secret: true, disabled: false },
    ];

    const output = updateRequestConfig(source, { variables });
    expect(parse(output).runtime.variables).toEqual([
      { name: "token", value: "keep-me" },
    ]);
  });

  it("rejects invalid custom auth JSON", () => {
    expect(() =>
      updateRequestConfig(SOURCE, {
        auth: {
          type: "custom",
          username: "",
          password: "",
          token: "",
          key: "",
          value: "",
          placement: "header",
          tokenConfigId: "",
          oauthFlow: "client_credentials",
          tokenSource: "access_token",
          tokenPlacement: "header",
          tokenHeader: "Authorization",
          tokenQuery: "access_token",
          raw: "[",
        },
      }),
    ).toThrow(ConfigDocumentError);
  });
});

describe("updateCollectionConfig", () => {
  it("updates collection defaults under request and keeps unrelated fields", () => {
    const source = `opencollection: 1.0.0
info:
  name: Demo
request:
  headers:
    - name: X-Old
      value: old
      description: keep
  variables:
    - name: base
      value: old
  auth: inherit
config:
  environments: []
`;
    const output = updateCollectionConfig(source, {
      headers: [{ name: "X-New", value: "1", disabled: false }],
      variables: [
        { name: "base", value: "new", type: "string", secret: false, disabled: false },
      ],
      auth: authModelFromValue({ type: "bearer", token: "t" }),
      settings: settingsModelFromValue({ timeout: 1000 }),
    });

    const after = parse(output);
    expect(after.request.headers).toEqual([
      { name: "X-New", value: "1", description: "keep" },
    ]);
    expect(after.request.variables).toEqual([{ name: "base", value: "new" }]);
    expect(after.request.auth).toEqual({ type: "bearer", token: "t" });
    expect(after.request.settings).toEqual({ http: { timeout: 1000 } });
    expect(after.config).toEqual({ environments: [] });
  });
});

describe("updateEnvironmentDocument", () => {
  it("renames the environment and updates variables", () => {
    const source = `name: dev
variables:
  - name: base
    value: old
`;
    const output = updateEnvironmentDocument(source, {
      name: "staging",
      variables: [
        { name: "base", value: "new", type: "string", secret: false, disabled: false },
        { name: "count", value: "2", type: "number", secret: false, disabled: false },
      ],
    });

    expect(parse(output)).toEqual({
      name: "staging",
      variables: [
        { name: "base", value: "new" },
        { name: "count", value: { type: "number", data: "2" } },
      ],
    });
  });
});
