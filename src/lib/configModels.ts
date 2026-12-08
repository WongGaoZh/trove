export type VariableType = "string" | "number" | "boolean";
export type InheritBoolean = "inherit" | "true" | "false";

export interface HeaderRow {
  name: string;
  value: string;
  disabled: boolean;
}

export interface VariableRow {
  name: string;
  value: string;
  type: VariableType;
  secret: boolean;
  disabled: boolean;
}

export interface AuthModel {
  type: "none" | "inherit" | "basic" | "bearer" | "custom";
  username: string;
  password: string;
  token: string;
  raw: string;
}

export interface SettingsModel {
  timeout: string;
  followRedirects: InheritBoolean;
  maxRedirects: string;
  forwardAuthorizationHeader: InheritBoolean;
}

export interface VariableValue {
  name: string;
  value?: unknown;
  value_type?: string | null;
  disabled?: boolean;
  secret?: boolean;
}

export class ConfigValueError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "ConfigValueError";
  }
}

export function headerRowsFromValues(
  values: Array<{ name: string; value: string; disabled?: boolean }>,
): HeaderRow[] {
  return values.map((value) => ({
    name: value.name,
    value: value.value,
    disabled: value.disabled ?? false,
  }));
}

export function variableRowsFromValues(values: VariableValue[]): VariableRow[] {
  return values.map((variable) => {
    const value = variable.value;
    const type = variableType(variable, value);
    return {
      name: variable.name,
      value:
        variable.secret || value === undefined || value === null
          ? ""
          : scalarText(value),
      type,
      secret: variable.secret ?? false,
      disabled: variable.disabled ?? false,
    };
  });
}

function variableType(variable: VariableValue, value: unknown): VariableType {
  const declared = variable.value_type?.toLowerCase();
  if (declared === "number" || declared === "boolean") return declared;
  if (typeof value === "number") return "number";
  if (typeof value === "boolean") return "boolean";
  return "string";
}

function scalarText(value: unknown): string {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") {
    return String(value);
  }
  return JSON.stringify(value);
}

export interface VariableInputValue {
  name: string;
  value: string | number | boolean | undefined;
  value_type: VariableType;
  secret: boolean;
  disabled: boolean;
}

export function variableRowsToValues(rows: VariableRow[]): VariableInputValue[] {
  return rows.map((row) => {
    const name = row.name.trim();
    if (!name) {
      throw new ConfigValueError("变量名不能为空");
    }
    let value: string | number | boolean | undefined;
    if (row.secret && row.value === "") {
      value = undefined;
    } else if (row.type === "number") {
      if (row.value.trim() === "") {
        throw new ConfigValueError(`变量 ${name} 的值不是数字`);
      }
      const number = Number(row.value);
      if (!Number.isFinite(number)) {
        throw new ConfigValueError(`变量 ${name} 的值不是数字`);
      }
      value = number;
    } else if (row.type === "boolean") {
      if (row.value === "true" || row.value === "1") value = true;
      else if (row.value === "false" || row.value === "0" || row.value === "") {
        value = false;
      } else {
        throw new ConfigValueError(`变量 ${name} 的值必须是 true 或 false`);
      }
    } else {
      value = row.value;
    }
    return {
      name,
      value,
      value_type: row.type,
      secret: row.secret,
      disabled: row.disabled,
    };
  });
}

export function authModelFromValue(value: unknown): AuthModel {
  const empty: AuthModel = {
    type: "none",
    username: "",
    password: "",
    token: "",
    raw: "",
  };
  if (value === null || value === undefined) return empty;
  if (typeof value === "string") {
    if (value === "inherit") return { ...empty, type: "inherit" };
    return { ...empty, type: "custom", raw: JSON.stringify(value, null, 2) };
  }
  if (typeof value !== "object" || Array.isArray(value)) {
    return { ...empty, type: "custom", raw: JSON.stringify(value, null, 2) };
  }
  const record = value as Record<string, unknown>;
  const type = typeof record.type === "string" ? record.type : "";
  if (type === "basic") {
    return {
      ...empty,
      type: "basic",
      username: stringField(record.username),
      password: stringField(record.password),
    };
  }
  if (type === "bearer") {
    return { ...empty, type: "bearer", token: stringField(record.token) };
  }
  return { ...empty, type: "custom", raw: JSON.stringify(value, null, 2) };
}

function stringField(value: unknown): string {
  return typeof value === "string"
    ? value
    : value === null || value === undefined
      ? ""
      : String(value);
}

export function authValueFromModel(model: AuthModel): unknown {
  if (model.type === "none") return null;
  if (model.type === "inherit") return "inherit";
  if (model.type === "basic") {
    return {
      type: "basic",
      username: model.username,
      password: model.password,
    };
  }
  if (model.type === "bearer") {
    return { type: "bearer", token: model.token };
  }
  if (!model.raw.trim()) return null;
  try {
    return JSON.parse(model.raw) as unknown;
  } catch (error) {
    throw new ConfigValueError(
      `认证 JSON 无效: ${error instanceof Error ? error.message : String(error)}`,
    );
  }
}

export function settingsModelFromValue(value: unknown): SettingsModel {
  const record =
    value && typeof value === "object" && !Array.isArray(value)
      ? (value as Record<string, unknown>)
      : {};
  return {
    timeout: scalarSetting(record.timeout),
    followRedirects: booleanSetting(record.followRedirects),
    maxRedirects: scalarSetting(record.maxRedirects),
    forwardAuthorizationHeader: booleanSetting(
      record.forwardAuthorizationHeader,
    ),
  };
}

function scalarSetting(value: unknown): string {
  if (typeof value === "number") return String(value);
  if (typeof value === "string") return value === "inherit" ? "" : value;
  return "";
}

function booleanSetting(value: unknown): InheritBoolean {
  if (value === true) return "true";
  if (value === false) return "false";
  return "inherit";
}

export function settingsValueFromModel(model: SettingsModel): Record<string, unknown> {
  const value: Record<string, unknown> = {};
  if (model.timeout.trim() !== "") {
    const timeout = Number(model.timeout);
    if (!Number.isInteger(timeout) || timeout < 0) {
      throw new ConfigValueError("Timeout 必须是非负整数毫秒");
    }
    value.timeout = timeout;
  }
  if (model.followRedirects !== "inherit") {
    value.followRedirects = model.followRedirects === "true";
  }
  if (model.maxRedirects.trim() !== "") {
    const maxRedirects = Number(model.maxRedirects);
    if (!Number.isInteger(maxRedirects) || maxRedirects < 0) {
      throw new ConfigValueError("Max Redirects 必须是非负整数");
    }
    value.maxRedirects = maxRedirects;
  }
  if (model.forwardAuthorizationHeader !== "inherit") {
    value.forwardAuthorizationHeader = model.forwardAuthorizationHeader === "true";
  }
  return value;
}

export function docsFromRaw(raw: unknown): string {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return "";
  const docs = (raw as Record<string, unknown>).docs;
  if (typeof docs === "string") return docs;
  if (docs === undefined || docs === null) return "";
  return JSON.stringify(docs, null, 2);
}

export function emptyHeaderRow(): HeaderRow {
  return { name: "", value: "", disabled: false };
}

export function emptyVariableRow(): VariableRow {
  return {
    name: "",
    value: "",
    type: "string",
    secret: false,
    disabled: false,
  };
}
