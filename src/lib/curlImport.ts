export interface CurlImportHeader {
  name: string;
  value: string;
}

export interface CurlImportQuery {
  name: string;
  value: string;
}

export interface CurlImportFormField {
  name: string;
  value: string;
  type?: "text" | "file";
  contentType?: string;
}

export type CurlImportBodyType =
  | "json"
  | "text"
  | "form-urlencoded"
  | "multipart-form";

export type CurlImportBodyData = string | CurlImportFormField[];

export interface CurlImportBody {
  type: CurlImportBodyType;
  data: CurlImportBodyData;
}

export type CurlImportAuthType = "basic" | "digest" | "ntlm";

export interface CurlImportAuth {
  type: CurlImportAuthType;
  username: string;
  password: string;
}

export interface CurlImportSuccess {
  ok: true;
  method: string;
  url: string;
  headers: CurlImportHeader[];
  body: CurlImportBody | null;
  auth?: CurlImportAuth;
  params?: CurlImportQuery[];
  warnings: string[];
}

export interface CurlImportFailure {
  ok: false;
  error: string;
  warnings: string[];
}

export type CurlImportResult = CurlImportSuccess | CurlImportFailure;

interface TokenizeSuccess {
  ok: true;
  tokens: string[];
}

interface TokenizeFailure {
  ok: false;
  error: string;
}

type TokenizeResult = TokenizeSuccess | TokenizeFailure;

const BODY_OPTIONS = new Set([
  "-d",
  "--data",
  "--data-raw",
  "--data-binary",
  "--data-ascii",
]);

const URLENCODED_BODY_OPTION = "--data-urlencode";
const FORM_OPTIONS = new Set(["-F", "--form"]);

const SAFE_OPTIONS = new Set([
  "--compressed",
  "--insecure",
  "--location",
  "--location-trusted",
  "--globoff",
  "--path-as-is",
  "--silent",
  "--show-error",
  "--verbose",
  "--fail",
  "--fail-with-body",
  "--http0.9",
  "--http1.0",
  "--http1.1",
  "--http2",
  "--http2-prior-knowledge",
  "--http3",
  "--ipv4",
  "--ipv6",
  "--no-keepalive",
  "--keepalive",
  "--junk-session-cookies",
  "--remote-name",
  "--remote-header-name",
  "-4",
  "-6",
  "-k",
  "-L",
  "-s",
  "-S",
  "-v",
  "-f",
  "-O",
  "-J",
  "-j",
]);

const SAFE_OPTIONS_WITH_VALUE = new Set([
  "--connect-timeout",
  "--max-time",
  "--retry",
  "--retry-delay",
  "--retry-max-time",
  "--user-agent",
  "--proxy",
  "--proxy-user",
  "--resolve",
  "--interface",
  "--limit-rate",
  "-A",
  "-m",
  "-x",
  "-U",
]);

/**
 * Parse the small, deliberately safe shell subset used by pasted cURL commands.
 * This function never invokes a shell, reads files, or performs network I/O.
 */
function tokenize(source: string): TokenizeResult {
  const tokens: string[] = [];
  let current = "";
  let tokenStarted = false;
  let quote: "single" | "double" | null = null;

  const pushToken = (): void => {
    if (tokenStarted) {
      tokens.push(current);
      current = "";
      tokenStarted = false;
    }
  };

  for (let index = 0; index < source.length; index += 1) {
    const character = source[index];

    if (quote === "single") {
      if (character === "'") {
        quote = null;
      } else {
        current += character;
      }
      continue;
    }

    if (quote === "double") {
      if (character === '"') {
        quote = null;
        continue;
      }
      if (character === "\\") {
        const next = source[index + 1];
        if (next === "\n") {
          index += 1;
          continue;
        }
        if (next === "\r" && source[index + 2] === "\n") {
          index += 2;
          continue;
        }
        if (next === '"' || next === "\\" || next === "$") {
          current += next;
          index += 1;
          continue;
        }
        current += "\\";
        continue;
      }
      current += character;
      continue;
    }

    if (character === "'") {
      quote = "single";
      tokenStarted = true;
      continue;
    }
    if (character === '"') {
      quote = "double";
      tokenStarted = true;
      continue;
    }
    if (character === "\\") {
      const next = source[index + 1];
      if (next === undefined) {
        return { ok: false, error: "cURL 命令以未完成的反斜杠结尾" };
      }
      if (next === "\n") {
        index += 1;
        continue;
      }
      if (next === "\r" && source[index + 2] === "\n") {
        index += 2;
        continue;
      }
      current += next;
      tokenStarted = true;
      index += 1;
      continue;
    }
    if (/\s/.test(character)) {
      pushToken();
      continue;
    }

    current += character;
    tokenStarted = true;
  }

  if (quote !== null) {
    return {
      ok: false,
      error: `cURL 命令包含未闭合的${quote === "single" ? "单" : "双"}引号`,
    };
  }
  pushToken();
  return { ok: true, tokens };
}

function failure(error: string, warnings: string[]): CurlImportFailure {
  return { ok: false, error, warnings: [...warnings] };
}

function warningFor(option: string): string {
  return `已忽略传输选项 ${option}`;
}

function splitOption(token: string): { name: string; value: string | undefined } {
  const equals = token.indexOf("=");
  if (equals < 0) return { name: token, value: undefined };
  return { name: token.slice(0, equals), value: token.slice(equals + 1) };
}

function isJsonContentType(headers: CurlImportHeader[]): boolean {
  let contentType: string | undefined;
  for (const header of headers) {
    if (header.name.toLowerCase() === "content-type") {
      contentType = header.value;
    }
  }
  if (contentType === undefined) return false;
  const mediaType = contentType.split(";", 1)[0].trim().toLowerCase();
  return mediaType === "application/json" || mediaType.endsWith("+json");
}

function headerFromArgument(argument: string): CurlImportHeader | string {
  const separator = argument.indexOf(":");
  if (separator <= 0) {
    return `请求头格式无效，应为 Name: value（收到 ${argument}）`;
  }
  const name = argument.slice(0, separator).trim();
  if (!name) {
    return `请求头格式无效，应为 Name: value（收到 ${argument}）`;
  }
  return {
    name,
    value: argument.slice(separator + 1).trim(),
  };
}

function parseNameValue(
  argument: string,
): { name: string; value: string } {
  const separator = argument.indexOf("=");
  if (separator < 0) return { name: argument, value: "" };
  return {
    name: argument.slice(0, separator),
    value: argument.slice(separator + 1),
  };
}

function formFieldFromArgument(
  argument: string,
): CurlImportFormField | string {
  const separator = argument.indexOf("=");
  if (separator <= 0) {
    return `表单字段格式无效，应为 name=value（收到 ${argument}）`;
  }

  const name = argument.slice(0, separator);
  const rawValue = argument.slice(separator + 1);
  if (rawValue.startsWith("@")) {
    const fileParts = rawValue.slice(1).split(";");
    const contentType = fileParts
      .slice(1)
      .find((part) => part.startsWith("type="))
      ?.slice("type=".length);
    return {
      name,
      type: "file",
      value: fileParts[0],
      ...(contentType ? { contentType } : {}),
    };
  }
  if (rawValue.startsWith("<")) {
    return {
      name,
      type: "text",
      value: rawValue,
    };
  }
  return { name, type: "text", value: rawValue };
}

function appendCookieHeader(
  headers: CurlImportHeader[],
  value: string,
  generatedCookieHeader: { index: number | undefined },
): void {
  if (generatedCookieHeader.index === undefined) {
    generatedCookieHeader.index = headers.length;
    headers.push({ name: "Cookie", value });
    return;
  }
  headers[generatedCookieHeader.index].value += `; ${value}`;
}

function splitQuery(url: string): { base: string; query: string } {
  const queryStart = url.indexOf("?");
  if (queryStart < 0) return { base: url, query: "" };
  const hashStart = url.indexOf("#", queryStart);
  return {
    base: url.slice(0, queryStart),
    query: url.slice(queryStart + 1, hashStart < 0 ? undefined : hashStart),
  };
}

function queryRowsFromString(query: string): CurlImportQuery[] {
  if (!query) return [];
  return query.split("&").filter((part) => part.length > 0).map((part) => {
    const separator = part.indexOf("=");
    return separator < 0
      ? { name: part, value: "" }
      : { name: part.slice(0, separator), value: part.slice(separator + 1) };
  });
}

function encodeDataUrlencode(argument: string): string {
  const separator = argument.indexOf("=");
  if (separator < 0) return encodeURIComponent(argument);
  return `${encodeURIComponent(argument.slice(0, separator))}=${encodeURIComponent(argument.slice(separator + 1))}`;
}

function queryRowsFromEncodedData(encoded: string): CurlImportQuery[] {
  return queryRowsFromString(encoded);
}

function optionArgument(
  tokens: string[],
  index: number,
  option: string,
  inline: string | undefined,
): { value: string; nextIndex: number } | { error: string } {
  if (inline !== undefined) return { value: inline, nextIndex: index };
  const value = tokens[index + 1];
  if (value === undefined) {
    return { error: `选项 ${option} 缺少参数` };
  }
  return { value, nextIndex: index + 1 };
}

/** Parse a pasted cURL command into a request preview. */
export function parseCurlCommand(source: string): CurlImportResult {
  const tokenized = tokenize(source);
  if (!tokenized.ok) return failure(tokenized.error, []);
  if (tokenized.tokens.length === 0) {
    return failure("cURL 命令不能为空", []);
  }
  if (tokenized.tokens[0] !== "curl") {
    return failure("命令必须以 curl 开头", []);
  }

  const tokens = tokenized.tokens;
  const warnings: string[] = [];
  const headers: CurlImportHeader[] = [];
  let method: string | undefined;
  let url: string | undefined;
  let bodyData: string | undefined;
  let bodyArguments: string[] = [];
  let bodyType: CurlImportBodyType | undefined;
  let formFields: CurlImportFormField[] = [];
  let urlEncodedFields: CurlImportFormField[] = [];
  let urlEncodedArguments: string[] = [];
  let auth: CurlImportAuth | undefined;
  let authMode: CurlImportAuthType = "basic";
  let head = false;
  let get = false;
  let endOfOptions = false;
  const generatedCookieHeader: { index: number | undefined } = {
    index: undefined,
  };

  for (let index = 1; index < tokens.length; index += 1) {
    const token = tokens[index];

    if (endOfOptions || !token.startsWith("-")) {
      if (url !== undefined) {
        return failure(`无法解析额外的位置参数 ${token}`, warnings);
      }
      url = token;
      continue;
    }

    if (token === "--") {
      endOfOptions = true;
      continue;
    }

    if (token === "-G" || token === "--get") {
      get = true;
      continue;
    }

    if (token === "-I" || token === "--head") {
      head = true;
      method = "HEAD";
      continue;
    }

    if (token === "--digest" || token === "--ntlm") {
      authMode = token === "--digest" ? "digest" : "ntlm";
      warnings.push(
        `认证模式 ${authMode} 已保留，但当前执行器可能不支持`,
      );
      continue;
    }

    const { name, value: inlineValue } = splitOption(token);

    if (name === "-X" || name === "--request") {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      const requestMethod = argument.value.trim();
      if (!requestMethod) return failure(`选项 ${name} 的参数不能为空`, warnings);
      method = requestMethod.toUpperCase();
      continue;
    }

    if (name === "--url") {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      if (!argument.value) return failure("URL 不能为空", warnings);
      if (url !== undefined) return failure("cURL 命令包含多个 URL", warnings);
      url = argument.value;
      continue;
    }

    if (name === "-H" || name === "--header") {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      const header = headerFromArgument(argument.value);
      if (typeof header === "string") return failure(header, warnings);
      headers.push(header);
      continue;
    }

    if (name === "-A" || name === "--user-agent") {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      headers.push({ name: "User-Agent", value: argument.value });
      continue;
    }

    if (name === "-b" || name === "--cookie") {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      appendCookieHeader(headers, argument.value, generatedCookieHeader);
      continue;
    }

    if (name === "-u" || name === "--user") {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      const separator = argument.value.indexOf(":");
      auth = {
        type: authMode,
        username:
          separator < 0 ? argument.value : argument.value.slice(0, separator),
        password: separator < 0 ? "" : argument.value.slice(separator + 1),
      };
      continue;
    }

    if (name === "--json") {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      bodyData = argument.value;
      bodyArguments = [...bodyArguments, argument.value];
      bodyType = "json";
      if (!headers.some((header) => header.name.toLowerCase() === "content-type")) {
        headers.push({ name: "Content-Type", value: "application/json" });
      }
      continue;
    }

    if (name === URLENCODED_BODY_OPTION) {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      const pair = parseNameValue(argument.value);
      urlEncodedFields = [
        ...urlEncodedFields,
        { name: pair.name, value: pair.value },
      ];
      urlEncodedArguments = [...urlEncodedArguments, argument.value];
      bodyType = "form-urlencoded";
      continue;
    }

    if (FORM_OPTIONS.has(name)) {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      const field = formFieldFromArgument(argument.value);
      if (typeof field === "string") return failure(field, warnings);
      formFields = [...formFields, field];
      bodyType = "multipart-form";
      continue;
    }

    if (BODY_OPTIONS.has(name)) {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      bodyData = argument.value;
      bodyArguments = [...bodyArguments, argument.value];
      if (bodyType === undefined || bodyType === "text") bodyType = "text";
      continue;
    }

    if (SAFE_OPTIONS.has(name)) {
      warnings.push(warningFor(name));
      continue;
    }

    if (SAFE_OPTIONS_WITH_VALUE.has(name)) {
      const argument = optionArgument(tokens, index, name, inlineValue);
      if ("error" in argument) return failure(argument.error, warnings);
      index = argument.nextIndex;
      warnings.push(warningFor(name));
      continue;
    }

    // Handle the common attached short forms (-XPOST, -Hname: value, -dbody).
    if (token.startsWith("-X") && token.length > 2) {
      method = token.slice(2).toUpperCase();
      continue;
    }
    if (token.startsWith("-H") && token.length > 2) {
      const header = headerFromArgument(token.slice(2));
      if (typeof header === "string") return failure(header, warnings);
      headers.push(header);
      continue;
    }
    if (token.startsWith("-d") && token.length > 2) {
      bodyData = token.slice(2);
      bodyArguments = [...bodyArguments, token.slice(2)];
      if (bodyType === undefined || bodyType === "text") bodyType = "text";
      continue;
    }
    if (token.startsWith("-F") && token.length > 2) {
      const field = formFieldFromArgument(token.slice(2));
      if (typeof field === "string") return failure(field, warnings);
      formFields = [...formFields, field];
      bodyType = "multipart-form";
      continue;
    }
    if (token.startsWith("-b") && token.length > 2) {
      appendCookieHeader(headers, token.slice(2), generatedCookieHeader);
      continue;
    }
    if (token.startsWith("-u") && token.length > 2) {
      const argument = token.slice(2);
      const separator = argument.indexOf(":");
      auth = {
        type: authMode,
        username: separator < 0 ? argument : argument.slice(0, separator),
        password: separator < 0 ? "" : argument.slice(separator + 1),
      };
      continue;
    }

    return failure(`不支持会改变请求语义的选项 ${name}`, warnings);
  }

  if (url === undefined) return failure("cURL 命令缺少 URL", warnings);

  const parsedUrl = splitQuery(url);
  let params = queryRowsFromString(parsedUrl.query);
  let resolvedUrl = url;
  let body: CurlImportBody | null = null;

  if (get) {
    const encodedData: string[] = [];
    encodedData.push(...bodyArguments);
    encodedData.push(
      ...urlEncodedArguments.map(encodeDataUrlencode),
    );
    if (encodedData.length > 0) {
      const suffix = encodedData.join("&");
      const hashStart = resolvedUrl.indexOf("#");
      const beforeHash = hashStart < 0 ? resolvedUrl : resolvedUrl.slice(0, hashStart);
      const hash = hashStart < 0 ? "" : resolvedUrl.slice(hashStart);
      resolvedUrl = `${beforeHash}${beforeHash.includes("?") ? "&" : "?"}${suffix}${hash}`;
      params = [...params, ...queryRowsFromEncodedData(suffix)];
    }
  } else if (formFields.length > 0) {
    body = { type: "multipart-form", data: formFields };
  } else if (urlEncodedFields.length > 0) {
    body = { type: "form-urlencoded", data: urlEncodedFields };
  } else if (bodyData !== undefined) {
    body = {
      type:
        bodyType === undefined ||
        (bodyType === "text" && isJsonContentType(headers))
          ? isJsonContentType(headers)
            ? "json"
            : "text"
          : bodyType,
      data: bodyData,
    };
  }

  const hasBody = body !== null;
  let resolvedMethod = get && !head
    ? "GET"
    : method ?? (hasBody ? "POST" : "GET");
  if (!get && body?.type === "json" && (method === undefined || method === "GET" || method === "HEAD")) {
    resolvedMethod = "POST";
  }
  if (!get && head && !hasBody) resolvedMethod = "HEAD";

  const result: CurlImportSuccess = {
    ok: true,
    method: resolvedMethod,
    url: resolvedUrl,
    headers,
    body,
    ...(auth ? { auth: { ...auth, type: authMode } } : {}),
    ...(params.length > 0 ? { params } : {}),
    warnings,
  };
  return result;
}
