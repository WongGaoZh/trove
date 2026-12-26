import { isJsonNumber, parseJsonPreservingNumbers } from "./jsonFormat";

export interface AssertionResponse {
  status: number;
  headers: [string, string][];
  body: string;
  truncated?: boolean;
}

export interface AssertionResult {
  expression: string;
  passed: boolean;
  message: string;
}

function valueAt(root: unknown, path: string): unknown {
  return path.split(".").reduce<unknown>((current, segment) => {
    if (current === null || current === undefined) return undefined;
    if (segment === "length" && (Array.isArray(current) || typeof current === "string")) return current.length;
    if (typeof current !== "object" || isJsonNumber(current) || !Object.prototype.hasOwnProperty.call(current, segment)) return undefined;
    return (current as Record<string, unknown>)[segment];
  }, root);
}

function normalizeValue(value: string): string {
  const trimmed = value.trim();
  if ((trimmed.startsWith('"') && trimmed.endsWith('"')) || (trimmed.startsWith("'") && trimmed.endsWith("'"))) {
    return trimmed.slice(1, -1);
  }
  return trimmed;
}

function readActual(expression: string, response: AssertionResponse): unknown {
  if (expression === "status") return response.status;
  const header = expression.match(/^header\.(.+)$/i);
  if (header) {
    return response.headers.find(([name]) => name.toLowerCase() === header[1].toLowerCase())?.[1];
  }
  let body: unknown;
  try { body = parseJsonPreservingNumbers(response.body); } catch { body = response.body; }
  if (expression === "body") return body;
  if (expression.startsWith("body.")) return valueAt(body, expression.slice(5));
  return undefined;
}

interface Decimal {
  negative: boolean;
  digits: string;
  magnitude: bigint;
}

function decimal(value: string): Decimal | null {
  const match = value.match(/^(-?)(\d+)(?:\.(\d+))?(?:[eE]([+-]?\d+))?$/);
  if (!match || (match[4]?.length ?? 0) > 1000) return null;
  const fraction = match[3] ?? "";
  const digits = (match[2] + fraction).replace(/^0+/, "");
  if (!digits) return { negative: false, digits: "0", magnitude: 0n };
  return {
    negative: match[1] === "-",
    digits,
    magnitude: BigInt(digits.length) + BigInt(match[4] ?? "0") - BigInt(fraction.length),
  };
}

function compareNumbers(left: string, right: string): number | null {
  const a = decimal(left);
  const b = decimal(right);
  if (!a || !b) return null;
  if (a.digits === "0" || b.digits === "0") {
    if (a.digits === b.digits) return 0;
    return a.digits === "0" ? (b.negative ? 1 : -1) : (a.negative ? -1 : 1);
  }
  if (a.negative !== b.negative) return a.negative ? -1 : 1;
  const width = Math.max(a.digits.length, b.digits.length);
  const leftDigits = a.digits.padEnd(width, "0");
  const rightDigits = b.digits.padEnd(width, "0");
  const comparison = a.magnitude < b.magnitude ? -1 : a.magnitude > b.magnitude ? 1
    : leftDigits < rightDigits ? -1 : leftDigits > rightDigits ? 1 : 0;
  return a.negative ? -comparison : comparison;
}

export function evaluateAssertions(source: string, response: AssertionResponse | null): AssertionResult[] {
  if (!response) return [];
  return source.split("\n").map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#") && !line.startsWith("//"))
    .map((expression) => {
      const match = expression.match(/^([\w.-]+)\s*(==|!=|contains|>=|<=|>|<)\s*(.+)$/);
      if (!match) return { expression, passed: false, message: "无法解析断言" };
      const [, left, operator, rawExpected] = match;
      if (response.truncated && (left === "body" || left.startsWith("body."))) {
        return { expression, passed: false, message: "响应正文已截断，无法判断断言" };
      }
      const actual = readActual(left, response);
      if (actual === undefined) return { expression, passed: false, message: "字段不存在" };
      const actualText = isJsonNumber(actual) ? actual.raw : String(actual);
      const expectedText = normalizeValue(rawExpected);
      const quoted = /^["']/.test(rawExpected.trim());
      const comparison = quoted ? null : compareNumbers(actualText, expectedText);
      let passed = false;
      const equal = actual === null ? !quoted && expectedText === "null"
        : !quoted && expectedText === "null" ? false
        : comparison !== null ? comparison === 0 : actualText === expectedText;
      if (operator === "==") passed = equal;
      else if (operator === "!=") passed = !equal;
      else if (operator === "contains") passed = actualText.includes(expectedText);
      else if (comparison !== null) {
        passed = operator === ">" ? comparison > 0 : operator === "<" ? comparison < 0
          : operator === ">=" ? comparison >= 0 : comparison <= 0;
      }
      return {
        expression,
        passed,
        message: passed ? actualText : `实际值 ${actualText}，期望 ${operator} ${expectedText}`,
      };
    });
}
