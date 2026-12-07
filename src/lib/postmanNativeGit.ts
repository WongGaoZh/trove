import { parse } from "yaml";
import type {
  OpenCollectionAuth,
  OpenCollectionDocument,
  OpenCollectionFolder,
  OpenCollectionItem,
  OpenCollectionRequest,
  OpenCollectionRequestDefaults,
  OpenCollectionScript,
  OpenCollectionVariable,
} from "./postmanNativeTypes";

export interface PostmanNativeFile {
  relativePath: string;
  source: string;
}

export interface ConvertPostmanNativeGitV3Input {
  files: PostmanNativeFile[];
  environments?: PostmanNativeFile[];
}

export class PostmanNativeGitError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "PostmanNativeGitError";
  }
}

interface LocatedFile extends PostmanNativeFile {
  relativePath: string;
}

interface FolderNode {
  path: string;
  name: string;
  description?: string;
  request?: OpenCollectionRequestDefaults;
}

interface RequestNode {
  path: string;
  fallbackName: string;
  item: OpenCollectionRequest;
}

interface KeyValue {
  name: string;
  value: string;
  disabled?: true;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function stringValue(value: unknown): string | undefined {
  return typeof value === "string" ? value : undefined;
}

function scalarText(value: unknown): string | undefined {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (value === null) return "";
  return undefined;
}

function comparePaths(left: string, right: string): number {
  return left < right ? -1 : left > right ? 1 : 0;
}

function normalizeRelativePath(path: unknown): string | undefined {
  if (
    typeof path !== "string" ||
    path.length === 0 ||
    path.startsWith("/") ||
    /^[a-z]:/i.test(path) ||
    path.includes("\\")
  ) {
    return undefined;
  }
  const segments = path.split("/");
  if (
    segments.some(
      (segment) =>
        segment.length === 0 ||
        segment === "." ||
        segment === ".." ||
        /[\u0000-\u001f]/u.test(segment),
    )
  ) {
    return undefined;
  }
  return path;
}

function orderedFiles(
  files: PostmanNativeFile[],
  warnings: string[],
): LocatedFile[] {
  const grouped = new Map<string, LocatedFile[]>();
  for (const file of files) {
    const relativePath = normalizeRelativePath(file.relativePath);
    if (!relativePath) {
      warnings.push(`忽略集合根目录外或无效路径 ${String(file.relativePath)}`);
      continue;
    }
    if (typeof file.source !== "string") {
      warnings.push(`忽略无效文件内容 ${relativePath}`);
      continue;
    }
    const group = grouped.get(relativePath) ?? [];
    group.push({ relativePath, source: file.source });
    grouped.set(relativePath, group);
  }

  const result: LocatedFile[] = [];
  for (const [relativePath, matches] of grouped) {
    if (matches.length > 1) {
      warnings.push(`忽略重复文件路径 ${relativePath}`);
      continue;
    }
    result.push(matches[0]);
  }
  return result.sort((left, right) => comparePaths(left.relativePath, right.relativePath));
}

function parseMapping(file: LocatedFile): Record<string, unknown> {
  let value: unknown;
  try {
    value = parse(file.source) as unknown;
  } catch {
    throw new PostmanNativeGitError(`无法解析 Postman YAML：${file.relativePath}`);
  }
  if (!isRecord(value)) {
    throw new PostmanNativeGitError(`Postman YAML 根节点必须是对象：${file.relativePath}`);
  }
  return value;
}

function warnUnknownFields(
  value: Record<string, unknown>,
  known: readonly string[],
  path: string,
  warnings: string[],
): void {
  for (const key of Object.keys(value)) {
    if (!known.includes(key)) warnings.push(`忽略未支持字段 ${path}.${key}`);
  }
}

function isSafeName(value: string): boolean {
  return (
    value.length > 0 &&
    value !== "." &&
    value !== ".." &&
    !/[<>:"/\\|?*\u0000-\u001f]/u.test(value)
  );
}

function safePathName(value: string): string {
  const safe = value.replace(/[<>:"/\\|?*\u0000-\u001f]/gu, "_").trim();
  return isSafeName(safe) ? safe : "Imported";
}

function safeDisplayName(
  candidate: unknown,
  fallback: string,
  path: string,
  warnings: string[],
): string {
  if (candidate === undefined) return fallback;
  const value = stringValue(candidate)?.trim();
  if (value && isSafeName(value)) return value;
  warnings.push(`使用目录相对路径替代不安全名称 ${path}`);
  return fallback;
}

function basename(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

function parentPath(path: string): string {
  const index = path.lastIndexOf("/");
  return index < 0 ? "" : path.slice(0, index);
}

function pathName(path: string): string {
  return safePathName(basename(path));
}

function requestStem(path: string): string {
  return safePathName(basename(path).replace(/\.request\.ya?ml$/i, ""));
}

function environmentStem(path: string): string {
  return safePathName(basename(path).replace(/\.environment\.ya?ml$/i, ""));
}

function isExampleFile(path: string): boolean {
  return (
    path.split("/").includes("examples") ||
    /\.example\.ya?ml$/i.test(path)
  );
}

function variableEntries(
  value: unknown,
  path: string,
  warnings: string[],
): Array<{ entry: Record<string, unknown>; entryPath: string }> {
  if (Array.isArray(value)) {
    return value.flatMap((entry, index) => {
      if (!isRecord(entry)) {
        warnings.push(`忽略无效变量 ${path}[${index}]`);
        return [];
      }
      return [{ entry, entryPath: `${path}[${index}]` }];
    });
  }
  if (isRecord(value)) {
    return Object.entries(value).map(([key, rawValue]) => ({
      entry: isRecord(rawValue) ? { ...rawValue, key } : { key, value: rawValue },
      entryPath: `${path}.${key}`,
    }));
  }
  warnings.push(`忽略无效变量列表 ${path}`);
  return [];
}

function convertVariables(
  value: unknown,
  path: string,
  warnings: string[],
  allowSecret = false,
): OpenCollectionVariable[] {
  return variableEntries(value, path, warnings).flatMap(({ entry, entryPath }) => {
    if (!isRecord(entry) || typeof entry.key !== "string" || entry.key.trim() === "") {
      warnings.push(`忽略无效变量 ${entryPath}`);
      return [];
    }
    warnUnknownFields(
      entry,
      ["key", "value", "disabled", "enabled", "secret", "type", "description"],
      entryPath,
      warnings,
    );

    const secret = entry.secret === true || entry.type === "secret";
    const variable: OpenCollectionVariable = { name: entry.key };
    if (typeof entry.description === "string") variable.description = entry.description;
    if (!secret && typeof entry.type === "string") {
      warnings.push(`忽略未支持变量类型 ${entryPath}.type`);
    }
    if (secret) {
      if (allowSecret) variable.secret = true;
      else warnings.push(`集合或文件夹秘密变量无法写入 RequestDefaults，已省略 secret 标记 ${entryPath}`);
      if (entry.value !== undefined) warnings.push(`已省略秘密变量明文 ${entryPath}.value`);
    } else if (entry.value !== undefined) {
      const text = scalarText(entry.value);
      if (text === undefined) {
        warnings.push(`忽略无效变量值 ${entryPath}.value`);
      } else {
        variable.value = text;
      }
    }
    if (entry.disabled === true || entry.enabled === false) variable.disabled = true;
    return [variable];
  });
}

function credentialMap(
  value: unknown,
  path: string,
  warnings: string[],
): Map<string, string> {
  const result = new Map<string, string>();
  if (Array.isArray(value)) {
    value.forEach((entry, index) => {
      const entryPath = `${path}[${index}]`;
      if (!isRecord(entry) || typeof entry.key !== "string") {
        warnings.push(`忽略无效认证凭据 ${entryPath}`);
        return;
      }
      warnUnknownFields(entry, ["key", "value"], entryPath, warnings);
      const text = scalarText(entry.value);
      if (text === undefined) {
        warnings.push(`忽略无效认证凭据值 ${entryPath}.value`);
        return;
      }
      result.set(entry.key, text);
    });
    return result;
  }
  if (isRecord(value)) {
    for (const [key, raw] of Object.entries(value)) {
      if (isRecord(raw)) {
        warnUnknownFields(raw, ["value"], `${path}.${key}`, warnings);
        const text = scalarText(raw.value);
        if (text !== undefined) result.set(key, text);
      } else {
        const text = scalarText(raw);
        if (text !== undefined) result.set(key, text);
      }
    }
    return result;
  }
  if (value !== undefined) warnings.push(`忽略无效认证凭据列表 ${path}`);
  return result;
}

function convertAuth(
  value: unknown,
  path: string,
  warnings: string[],
): OpenCollectionAuth | undefined {
  if (Array.isArray(value)) {
    const entries = value.filter(isRecord);
    if (entries.length === 0) {
      warnings.push(`忽略无效认证配置 ${path}`);
      return undefined;
    }
    if (entries.length > 1) warnings.push(`只使用第一条认证配置 ${path}`);
    return convertAuth(entries[0], path, warnings);
  }
  if (!isRecord(value)) {
    warnings.push(`忽略无效认证配置 ${path}`);
    return undefined;
  }
  warnUnknownFields(value, ["type", "credentials", "id", "name", "description"], path, warnings);
  const type = stringValue(value.type);
  if (type === "noauth") return undefined;
  if (type === "inherit") return "inherit";

  const credentials = credentialMap(value.credentials, `${path}.credentials`, warnings);
  if (type === "bearer") {
    for (const key of credentials.keys()) {
      if (key !== "token") warnings.push(`忽略未支持的认证凭据 ${path}.credentials.${key}`);
    }
    return { type: "bearer", ...(credentials.has("token") ? { token: credentials.get("token") } : {}) };
  }
  if (type === "basic") {
    for (const key of credentials.keys()) {
      if (key !== "username" && key !== "password") {
        warnings.push(`忽略未支持的认证凭据 ${path}.credentials.${key}`);
      }
    }
    return {
      type: "basic",
      ...(credentials.has("username") ? { username: credentials.get("username") } : {}),
      ...(credentials.has("password") ? { password: credentials.get("password") } : {}),
    };
  }
  warnings.push(`忽略不支持的认证类型 ${path}.type=${type ?? "missing"}`);
  return undefined;
}

function convertScripts(
  value: unknown,
  path: string,
  warnings: string[],
): OpenCollectionScript[] | undefined {
  if (!Array.isArray(value)) {
    warnings.push(`忽略无效脚本列表 ${path}`);
    return undefined;
  }
  const scripts: OpenCollectionScript[] = [];
  value.forEach((entry, index) => {
    const scriptPath = `${path}[${index}]`;
    if (!isRecord(entry)) {
      warnings.push(`忽略无效脚本 ${scriptPath}`);
      return;
    }
    warnUnknownFields(entry, ["type", "code", "language", "packages", "requests"], scriptPath, warnings);
    const stage = entry.type === "http:beforeRequest" || entry.type === "beforeRequest"
      ? "before-request"
      : entry.type === "http:afterResponse" || entry.type === "afterResponse"
        ? "after-response"
        : undefined;
    if (!stage) {
      warnings.push(`忽略不支持的脚本阶段 ${scriptPath}.type=${stringValue(entry.type) ?? "missing"}`);
      return;
    }
    if (entry.language !== undefined && entry.language !== "text/javascript") {
      warnings.push(`忽略不支持的脚本语言 ${scriptPath}.language`);
      return;
    }
    if (typeof entry.code !== "string") {
      warnings.push(`忽略缺少源码的脚本 ${scriptPath}`);
      return;
    }
    if (entry.packages !== undefined || entry.requests !== undefined) {
      warnings.push(`脚本依赖未转换 ${scriptPath}`);
    }
    if (/\bpm\./u.test(entry.code)) {
      warnings.push(`Postman pm.* 脚本语义未转换，源码已保留 ${scriptPath}`);
    }
    scripts.push({ type: stage, code: entry.code });
  });
  return scripts.length > 0 ? scripts : undefined;
}

function convertDefaults(
  value: Record<string, unknown>,
  path: string,
  warnings: string[],
): OpenCollectionRequestDefaults | undefined {
  const defaults: OpenCollectionRequestDefaults = {};
  if (value.variables !== undefined) {
    const variables = convertVariables(value.variables, `${path}.variables`, warnings);
    if (variables.length > 0) defaults.variables = variables;
  }
  if (value.auth !== undefined) {
    const auth = convertAuth(value.auth, `${path}.auth`, warnings);
    if (auth !== undefined) defaults.auth = auth;
  }
  if (value.scripts !== undefined) {
    const scripts = convertScripts(value.scripts, `${path}.scripts`, warnings);
    if (scripts) defaults.scripts = scripts;
  }
  return Object.keys(defaults).length > 0 ? defaults : undefined;
}

function convertHeadersOrParams(
  value: unknown,
  path: string,
  kind: "header" | "query parameter",
  warnings: string[],
): KeyValue[] {
  const result: KeyValue[] = [];
  const add = (name: string, rawValue: unknown, entryPath: string): void => {
    let valueToConvert = rawValue;
    let disabled = false;
    if (isRecord(rawValue)) {
      warnUnknownFields(
        rawValue,
        ["value", "disabled", "enabled", "description", "$type"],
        entryPath,
        warnings,
      );
      valueToConvert = rawValue.value;
      disabled = rawValue.disabled === true || rawValue.enabled === false;
      if (rawValue.description !== undefined || rawValue.$type !== undefined) {
        warnings.push(`忽略未支持的${kind}元数据 ${entryPath}`);
      }
    }
    const text = scalarText(valueToConvert);
    if (text === undefined) {
      warnings.push(`忽略无效${kind}值 ${entryPath}`);
      return;
    }
    result.push({ name, value: text, ...(disabled ? { disabled: true } : {}) });
  };

  if (Array.isArray(value)) {
    value.forEach((entry, index) => {
      const entryPath = `${path}[${index}]`;
      if (!isRecord(entry) || typeof entry.key !== "string") {
        warnings.push(`忽略无效${kind} ${entryPath}`);
        return;
      }
      warnUnknownFields(
        entry,
        ["key", "value", "disabled", "enabled", "description", "$type"],
        entryPath,
        warnings,
      );
      if (entry.description !== undefined || entry.$type !== undefined) {
        warnings.push(`忽略未支持的${kind}元数据 ${entryPath}`);
      }
      const text = scalarText(entry.value);
      if (text === undefined) {
        warnings.push(`忽略无效${kind}值 ${entryPath}.value`);
        return;
      }
      result.push({
        name: entry.key,
        value: text,
        ...(entry.disabled === true || entry.enabled === false ? { disabled: true } : {}),
      });
    });
    return result;
  }
  if (isRecord(value)) {
    for (const [name, rawValue] of Object.entries(value)) add(name, rawValue, `${path}.${name}`);
    return result;
  }
  if (value !== undefined) warnings.push(`忽略无效${kind}列表 ${path}`);
  return result;
}

function convertBody(
  value: unknown,
  path: string,
  warnings: string[],
): OpenCollectionRequest["http"]["body"] | undefined {
  if (!isRecord(value)) {
    warnings.push(`忽略无效请求体 ${path}`);
    return undefined;
  }
  warnUnknownFields(value, ["type", "content", "contentType"], path, warnings);
  const type = value.type;
  if (type === "none" || type === undefined) return undefined;
  if (type !== "json" && type !== "text") {
    warnings.push(`忽略不支持的请求体类型 ${path}.type=${String(type)}`);
    return undefined;
  }
  if (value.content !== undefined && typeof value.content !== "string") {
    warnings.push(`忽略无效请求体内容 ${path}.content`);
    return undefined;
  }
  return { type, data: stringValue(value.content) ?? "" };
}

function convertRequest(
  value: Record<string, unknown>,
  file: LocatedFile,
  warnings: string[],
): OpenCollectionRequest | undefined {
  if (value.$kind !== "http-request") {
    warnings.push(`忽略不支持的 Postman 请求类型 ${file.relativePath}`);
    return undefined;
  }
  warnUnknownFields(
    value,
    [
      "$kind", "$schema", "id", "name", "description", "method", "url", "headers",
      "queryParams", "pathVariables", "body", "auth", "scripts", "order", "examples",
      "settings", "variables", "uses",
    ],
    file.relativePath,
    warnings,
  );
  for (const field of ["pathVariables", "settings", "variables", "uses"] as const) {
    if (value[field] !== undefined) warnings.push(`忽略未支持字段 ${file.relativePath}.${field}`);
  }
  if (value.examples !== undefined) warnings.push(`跳过 Postman 请求示例 ${file.relativePath}.examples`);

  const fallbackName = requestStem(file.relativePath);
  const name = safeDisplayName(value.name, fallbackName, file.relativePath, warnings);
  const description = stringValue(value.description);
  const method = stringValue(value.method) ?? "GET";
  if (value.method !== undefined && typeof value.method !== "string") {
    warnings.push(`忽略无效请求方法 ${file.relativePath}.method`);
  }
  const url = stringValue(value.url) ?? "";
  if (value.url !== undefined && typeof value.url !== "string") {
    warnings.push(`忽略无效请求 URL ${file.relativePath}.url`);
  }

  const headers = convertHeadersOrParams(value.headers, `${file.relativePath}.headers`, "header", warnings);
  const params = convertHeadersOrParams(
    value.queryParams,
    `${file.relativePath}.queryParams`,
    "query parameter",
    warnings,
  );
  const body = value.body === undefined
    ? undefined
    : convertBody(value.body, `${file.relativePath}.body`, warnings);
  const auth = value.auth === undefined
    ? undefined
    : convertAuth(value.auth, `${file.relativePath}.auth`, warnings);
  const scripts = value.scripts === undefined
    ? undefined
    : convertScripts(value.scripts, `${file.relativePath}.scripts`, warnings);

  if (value.order !== undefined) {
    warnings.push(`使用目录相对路径排序，请求 order 未保留 ${file.relativePath}.order`);
  }

  return {
    info: { name, type: "http", ...(description ? { description } : {}) },
    http: {
      method,
      url,
      ...(headers.length > 0 ? { headers } : {}),
      ...(params.length > 0 ? { params: params.map((param) => ({ ...param, type: "query" as const })) } : {}),
      ...(body ? { body } : {}),
      ...(auth !== undefined ? { auth } : {}),
    },
    ...(scripts ? { runtime: { scripts } } : {}),
  };
}

function ensureFolder(
  path: string,
  folders: Map<string, FolderNode>,
): FolderNode | undefined {
  if (!path) return undefined;
  let current = "";
  for (const segment of path.split("/")) {
    current = current ? `${current}/${segment}` : segment;
    if (!folders.has(current)) {
      folders.set(current, { path: current, name: pathName(current) });
    }
  }
  return folders.get(path);
}

function uniqueItemName(
  candidate: string,
  fallback: string,
  path: string,
  used: Set<string>,
  warnings: string[],
): string {
  if (!used.has(candidate)) return candidate;
  warnings.push(`同级项目名称重复，使用目录相对路径名称 ${path}`);
  let result = fallback;
  let suffix = 2;
  while (used.has(result)) {
    result = `${fallback} (${suffix})`;
    suffix += 1;
  }
  return result;
}

function buildItems(
  parent: string,
  folders: Map<string, FolderNode>,
  requests: RequestNode[],
  warnings: string[],
): OpenCollectionItem[] {
  const children: Array<{ path: string; folder?: FolderNode; request?: RequestNode }> = [];
  for (const folder of folders.values()) {
    if (parentPath(folder.path) === parent) children.push({ path: folder.path, folder });
  }
  for (const request of requests) {
    if (parentPath(request.path) === parent) children.push({ path: request.path, request });
  }
  children.sort((left, right) => comparePaths(left.path, right.path));

  const names = new Set<string>();
  return children.map((child) => {
    if (child.folder) {
      const folder = child.folder;
      const name = uniqueItemName(folder.name, pathName(folder.path), folder.path, names, warnings);
      return {
        info: {
          name,
          type: "folder",
          ...(folder.description ? { description: folder.description } : {}),
        },
        ...(folder.request ? { request: folder.request } : {}),
        items: buildItems(folder.path, folders, requests, warnings),
      } satisfies OpenCollectionFolder;
    }

    const request = child.request;
    if (!request) return { info: { name: "Unnamed", type: "folder" }, items: [] };
    const name = uniqueItemName(
      request.item.info.name,
      request.fallbackName,
      request.path,
      names,
      warnings,
    );
    return { ...request.item, info: { ...request.item.info, name } };
  });
}

function convertEnvironmentFiles(
  input: PostmanNativeFile[] | undefined,
  warnings: string[],
): Array<{ name: string; description?: string; variables?: OpenCollectionVariable[] }> {
  if (input === undefined) return [];
  const environments: Array<{ name: string; description?: string; variables?: OpenCollectionVariable[] }> = [];
  const names = new Set<string>();
  for (const file of orderedFiles(input, warnings)) {
    if (isExampleFile(file.relativePath)) {
      warnings.push(`跳过 Postman 环境示例文件 ${file.relativePath}`);
      continue;
    }
    if (!/\.environment\.ya?ml$/i.test(file.relativePath)) {
      warnings.push(`忽略非环境文件 ${file.relativePath}`);
      continue;
    }
    const value = parseMapping(file);
    if (value.$kind !== undefined && value.$kind !== "environment") {
      warnings.push(`忽略不支持的 Postman 环境类型 ${file.relativePath}`);
      continue;
    }
    warnUnknownFields(
      value,
      ["$kind", "$schema", "id", "name", "description", "variables", "values", "color"],
      file.relativePath,
      warnings,
    );
    for (const field of ["color", "extends", "externalSecrets", "clientCertificates", "dotEnvFilePath"] as const) {
      if (value[field] !== undefined) warnings.push(`忽略未支持环境字段 ${file.relativePath}.${field}`);
    }
    const name = safeDisplayName(value.name, environmentStem(file.relativePath), file.relativePath, warnings);
    if (names.has(name)) {
      warnings.push(`忽略重名 Postman 环境 ${file.relativePath}`);
      continue;
    }
    names.add(name);
    const rawVariables = value.variables ?? value.values;
    if (value.$kind === undefined && rawVariables === undefined) {
      warnings.push(`忽略无法识别的 Postman 环境文件 ${file.relativePath}`);
      continue;
    }
    const variables = rawVariables === undefined
      ? []
      : convertVariables(
          rawVariables,
          `${file.relativePath}.${value.variables !== undefined ? "variables" : "values"}`,
          warnings,
          true,
        );
    const description = stringValue(value.description);
    environments.push({
      name,
      ...(description ? { description } : {}),
      ...(variables.length > 0 ? { variables } : {}),
    });
  }
  return environments;
}

export function convertPostmanNativeGitV3(
  input: ConvertPostmanNativeGitV3Input,
): { document: OpenCollectionDocument; warnings: string[] } {
  const warnings: string[] = [];
  if (!Array.isArray(input.files)) {
    throw new PostmanNativeGitError("Postman collection files must be an array");
  }
  const files = orderedFiles(input.files, warnings);
  const definition = files.find((file) => file.relativePath === ".resources/definition.yaml");
  if (!definition) {
    throw new PostmanNativeGitError("缺少集合根定义 .resources/definition.yaml");
  }
  const root = parseMapping(definition);
  if (root.$kind !== "collection") {
    throw new PostmanNativeGitError("集合根定义的 $kind 必须是 collection");
  }
  warnUnknownFields(
    root,
    ["$kind", "$schema", "id", "name", "description", "variables", "auth", "scripts", "uses", "items"],
    definition.relativePath,
    warnings,
  );
  if (root.uses !== undefined) warnings.push(`忽略未支持的集合资源 ${definition.relativePath}.uses`);
  if (Array.isArray(root.items) && root.items.length > 0) {
    warnings.push(`忽略内嵌项目，按目录相对路径读取请求 ${definition.relativePath}.items`);
  }

  const collectionName = safeDisplayName(root.name, "Imported Collection", definition.relativePath, warnings);
  const description = stringValue(root.description);
  const collectionDefaults = convertDefaults(root, definition.relativePath, warnings);
  const folders = new Map<string, FolderNode>();
  const requests: RequestNode[] = [];

  for (const file of files) {
    if (file.relativePath === definition.relativePath) continue;
    if (isExampleFile(file.relativePath)) {
      warnings.push(`跳过 Postman 示例文件 ${file.relativePath}`);
      continue;
    }
    const segments = file.relativePath.split("/");
    if (segments.includes(".resources") && !file.relativePath.endsWith("/.resources/definition.yaml")) {
      warnings.push(`跳过集合资源文件 ${file.relativePath}`);
      continue;
    }
    if (file.relativePath.endsWith("/.resources/definition.yaml")) {
      const folderPath = segments.slice(0, -2).join("/");
      const folder = ensureFolder(folderPath, folders);
      if (!folder) continue;
      const definitionValue = parseMapping(file);
      if (definitionValue.$kind !== "folder" && definitionValue.$kind !== "collection") {
        warnings.push(`忽略不支持的 Postman 文件夹类型 ${file.relativePath}`);
        continue;
      }
      warnUnknownFields(
        definitionValue,
        ["$kind", "$schema", "id", "name", "description", "variables", "auth", "scripts", "uses", "items"],
        file.relativePath,
        warnings,
      );
      folder.name = safeDisplayName(definitionValue.name, pathName(folderPath), file.relativePath, warnings);
      folder.description = stringValue(definitionValue.description);
      folder.request = convertDefaults(definitionValue, file.relativePath, warnings);
      if (definitionValue.uses !== undefined) warnings.push(`忽略未支持的文件夹资源 ${file.relativePath}.uses`);
      if (Array.isArray(definitionValue.items) && definitionValue.items.length > 0) {
        warnings.push(`忽略内嵌项目，按目录相对路径读取请求 ${file.relativePath}.items`);
      }
      if (folder.request?.scripts?.length) {
        warnings.push(`文件夹脚本已保留，但 Trove 当前不执行文件夹脚本 ${file.relativePath}.scripts`);
      }
      if (folder.request?.auth && folder.request.auth !== "inherit") {
        warnings.push(`文件夹认证已保留，但 Trove 当前不执行文件夹级认证 ${file.relativePath}.auth`);
      }
      continue;
    }
    if (!/\.request\.ya?ml$/i.test(file.relativePath)) {
      warnings.push(`忽略不支持的集合文件 ${file.relativePath}`);
      continue;
    }
    const requestPath = parentPath(file.relativePath);
    if (requestPath.split("/").includes(".resources")) {
      warnings.push(`忽略位于资源目录中的请求 ${file.relativePath}`);
      continue;
    }
    if (requestPath) ensureFolder(requestPath, folders);
    const request = convertRequest(parseMapping(file), file, warnings);
    if (request) requests.push({ path: file.relativePath, fallbackName: requestStem(file.relativePath), item: request });
  }

  const environments = convertEnvironmentFiles(input.environments, warnings);
  const document: OpenCollectionDocument = {
    opencollection: "1.0.0",
    info: { name: collectionName, ...(description ? { summary: description } : {}) },
    bundled: true,
    items: buildItems("", folders, requests, warnings),
    ...(collectionDefaults ? { request: collectionDefaults } : {}),
    ...(environments.length > 0 ? { config: { environments } } : {}),
  };
  return { document, warnings: [...new Set(warnings)] };
}
