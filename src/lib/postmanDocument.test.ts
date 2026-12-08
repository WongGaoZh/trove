import { describe, expect, it } from "vitest";
import {
  convertOpenCollectionToPostman,
  convertPostmanToOpenCollection,
} from "./postmanDocument";

describe("convertPostmanToOpenCollection", () => {
  it("converts folders and HTTP requests into bundled OpenCollection data", () => {
    const result = convertPostmanToOpenCollection({
      info: { name: "Demo" },
      item: [
        {
          name: "Users",
          item: [
            {
              name: "List",
              request: {
                method: "GET",
                header: [{ key: "X-Trace", value: "1" }],
                url: {
                  raw: "https://example.test/users?active=true",
                  query: [{ key: "active", value: "true" }],
                },
              },
            },
          ],
        },
      ],
    });

    expect(result.warnings).toEqual([]);
    expect(result.document).toEqual({
      opencollection: "1.0.0",
      info: { name: "Demo" },
      bundled: true,
      items: [
        {
          info: { name: "Users", type: "folder" },
          items: [
            {
              info: { name: "List", type: "http" },
              http: {
                method: "GET",
                url: "https://example.test/users?active=true",
                headers: [{ name: "X-Trace", value: "1" }],
                params: [{ name: "active", value: "true", type: "query" }],
              },
            },
          ],
        },
      ],
    });
  });

  it("maps raw body and basic/bearer auth while warning on unknown fields", () => {
    const result = convertPostmanToOpenCollection({
      info: { name: "Auth" },
      item: [
        {
          name: "Basic",
          request: {
            method: "POST",
            url: "https://example.test/basic",
            body: { mode: "raw", raw: '{"ok":true}' },
            auth: {
              type: "basic",
              basic: [
                { key: "username", value: "alice" },
                { key: "password", value: "secret" },
              ],
            },
            certificate: { name: "ignored" },
          },
        },
        {
          name: "Bearer",
          request: {
            method: "GET",
            url: "https://example.test/bearer",
            auth: { type: "bearer", bearer: [{ key: "token", value: "abc" }] },
          },
        },
      ],
    });

    expect(result.document.items).toMatchObject([
      {
        info: { name: "Basic", type: "http" },
        http: {
          body: { type: "json", data: '{"ok":true}' },
          auth: { type: "basic", username: "alice", password: "secret" },
        },
      },
      {
        info: { name: "Bearer", type: "http" },
        http: { auth: { type: "bearer", token: "abc" } },
      },
    ]);
    expect(result.warnings).toContain("忽略未支持字段 item[0].request.certificate");
  });
});

describe("convertOpenCollectionToPostman", () => {
  it("exports folders, query, headers, raw body and supported auth", () => {
    const result = convertOpenCollectionToPostman({
      opencollection: "1.0.0",
      info: { name: "Demo" },
      items: [
        {
          info: { name: "Users", type: "folder" },
          items: [
            {
              info: { name: "Create", type: "http" },
              http: {
                method: "POST",
                url: "https://example.test/users",
                params: [{ name: "verbose", value: "true", type: "query" }],
                headers: [{ name: "Content-Type", value: "application/json" }],
                body: { type: "json", data: '{"name":"Trove"}' },
                auth: { type: "bearer", token: "abc" },
              },
            },
          ],
        },
      ],
    });

    expect(result.warnings).toEqual([]);
    expect(result.document).toEqual({
      info: {
        name: "Demo",
        schema:
          "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
      },
      item: [
        {
          name: "Users",
          item: [
            {
              name: "Create",
              request: {
                method: "POST",
                header: [{ key: "Content-Type", value: "application/json" }],
                url: {
                  raw: "https://example.test/users",
                  query: [{ key: "verbose", value: "true" }],
                },
                body: { mode: "raw", raw: '{"name":"Trove"}' },
                auth: { type: "bearer", bearer: [{ key: "token", value: "abc" }] },
              },
            },
          ],
        },
      ],
    });
  });
});
