import { stringify } from "yaml";

export interface OpenCollectionHeader {
  name: string;
  value: string;
  disabled?: boolean;
}

export interface OpenCollectionParam {
  name: string;
  value: string;
  type: "query" | "path";
  disabled?: boolean;
}

export interface OpenCollectionRequest {
  info: { name: string; type: "http"; description?: string };
  http: {
    method: string;
    url: string;
    headers?: OpenCollectionHeader[];
    params?: OpenCollectionParam[];
    body?: { type: "json" | "text" | "xml" | "sparql"; data: string };
    auth?: OpenCollectionAuth;
  };
  runtime?: { scripts?: OpenCollectionScript[] };
}

export interface OpenCollectionFolder {
  info: { name: string; type: "folder"; description?: string };
  request?: OpenCollectionRequestDefaults;
  items: OpenCollectionItem[];
}

export type OpenCollectionItem = OpenCollectionFolder | OpenCollectionRequest;

export type OpenCollectionAuth =
  | { type: "basic"; username?: string; password?: string }
  | { type: "bearer"; token?: string }
  | "inherit";

export interface OpenCollectionVariable {
  name: string;
  value?: string;
  type?: string;
  description?: string;
  disabled?: boolean;
  secret?: boolean;
}

export interface OpenCollectionScript {
  type: "before-request" | "after-response";
  code: string;
}

export interface OpenCollectionRequestDefaults {
  auth?: OpenCollectionAuth;
  variables?: OpenCollectionVariable[];
  scripts?: OpenCollectionScript[];
}

export interface OpenCollectionDocument {
  opencollection: "1.0.0";
  info: { name: string; summary?: string };
  bundled: true;
  items: OpenCollectionItem[];
  config?: {
    environments?: Array<{
      name: string;
      description?: string;
      variables?: OpenCollectionVariable[];
    }>;
  };
  request?: OpenCollectionRequestDefaults;
}

export interface PostmanHeader {
  key: string;
  value: string;
  disabled?: boolean;
}

export interface PostmanQueryParam {
  key: string;
  value?: string | null;
  disabled?: boolean;
}

export interface PostmanRequest {
  method?: string;
  header?: PostmanHeader[];
  url?: string | {
    raw?: string;
    protocol?: string;
    host?: string[];
    path?: string[];
    query?: PostmanQueryParam[];
  };
  body?: { mode?: string; raw?: string; options?: Record<string, unknown> };
  auth?: { type?: string; basic?: PostmanAuthParameter[]; bearer?: PostmanAuthParameter[] };
}

export interface PostmanAuthParameter {
  key: string;
  value?: string | null;
}

export interface PostmanItem {
  name?: string;
  item?: PostmanItem[];
  request?: PostmanRequest;
}

export interface PostmanDocument {
  info?: { name?: string; _postman_id?: string; schema?: string };
  item?: PostmanItem[];
  auth?: { type?: string; basic?: PostmanAuthParameter[]; bearer?: PostmanAuthParameter[] };
  variable?: Array<{ key?: string; value?: string | null; disabled?: boolean }>;
}

export interface PostmanConversionResult<T> {
  document: T;
  warnings: string[];
}

export interface SerializedPostmanConversion extends PostmanConversionResult<OpenCollectionDocument> {
  source: string;
}

export interface SerializedOpenCollectionConversion extends PostmanConversionResult<PostmanDocument> {
  json: string;
}

export class PostmanDocumentError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "PostmanDocumentError";
  }
}

const POSTMAN_SCHEMA =
  "https://schema.getpostman.com/json/collection/v2.1.0/collection.json";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function stringValue(value: unknown, fallback = ""): string {
  return typeof value === "string" ? value : fallback;
}

function booleanValue(value: unknown): boolean {
  return value === true;
}

function warnUnknown(
  value: Record<string, unknown>,
  known: readonly string[],
  path: string,
  warnings: string[],
): void {
  for (const key of Object.keys(value)) {
    if (!known.includes(key)) warnings.push(`忽略未支持字段 ${path}.${key}`);
  }
}

function asPostmanDocument(input: unknown): Record<string, unknown> {
  if (typeof input === "string") {
    try {
      const parsed: unknown = JSON.parse(input);
      if (isRecord(parsed)) return parsed;
    } catch (error) {
      throw new PostmanDocumentError(
        `Postman JSON 解析失败: ${error instanceof Error ? error.message : String(error)}`,
      );
    }
    throw new PostmanDocumentError("Postman JSON 根节点必须是对象");
  }
  if (!isRecord(input)) {
    throw new PostmanDocumentError("Postman collection 根节点必须是对象");
  }
  return input;
}

function authParameter(
  parameters: unknown,
  key: string,
): string | undefined {
  if (!Array.isArray(parameters)) return undefined;
  const found = parameters.find(
    (parameter) => isRecord(parameter) && parameter.key === key,
  );
  if (!isRecord(found) || (typeof found.value !== "string" && found.value !== null)) {
    return undefined;
  }
  return found.value ?? undefined;
}

function postmanAuthToOpenCollection(
  auth: unknown,
  path: string,
  warnings: string[],
): OpenCollectionAuth | undefined {
  if (!isRecord(auth)) return undefined;
  const type = stringValue(auth.type);
  if (type === "basic") {
    warnUnknown(auth, ["type", "basic"], path, warnings);
    return {
      type: "basic",
      username: authParameter(auth.basic, "username"),
      password: authParameter(auth.basic, "password"),
    };
  }
  if (type === "bearer") {
    warnUnknown(auth, ["type", "bearer"], path, warnings);
    return { type: "bearer", token: authParameter(auth.bearer, "token") };
  }
  if (type) warnings.push(`忽略不支持的认证类型 ${path}.type=${type}`);
  return undefined;
}

function postmanUrlToOpenCollection(
  value: unknown,
  path: string,
  warnings: string[],
): { raw: string; query: OpenCollectionParam[] } {
  if (typeof value === "string") return { raw: value, query: [] };
  if (!isRecord(value)) return { raw: "", query: [] };
  warnUnknown(value, ["raw", "protocol", "host", "path", "query", "variable"], path, warnings);
  const protocol = stringValue(value.protocol);
  const host = Array.isArray(value.host)
    ? value.host.filter((part): part is string => typeof part === "string")
    : [];
  const pathParts = Array.isArray(value.path)
    ? value.path.filter((part): part is string => typeof part === "string")
    : [];
  const fallback = [protocol ? `${protocol}://` : "", host.join("."), pathParts.join("/")].join("");
  const raw = stringValue(value.raw, fallback);
  const query = Array.isArray(value.query)
    ? value.query.flatMap((entry, index) => {
        if (!isRecord(entry) || typeof entry.key !== "string") {
          warnings.push(`忽略无效查询参数 ${path}.query[${index}]`);
          return [];
        }
        const parameter: OpenCollectionParam = {
          name: entry.key,
          value: stringValue(entry.value === null ? "" : entry.value),
          type: "query",
        };
        return booleanValue(entry.disabled) ? [{ ...parameter, disabled: true }] : [parameter];
      })
    : [];
  return { raw, query };
}

function postmanBodyToOpenCollection(
  body: unknown,
  path: string,
  warnings: string[],
): OpenCollectionRequest["http"]["body"] | undefined {
  if (!isRecord(body)) return undefined;
  warnUnknown(body, ["mode", "raw", "options"], path, warnings);
  if (body.mode !== "raw") {
    if (body.mode) warnings.push(`忽略不支持的请求体模式 ${path}.mode=${String(body.mode)}`);
    return undefined;
  }
  const raw = stringValue(body.raw);
  let type: "json" | "text" | "xml" | "sparql" = "text";
  if (isRecord(body.options) && isRecord(body.options.raw)) {
    const language = stringValue(body.options.raw.language);
    if (language === "json" || language === "xml" || language === "sparql") type = language;
  }
  if (type === "text") {
    try {
      JSON.parse(raw);
      type = "json";
    } catch {
      // Raw text remains text when it is not valid JSON and no language was given.
    }
  }
  return { type, data: raw };
}

function postmanRequestToOpenCollection(
  input: Record<string, unknown>,
  path: string,
  fallbackName: string,
  warnings: string[],
): OpenCollectionRequest {
  warnUnknown(input, ["method", "header", "url", "body", "auth", "description", "proxy", "certificate"], path, warnings);
  if (input.description !== undefined) warnings.push(`忽略未支持字段 ${path}.description`);
  if (input.proxy !== undefined) warnings.push(`忽略未支持字段 ${path}.proxy`);
  if (input.certificate !== undefined) warnings.push(`忽略未支持字段 ${path}.certificate`);
  const url = postmanUrlToOpenCollection(input.url, `${path}.url`, warnings);
  const headers = Array.isArray(input.header)
    ? input.header.flatMap((entry, index) => {
        if (!isRecord(entry) || typeof entry.key !== "string") {
          warnings.push(`忽略无效请求头 ${path}.header[${index}]`);
          return [];
        }
        const header: OpenCollectionHeader = {
          name: entry.key,
          value: stringValue(entry.value === null ? "" : entry.value),
        };
        return booleanValue(entry.disabled) ? [{ ...header, disabled: true }] : [header];
      })
    : [];
  const request: OpenCollectionRequest = {
    info: { name: fallbackName, type: "http" },
    http: {
      method: stringValue(input.method, "GET"),
      url: url.raw,
      ...(headers.length > 0 ? { headers } : {}),
      ...(url.query.length > 0 ? { params: url.query } : {}),
      ...(input.body !== undefined
        ? { body: postmanBodyToOpenCollection(input.body, `${path}.body`, warnings) }
        : {}),
      ...(input.auth !== undefined
        ? { auth: postmanAuthToOpenCollection(input.auth, `${path}.auth`, warnings) }
        : {}),
    },
  };
  if (!request.http.body) delete request.http.body;
  if (!request.http.auth) delete request.http.auth;
  return request;
}

function postmanItemToOpenCollection(
  input: unknown,
  path: string,
  warnings: string[],
): OpenCollectionItem | undefined {
  if (!isRecord(input)) {
    warnings.push(`忽略无效项目 ${path}`);
    return undefined;
  }
  const name = stringValue(input.name, "Unnamed");
  if (Array.isArray(input.item) && input.request === undefined) {
    warnUnknown(input, ["name", "item", "description", "event", "protocolProfileBehavior"], path, warnings);
    if (input.description !== undefined) warnings.push(`忽略未支持字段 ${path}.description`);
    if (input.event !== undefined) warnings.push(`忽略未支持字段 ${path}.event`);
    const items = input.item.flatMap((entry, index) => {
      const converted = postmanItemToOpenCollection(entry, `${path}.item[${index}]`, warnings);
      return converted ? [converted] : [];
    });
    return { info: { name, type: "folder" }, items };
  }
  if (isRecord(input.request)) {
    return postmanRequestToOpenCollection(input.request, `${path}.request`, name, warnings);
  }
  warnings.push(`忽略不支持的项目 ${path}`);
  return undefined;
}

export function convertPostmanToOpenCollection(input: unknown): PostmanConversionResult<OpenCollectionDocument> {
  const value = asPostmanDocument(input);
  const warnings: string[] = [];
  warnUnknown(value, ["info", "item", "auth", "variable", "event", "protocolProfileBehavior"], "collection", warnings);
  const info = isRecord(value.info) ? value.info : {};
  if (isRecord(value.info)) warnUnknown(value.info, ["name", "_postman_id", "schema"], "info", warnings);
  const document: OpenCollectionDocument = {
    opencollection: "1.0.0",
    info: { name: stringValue(info.name, "Imported Collection") },
    bundled: true,
    items: Array.isArray(value.item)
      ? value.item.flatMap((entry, index) => {
          const converted = postmanItemToOpenCollection(entry, `item[${index}]`, warnings);
          return converted ? [converted] : [];
        })
      : [],
  };
  const collectionAuth = postmanAuthToOpenCollection(value.auth, "collection.auth", warnings);
  const variables = Array.isArray(value.variable)
    ? value.variable.flatMap((entry, index) => {
        if (!isRecord(entry) || typeof entry.key !== "string") {
          warnings.push(`忽略无效集合变量 collection.variable[${index}]`);
          return [];
        }
        const variable = { name: entry.key, value: stringValue(entry.value === null ? "" : entry.value) };
        return booleanValue(entry.disabled) ? [{ ...variable, disabled: true }] : [variable];
      })
    : [];
  if (collectionAuth || variables.length > 0) {
    document.request = {
      ...(collectionAuth ? { auth: collectionAuth } : {}),
      ...(variables.length > 0 ? { variables } : {}),
    };
  }
  return { document, warnings };
}

function openCollectionAuthToPostman(auth: unknown, path: string, warnings: string[]): Record<string, unknown> | undefined {
  if (!isRecord(auth)) return undefined;
  const type = stringValue(auth.type);
  if (type === "basic") {
    warnUnknown(auth, ["type", "username", "password"], path, warnings);
    return {
      type: "basic",
      basic: [
        ...(typeof auth.username === "string" ? [{ key: "username", value: auth.username }] : []),
        ...(typeof auth.password === "string" ? [{ key: "password", value: auth.password }] : []),
      ],
    };
  }
  if (type === "bearer") {
    warnUnknown(auth, ["type", "token"], path, warnings);
    return {
      type: "bearer",
      bearer: typeof auth.token === "string" ? [{ key: "token", value: auth.token }] : [],
    };
  }
  if (type && type !== "inherit") warnings.push(`忽略不支持的认证类型 ${path}.type=${type}`);
  return undefined;
}

function openCollectionRequestToPostman(
  input: Record<string, unknown>,
  path: string,
  warnings: string[],
): PostmanItem {
  const info = isRecord(input.info) ? input.info : {};
  const http = isRecord(input.http) ? input.http : {};
  warnUnknown(input, ["info", "http", "runtime", "settings", "docs", "examples", "app"], path, warnings);
  if (input.runtime !== undefined) warnings.push(`忽略未支持字段 ${path}.runtime`);
  if (input.settings !== undefined) warnings.push(`忽略未支持字段 ${path}.settings`);
  if (input.docs !== undefined) warnings.push(`忽略未支持字段 ${path}.docs`);
  const request: Record<string, unknown> = {
    method: stringValue(http.method, "GET"),
    url: { raw: stringValue(http.url) },
  };
  if (Array.isArray(http.headers) && http.headers.length > 0) {
    request.header = http.headers.flatMap((header, index) => {
      if (!isRecord(header) || typeof header.name !== "string") {
        warnings.push(`忽略无效请求头 ${path}.http.headers[${index}]`);
        return [];
      }
      return [{
        key: header.name,
        value: stringValue(header.value),
        ...(booleanValue(header.disabled) ? { disabled: true } : {}),
      }];
    });
  }
  if (Array.isArray(http.params)) {
    const query = http.params.flatMap((parameter, index) => {
      if (!isRecord(parameter) || typeof parameter.name !== "string") {
        warnings.push(`忽略无效请求参数 ${path}.http.params[${index}]`);
        return [];
      }
      if (parameter.type !== "query") {
        warnings.push(`忽略不支持的参数类型 ${path}.http.params[${index}].type=${String(parameter.type)}`);
        return [];
      }
      return [{
        key: parameter.name,
        value: stringValue(parameter.value),
        ...(booleanValue(parameter.disabled) ? { disabled: true } : {}),
      }];
    });
    if (query.length > 0) {
      request.url = { raw: stringValue(http.url), query };
    }
  }
  if (isRecord(http.body)) {
    const type = stringValue(http.body.type);
    if (["json", "text", "xml", "sparql"].includes(type)) {
      request.body = { mode: "raw", raw: stringValue(http.body.data) };
    } else if (type) {
      warnings.push(`忽略不支持的请求体类型 ${path}.http.body.type=${type}`);
    }
  }
  const auth = openCollectionAuthToPostman(http.auth, `${path}.http.auth`, warnings);
  if (auth) request.auth = auth;
  return { name: stringValue(info.name, "Unnamed"), request: request as PostmanRequest };
}

function openCollectionItemToPostman(input: unknown, path: string, warnings: string[]): PostmanItem | undefined {
  if (!isRecord(input)) {
    warnings.push(`忽略无效项目 ${path}`);
    return undefined;
  }
  const info = isRecord(input.info) ? input.info : {};
  const name = stringValue(info.name, "Unnamed");
  if (Array.isArray(input.items)) {
    warnUnknown(input, ["info", "items", "request", "docs"], path, warnings);
    return {
      name,
      item: input.items.flatMap((entry, index) => {
        const converted = openCollectionItemToPostman(entry, `${path}.items[${index}]`, warnings);
        return converted ? [converted] : [];
      }),
    };
  }
  return openCollectionRequestToPostman(input, path, warnings);
}

export function convertOpenCollectionToPostman(input: unknown): PostmanConversionResult<PostmanDocument> {
  if (!isRecord(input)) throw new PostmanDocumentError("OpenCollection 根节点必须是对象");
  const warnings: string[] = [];
  warnUnknown(input, ["opencollection", "info", "bundled", "items", "request", "config", "docs", "extensions"], "collection", warnings);
  const info = isRecord(input.info) ? input.info : {};
  const document: PostmanDocument = {
    info: {
      name: stringValue(info.name, "Exported Collection"),
      schema: POSTMAN_SCHEMA,
    },
    item: Array.isArray(input.items)
      ? input.items.flatMap((entry, index) => {
          const converted = openCollectionItemToPostman(entry, `item[${index}]`, warnings);
          return converted ? [converted] : [];
        })
      : [],
  };
  const defaults = isRecord(input.request) ? input.request : {};
  const collectionAuth = openCollectionAuthToPostman(defaults.auth, "collection.request.auth", warnings);
  if (collectionAuth) document.auth = collectionAuth as PostmanDocument["auth"];
  if (Array.isArray(defaults.variables) && defaults.variables.length > 0) {
    document.variable = defaults.variables.flatMap((variable, index) => {
      if (!isRecord(variable) || typeof variable.name !== "string") {
        warnings.push(`忽略无效集合变量 collection.request.variables[${index}]`);
        return [];
      }
      return [{
        key: variable.name,
        value: stringValue(variable.value),
        ...(booleanValue(variable.disabled) ? { disabled: true } : {}),
      }];
    });
  }
  return { document, warnings };
}

export function convertPostmanJsonToOpenCollection(source: string): SerializedPostmanConversion {
  const result = convertPostmanToOpenCollection(source);
  return { ...result, source: stringify(result.document) };
}

export function convertOpenCollectionJsonToPostman(input: unknown): SerializedOpenCollectionConversion {
  const result = convertOpenCollectionToPostman(input);
  return { ...result, json: JSON.stringify(result.document, null, 2) };
}

/** Compatibility aliases for callers that prefer verb-oriented names. */
export const postmanToOpenCollection = convertPostmanToOpenCollection;
export const openCollectionToPostman = convertOpenCollectionToPostman;

export const serializeOpenCollectionSource = stringify;
