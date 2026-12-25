/** A JSON number whose original spelling cannot safely pass through a JS number. */
export class JsonNumber {
  constructor(readonly raw: string) {}
}

export function isJsonNumber(value: unknown): value is JsonNumber {
  return value instanceof JsonNumber;
}

function unusedPrefix(source: string): string {
  let prefix = "__TROVE_NUMBER_";
  while (source.includes(prefix)) prefix += "_";
  return prefix;
}

export function parseJsonPreservingNumbers(source: string): unknown {
  // Validate the original syntax before replacing numeric tokens.
  JSON.parse(source);
  // Decode string tokens when choosing the marker so escaped strings cannot collide.
  const strings = source.match(/"(?:\\.|[^"\\])*"/g) ?? [];
  const decoded = strings.map((token) => JSON.parse(token) as string).join("\n");
  const prefix = unusedPrefix(decoded);
  const numbers: string[] = [];
  let protectedSource = "";
  let index = 0;
  while (index < source.length) {
    if (source[index] === '"') {
      const start = index++;
      while (index < source.length) {
        if (source[index] === "\\") index += 2;
        else if (source[index++] === '"') break;
      }
      protectedSource += source.slice(start, index);
      continue;
    }
    const token = /[\d-]/.test(source[index])
      ? source.slice(index).match(/^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/)?.[0]
      : undefined;
    if (token) {
      const digits = token.split(/[eE]/)[0].replace(/\D/g, "");
      if (digits.length > 15 || /[eE]/.test(token)) {
        protectedSource += JSON.stringify(prefix + (numbers.push(token) - 1));
      } else {
        protectedSource += token;
      }
      index += token.length;
    } else {
      protectedSource += source[index++];
    }
  }
  return JSON.parse(protectedSource, (_key: string, value: unknown) => {
    if (typeof value !== "string" || !value.startsWith(prefix)) return value;
    const raw = numbers[Number(value.slice(prefix.length))];
    return raw === undefined ? value : new JsonNumber(raw);
  }) as unknown;
}

export function stringifyJsonPreservingNumbers(value: unknown, space?: number): string {
  const prefix = unusedPrefix(JSON.stringify(value) ?? "");
  const numbers: string[] = [];
  const source = JSON.stringify(value, (_key: string, item: unknown) => {
    if (!isJsonNumber(item)) return item;
    return prefix + (numbers.push(item.raw) - 1);
  }, space);
  return source?.replace(new RegExp(`"${prefix}(\\d+)"`, "g"),
    (match, index: string) => numbers[Number(index)] ?? match) ?? "";
}

export function formatJsonPreservingNumbers(source: string): string {
  return stringifyJsonPreservingNumbers(parseJsonPreservingNumbers(source), 2);
}

export function tryFormatJsonPreservingNumbers(source: string): string {
  try {
    return formatJsonPreservingNumbers(source);
  } catch {
    return source;
  }
}

type JsonPathToken = string | number | "*";

function quotedSelector(path: string, start: number): { key: string; next: number } | null {
  const quote = path[start];
  if (quote !== '"' && quote !== "'") return null;
  let key = "";
  let index = start + 1;
  while (index < path.length) {
    const character = path[index++];
    if (character === quote) {
      while (/\s/.test(path[index] ?? "") && index < path.length) index++;
      return path[index] === "]" ? { key, next: index + 1 } : null;
    }
    if (character === "\\") {
      if (index >= path.length) return null;
      const escaped = path[index++];
      if (escaped === "u") {
        const hex = path.slice(index, index + 4);
        if (!/^[\da-fA-F]{4}$/.test(hex)) return null;
        key += String.fromCharCode(parseInt(hex, 16));
        index += 4;
      } else {
        const escapes: Record<string, string> = { '"': '"', "'": "'", "\\": "\\", "/": "/", b: "\b", f: "\f", n: "\n", r: "\r", t: "\t" };
        if (!(escaped in escapes)) return null;
        key += escapes[escaped];
      }
    } else {
      key += character;
    }
  }
  return null;
}

function parseJsonPath(path: string): JsonPathToken[] | null {
  const trimmed = path.trim();
  if (!trimmed || trimmed === "$") return [];
  if (!trimmed.startsWith("$")) return null;
  const tokens: JsonPathToken[] = [];
  let index = 1;
  while (index < trimmed.length) {
    if (trimmed[index] === ".") {
      index += 1;
      const match = trimmed.slice(index).match(/^(?:\*|[A-Za-z_$][\w$-]*)/);
      if (!match) return null;
      tokens.push(match[0]);
      index += match[0].length;
      continue;
    }
    if (trimmed[index] === "[") {
      let start = index + 1;
      while (start < trimmed.length && /\s/.test(trimmed[start])) start++;
      if (trimmed[start] === '"' || trimmed[start] === "'") {
        const selector = quotedSelector(trimmed, start);
        if (!selector) return null;
        tokens.push(selector.key);
        index = selector.next;
        continue;
      }
      const end = trimmed.indexOf("]", index + 1);
      if (end < 0) return null;
      const token = trimmed.slice(index + 1, end).trim();
      if (token === "*") tokens.push("*");
      else if (/^\d+$/.test(token)) tokens.push(Number(token));
      else return null;
      index = end + 1;
      continue;
    }
    return null;
  }
  return tokens;
}

function selectJsonPath(value: unknown, tokens: JsonPathToken[], index = 0): unknown {
  if (index >= tokens.length) return value;
  const token = tokens[index];
  if (value === null || typeof value !== "object" || isJsonNumber(value)) return undefined;
  if (token === "*") {
    const values = Array.isArray(value) ? value : Object.values(value);
    return values.map((item) => selectJsonPath(item, tokens, index + 1)).filter((item) => item !== undefined);
  }
  if (Array.isArray(value) && typeof token === "number") {
    return selectJsonPath(value[token], tokens, index + 1);
  }
  if (typeof token === "string" && Object.prototype.hasOwnProperty.call(value, token)) {
    return selectJsonPath((value as Record<string, unknown>)[token], tokens, index + 1);
  }
  return undefined;
}

export function filterJsonPath(source: string, path: string): string {
  const tokens = parseJsonPath(path);
  if (!tokens) throw new Error("JSONPath 格式无效");
  const selected = selectJsonPath(parseJsonPreservingNumbers(source), tokens);
  if (selected === undefined) throw new Error("JSONPath 没有匹配结果");
  return stringifyJsonPreservingNumbers(selected);
}
