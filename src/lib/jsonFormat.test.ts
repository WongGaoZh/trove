import { describe, expect, it } from "vitest";
import {
  filterJsonPath,
  formatJsonPreservingNumbers,
  parseJsonPreservingNumbers,
  stringifyJsonPreservingNumbers,
  tryFormatJsonPreservingNumbers,
} from "./jsonFormat";

describe("jsonFormat", () => {
  it("preserves numeric literals through JSONPath and serialization", () => {
    const source = '{"items":[{"id":9007199254740993},{"id":9007199254740992}]}';
    expect(filterJsonPath(source, "$.items[*].id")).toBe("[9007199254740993,9007199254740992]");
    expect(stringifyJsonPreservingNumbers(parseJsonPreservingNumbers(source))).toBe(source);
  });

  it("keeps strings resembling numeric markers intact", () => {
    const source = '{"value":"__TROVE_NUMBER_0","id":9007199254740993}';
    expect(stringifyJsonPreservingNumbers(parseJsonPreservingNumbers(source))).toBe(source);
  });

  it("selects keys containing brackets and escaped quotes", () => {
    expect(filterJsonPath('{"a]b":{"x\\"y":9007199254740993}}', '$["a]b"]["x\\"y"]'))
      .toBe("9007199254740993");
  });
  it("formats JSON while preserving long integer literals", () => {
    expect(formatJsonPreservingNumbers('{"id":1736184243098437392}')).toContain(
      "1736184243098437392",
    );
  });

  it("leaves invalid JSON untouched for preview formatting", () => {
    expect(tryFormatJsonPreservingNumbers("{broken")).toBe("{broken");
  });

  it("supports object, array, and wildcard JSONPath selectors", () => {
    const source = '{"data":{"items":[{"id":1},{"id":2}]}}';
    expect(filterJsonPath(source, "$.data.items[1].id")).toBe("2");
    expect(filterJsonPath(source, "$.data.items[*].id")).toBe("[1,2]");
  });
});
