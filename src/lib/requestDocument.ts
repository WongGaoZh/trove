import {
  isMap,
  isSeq,
  parseDocument,
  type Document,
  type YAMLError,
  type YAMLMap,
  type YAMLSeq,
} from "yaml";

export interface RequestDocumentHeader {
  name: string;
  value: string;
  disabled: boolean;
}

export interface RequestDocumentParam {
  name: string;
  value: string;
  kind?: string | null;
  disabled: boolean;
}

export interface RequestDocumentBody {
  type: string;
  data: string;
}

export interface RequestDocumentInput {
  method: string;
  url: string;
  headers: RequestDocumentHeader[];
  params: RequestDocumentParam[];
  /** `null` keeps an unsupported body exactly as it is in the source. */
  body: RequestDocumentBody | null;
  /** `null` keeps the script stage exactly as it is in the source. */
  beforeScript: string | null;
  /** `null` keeps the script stage exactly as it is in the source. */
  afterScript: string | null;
  assertions?: string;
}

const SUPPORTED_FORM_BODY_TYPES = [
  "json",
  "text",
  "form-urlencoded",
  "multipart-form",
  "file",
];

export class RequestDocumentError extends Error {
  readonly line: number;
  readonly column: number;

  constructor(message: string, line: number, column: number) {
    super(message);
    this.name = "RequestDocumentError";
    this.line = line;
    this.column = column;
  }
}

function parse(source: string): Document {
  try {
    const document = parseDocument(source, { keepSourceTokens: true });
    if (document.errors.length > 0) {
      throw toRequestDocumentError(document.errors[0]);
    }
    return document;
  } catch (error) {
    if (error instanceof RequestDocumentError) {
      throw error;
    }
    throw new RequestDocumentError(
      error instanceof Error ? error.message : String(error),
      1,
      1,
    );
  }
}

function toRequestDocumentError(error: YAMLError): RequestDocumentError {
  const position = error.linePos?.[0];
  return new RequestDocumentError(
    error.message,
    position?.line ?? 1,
    position?.col ?? 1,
  );
}

/**
 * Update the request fields that the form editors own.
 *
 * The YAML Document API keeps unrelated fields, comments and the formatting of
 * untouched nodes. Only `http`, `runtime.scripts` and the body are touched.
 * Callers must not write the original source when this throws.
 */
export function updateRequestDocument(
  source: string,
  input: RequestDocumentInput,
): string {
  const document = parse(source);
  const method = input.method.trim();
  const url = input.url.trim();
  if (!method) {
    throw new RequestDocumentError("请求方法不能为空", 1, 1);
  }
  if (!url) {
    throw new RequestDocumentError("URL 不能为空", 1, 1);
  }

  try {
    if (document.getIn(["http", "method"]) !== method) {
      document.setIn(["http", "method"], method);
    }
    if (document.getIn(["http", "url"]) !== url) {
      document.setIn(["http", "url"], url);
    }
    updateMappingRows(document, ["http", "headers"], headerRows(input.headers));
    updateParams(document, input.params);
    updateBody(document, input.body);
    updateScripts(document, input.beforeScript, input.afterScript);
    updateAssertions(document, input.assertions);

    const output = document.toString({ lineWidth: 0, minContentWidth: 0 });
    // Never return text that the same parser cannot read back.
    parse(output);
    return output;
  } catch (error) {
    if (error instanceof RequestDocumentError) throw error;
    throw new RequestDocumentError(
      error instanceof Error ? error.message : String(error),
      1,
      1,
    );
  }
}

export type RowValue =
  | string
  | number
  | boolean
  | Record<string, string>
  | undefined;
export type Row = Record<string, RowValue>;

function headerRows(headers: RequestDocumentHeader[]): Row[] {
  return headers.map((header) => ({
    name: header.name,
    value: header.value,
    disabled: header.disabled,
  }));
}

function updateParams(document: Document, params: RequestDocumentParam[]): void {
  const existing = document.getIn(["http", "params"], true);
  const existingCount = isSeq(existing) ? existing.items.length : 0;
  const rows: Row[] = params.map((param, index) => ({
    name: param.name,
    value: param.value,
    // New query params need a type; existing entries keep whatever they had.
    ...(param.kind === "path"
      ? { type: "path" }
      : index >= existingCount
        ? { type: "query" }
        : {}),
    disabled: param.disabled,
  }));
  updateMappingRows(document, ["http", "params"], rows);
}

export function updateMappingRows(
  document: Document,
  path: string[],
  rows: Row[],
): void {
  if (rows.length === 0) {
    document.deleteIn(path);
    return;
  }

  const existing = document.getIn(path, true);
  if (existing === undefined) {
    document.setIn(path, rows.map(cleanRow));
    return;
  }
  if (!isSeq(existing)) {
    throw new RequestDocumentError(
      `${path.join(".")} 不是列表，无法从表单保存`,
      1,
      1,
    );
  }

  const sequence = existing as YAMLSeq;
  for (let index = 0; index < rows.length; index += 1) {
    const row = rows[index];
    const item = sequence.items[index];
    if (isMap(item)) {
      const map = item as YAMLMap;
      for (const [key, value] of Object.entries(row)) {
        if ((key === "disabled" || key === "secret") && value === false) {
          // Keep an existing `false` as written; only remove an explicit `true`.
          if (map.get(key) === true) map.delete(key);
          continue;
        }
        if (value === undefined) {
          if (map.has(key)) map.delete(key);
          continue;
        }
        if (sameValue(map.get(key), value)) continue;
        map.set(key, value);
      }
    } else if (item === undefined) {
      sequence.items.push(document.createNode(cleanRow(row)));
    } else {
      throw new RequestDocumentError(
        `${path.join(".")} 的第 ${index + 1} 项不是对象，无法从表单保存`,
        1,
        1,
      );
    }
  }
  if (sequence.items.length > rows.length) {
    sequence.items.splice(rows.length);
  }
}

function cleanRow(row: Row): Record<string, Exclude<RowValue, undefined>> {
  const result: Record<string, Exclude<RowValue, undefined>> = {};
  for (const [key, value] of Object.entries(row)) {
    if (value === undefined) continue;
    if (key === "disabled" && value === false) continue;
    if (key === "secret" && value === false) continue;
    result[key] = value;
  }
  return result;
}

function sameValue(left: unknown, right: unknown): boolean {
  if (left === right) return true;
  if (left === undefined || right === undefined) return false;
  return JSON.stringify(left) === JSON.stringify(right);
}

function updateBody(
  document: Document,
  body: RequestDocumentBody | null,
): void {
  if (body === null) return;
  if (body.type === "none") {
    document.deleteIn(["http", "body"]);
    return;
  }
  if (!SUPPORTED_FORM_BODY_TYPES.includes(body.type)) {
    throw new RequestDocumentError(
      `请求体类型 ${body.type} 不能从表单保存`,
      1,
      1,
    );
  }

  const existing = document.getIn(["http", "body"], true);
  if (existing !== undefined && !isMap(existing)) {
    throw new RequestDocumentError(
      "http.body 不是对象，无法从表单保存",
      1,
      1,
    );
  }

  const data =
    body.type === "form-urlencoded" ||
    body.type === "multipart-form" ||
    body.type === "file"
      ? parseBodyArray(body.data)
      : body.data;

  if (document.getIn(["http", "body", "type"]) !== body.type) {
    document.setIn(["http", "body", "type"], body.type);
  }
  if (!sameValue(document.getIn(["http", "body", "data"]), data)) {
    document.setIn(["http", "body", "data"], data);
  }
}

function updateAssertions(document: Document, source?: string): void {
  if (source === undefined) return;
  const rows = source
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
  if (!rows.length) {
    document.deleteIn(["runtime", "assertions"]);
    return;
  }
  document.setIn(["runtime", "assertions"], rows);
}

function parseBodyArray(source: string): unknown[] {
  let value: unknown;
  try {
    value = JSON.parse(source);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    throw new RequestDocumentError(`请求体 JSON 无效: ${message}`, 1, 1);
  }
  if (!Array.isArray(value)) {
    throw new RequestDocumentError("表单或文件请求体必须是 JSON 数组", 1, 1);
  }
  return value;
}

function updateScripts(
  document: Document,
  beforeScript: string | null,
  afterScript: string | null,
): void {
  if (beforeScript === null && afterScript === null) return;

  const path = ["runtime", "scripts"];
  const existing = document.getIn(path, true);
  if (existing !== undefined && !isSeq(existing)) {
    throw new RequestDocumentError(
      "runtime.scripts 不是列表，无法从表单保存",
      1,
      1,
    );
  }

  const before = normalizeScript(beforeScript);
  const after = normalizeScript(afterScript);
  if (existing === undefined) {
    const scripts: Array<{ type: string; code: string }> = [];
    if (before) scripts.push({ type: "before-request", code: before });
    if (after) scripts.push({ type: "after-response", code: after });
    if (scripts.length > 0) document.setIn(path, scripts);
    return;
  }

  const sequence = existing as YAMLSeq;
  const stageIndexes = new Map<string, number[]>();
  sequence.items.forEach((item, index) => {
    if (!isMap(item)) return;
    const type = (item as YAMLMap).get("type");
    if (typeof type !== "string") return;
    const indexes = stageIndexes.get(type) ?? [];
    indexes.push(index);
    stageIndexes.set(type, indexes);
  });

  const beforeIndexes = stageIndexes.get("before-request") ?? [];
  const afterIndexes = stageIndexes.get("after-response") ?? [];
  const removed = new Set<number>();

  const insertBefore = updateScriptStage(
    sequence,
    beforeIndexes,
    before,
    removed,
  );
  const insertAfter = updateScriptStage(
    sequence,
    afterIndexes,
    after,
    removed,
  );

  const remaining = sequence.items.filter((_, index) => !removed.has(index));
  if (insertBefore) {
    remaining.unshift(
      document.createNode({ type: "before-request", code: before }),
    );
  }
  if (insertAfter) {
    remaining.push(
      document.createNode({ type: "after-response", code: after }),
    );
  }

  if (remaining.length === 0) {
    document.deleteIn(path);
    const runtime = document.getIn(["runtime"], true);
    if (isMap(runtime) && runtime.items.length === 0) {
      document.deleteIn(["runtime"]);
    }
  } else {
    sequence.items = remaining;
  }
}

/**
 * `null` means "leave this stage alone"; an empty string means "remove it".
 */
function normalizeScript(script: string | null): string | null {
  if (script === null) return null;
  return script.trim() ? script : "";
}

function updateScriptStage(
  sequence: YAMLSeq,
  indexes: number[],
  code: string | null,
  removed: Set<number>,
): boolean {
  if (code === null) return false;
  if (code === "") {
    for (const index of indexes) removed.add(index);
    return false;
  }
  if (indexes.length === 0) return true;

  const first = sequence.items[indexes[0]];
  if (!isMap(first)) {
    throw new RequestDocumentError(
      "runtime.scripts 中存在非对象项，无法从表单保存",
      1,
      1,
    );
  }
  const map = first as YAMLMap;
  if (!sameValue(map.get("code"), code)) {
    map.set("code", code);
  }
  for (const index of indexes.slice(1)) removed.add(index);
  return false;
}

/**
 * Update a request name through the YAML Document API.
 *
 * The returned text is only produced after the source and the result both
 * parse cleanly. Callers must not write the original source when this throws.
 */
export function updateRequestName(source: string, name: string): string {
  const document = parse(source);
  document.setIn(["info", "name"], name);
  const output = document.toString({ lineWidth: 0, minContentWidth: 0 });

  // Never return text that the same parser cannot read back.
  parse(output);
  return output;
}
