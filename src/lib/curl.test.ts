import { describe, expect, it } from "vitest";
import { buildCurlCommand, type CurlRequestDraft } from "./curl";

describe("buildCurlCommand", () => {
  it("builds a command from the method, URL, enabled headers, and body", () => {
    const draft: CurlRequestDraft = {
      method: "POST",
      url: "https://example.test/items",
      headers: [
        { name: "Content-Type", value: "application/json", disabled: false },
        { name: "X-Trace", value: "ignored", disabled: true },
      ],
      body: '{"name":"Trove"}',
    };

    expect(buildCurlCommand(draft)).toBe(
      "curl --request POST --url 'https://example.test/items' --header 'Content-Type: application/json' --data '{\"name\":\"Trove\"}'",
    );
  });

  it("quotes single quotes safely in shell arguments", () => {
    expect(
      buildCurlCommand({
        method: "GET",
        url: "https://example.test/search?q=it's",
        headers: [{ name: "X-Note", value: "it's fine", disabled: false }],
        body: "it's a body",
      }),
    ).toBe(
      "curl --request GET --url 'https://example.test/search?q=it'\"'\"'s' --header 'X-Note: it'\"'\"'s fine' --data 'it'\"'\"'s a body'",
    );
  });

  it("omits disabled and blank headers and an empty body", () => {
    expect(
      buildCurlCommand({
        method: "GET",
        url: "https://example.test",
        headers: [
          { name: "", value: "ignored", disabled: false },
          { name: "X-Disabled", value: "ignored", disabled: true },
        ],
        body: "",
      }),
    ).toBe("curl --request GET --url 'https://example.test'");
  });
});
