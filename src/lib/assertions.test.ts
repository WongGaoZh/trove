import { describe, expect, it } from "vitest";
import { evaluateAssertions } from "./assertions";

describe("evaluateAssertions", () => {
  it("compares quoted values as text and rejects missing fields", () => {
    const results = evaluateAssertions(
      'body.code == "001"\nbody.missing == null\nbody.missing != 1\nbody.nil == null',
      { status: 200, headers: [], body: '{"code":"1","nil":null}' },
    );
    expect(results.map((result) => result.passed)).toEqual([false, false, false, true]);
  });

  it("does not pass body assertions for a truncated response", () => {
    const results = evaluateAssertions("status == 200\nbody.id == 1", {
      status: 200, headers: [], body: '{"id":1}', truncated: true,
    });
    expect(results.map((result) => result.passed)).toEqual([true, false]);
  });
  it("supports inclusive comparisons and distinguishes adjacent large integers", () => {
    const results = evaluateAssertions(
      "status >= 200\nstatus <= 200\nbody.id == 9007199254740993\nbody.id > 9007199254740992",
      { status: 200, headers: [], body: '{"id":9007199254740993}' },
    );
    expect(results.map((result) => result.passed)).toEqual([true, true, true, true]);
    expect(evaluateAssertions("body.id == 9007199254740992", {
      status: 200, headers: [], body: '{"id":9007199254740993}',
    })[0].passed).toBe(false);
  });
  it("evaluates status, headers, body paths and length", () => {
    const results = evaluateAssertions(
      "status == 200\nheader.Content-Type contains json\nbody.data.items.length > 0",
      { status: 200, headers: [["Content-Type", "application/json"]], body: '{"data":{"items":[1]}}' },
    );
    expect(results).toHaveLength(3);
    expect(results.every((result) => result.passed)).toBe(true);
  });
});
