import { describe, expect, it } from "vitest";
import { variableTokenAt } from "./variableToken";

describe("variableTokenAt", () => {
  const url = "{{base-url}}:{{server-port}}/cm-community-service";

  it("returns the variable whose braces contain the offset", () => {
    expect(variableTokenAt(url, 0)).toEqual({
      name: "base-url",
      start: 0,
      end: 12,
    });
    expect(variableTokenAt(url, 5)?.name).toBe("base-url");
    expect(variableTokenAt(url, 14)?.name).toBe("server-port");
    expect(variableTokenAt(url, url.length - 1)).toBeNull();
  });

  it("trims spaces inside the braces", () => {
    expect(variableTokenAt("x {{ base-url }} y", 5)).toMatchObject({
      name: "base-url",
    });
  });

  it("ignores empty braces, plain text and out-of-range offsets", () => {
    expect(variableTokenAt("{{ }}", 2)).toBeNull();
    expect(variableTokenAt("plain text", 3)).toBeNull();
    expect(variableTokenAt(url, -1)).toBeNull();
    expect(variableTokenAt(url, url.length)).toBeNull();
  });
});
