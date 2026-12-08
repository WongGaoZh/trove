import { parseDocument, type Document } from "yaml";
import {
  authValueFromModel,
  settingsValueFromModel,
  variableRowsToValues,
  type AuthModel,
  type HeaderRow,
  type SettingsModel,
  type VariableRow,
} from "./configModels";
import {
  updateMappingRows,
  type Row,
} from "./requestDocument";

export class ConfigDocumentError extends Error {
  readonly line: number;
  readonly column: number;

  constructor(message: string, line: number, column: number) {
    super(message);
    this.name = "ConfigDocumentError";
    this.line = line;
    this.column = column;
  }
}

export interface ConfigDocumentInput {
  headersPath?: string[];
  headers?: HeaderRow[] | null;
  variablesPath?: string[];
  variables?: VariableRow[] | null;
  /** Environment files use SecretVariable; request/collection defaults do not. */
  variablesAllowSecret?: boolean;
  authPath?: string[];
  /** `undefined` keeps auth; `null` removes it. */
  auth?: AuthModel | null;
  settingsPath?: string[];
  settings?: SettingsModel | null;
  /** Collection/folder settings live under `settings.http`; request settings are flat. */
  settingsNested?: boolean;
  docsPath?: string[];
  /** `undefined` keeps docs; an empty string removes them. */
  docs?: string | null;
}

function parse(source: string): Document {
  const document = parseDocument(source, { keepSourceTokens: true });
  if (document.errors.length > 0) {
    const error = document.errors[0];
    const position = error.linePos?.[0];
    throw new ConfigDocumentError(
      error.message,
      position?.line ?? 1,
      position?.col ?? 1,
    );
  }
  return document;
}

function finish(document: Document): string {
  const output = document.toString({ lineWidth: 0, minContentWidth: 0 });
  parse(output);
  return output;
}

export function updateConfigDocument(
  source: string,
  input: ConfigDocumentInput,
): string {
  try {
    const document = parse(source);

    if (input.headersPath && input.headers) {
      updateMappingRows(document, input.headersPath, headerRows(input.headers));
    }
    if (input.variablesPath && input.variables) {
      updateMappingRows(
        document,
        input.variablesPath,
        variableRows(input.variables, input.variablesAllowSecret ?? false),
      );
    }
    if (input.authPath && input.auth !== undefined) {
      if (input.auth === null || input.auth.type === "none") {
        document.deleteIn(input.authPath);
      } else {
        document.setIn(input.authPath, authValueFromModel(input.auth));
      }
    }
    if (input.settingsPath && input.settings) {
      updateSettings(
        document,
        input.settingsPath,
        input.settings,
        input.settingsNested ?? false,
      );
    }
    if (input.docsPath && input.docs !== undefined) {
      if (input.docs === null || input.docs.trim() === "") {
        document.deleteIn(input.docsPath);
      } else {
        document.setIn(input.docsPath, input.docs);
      }
    }

    return finish(document);
  } catch (error) {
    if (error instanceof ConfigDocumentError) throw error;
    throw new ConfigDocumentError(
      error instanceof Error ? error.message : String(error),
      1,
      1,
    );
  }
}

function headerRows(headers: HeaderRow[]): Row[] {
  return headers.map((header) => ({
    name: header.name,
    value: header.value,
    disabled: header.disabled,
  }));
}

function variableRows(variables: VariableRow[], allowSecret: boolean): Row[] {
  return variableRowsToValues(variables).map((variable) => {
    const row: Row = {
      name: variable.name,
      disabled: variable.disabled,
    };
    if (variable.secret && allowSecret) {
      row.secret = true;
      if (variable.value_type !== "string") row.type = variable.value_type;
      return row;
    }
    if (variable.secret) {
      row.secret = undefined;
      row.type = undefined;
      return row;
    }
    row.secret = undefined;
    row.type = undefined;
    if (variable.value !== undefined) {
      row.value =
        variable.value_type === "string"
          ? variable.value
          : { type: variable.value_type, data: String(variable.value) };
    }
    return row;
  });
}

function updateSettings(
  document: Document,
  path: string[],
  settings: SettingsModel,
  nested: boolean,
): void {
  const value = settingsValueFromModel(settings);
  const target = nested ? [...path, "http"] : path;
  setOrDelete(document, target, "timeout", value.timeout);
  setOrDelete(document, target, "followRedirects", value.followRedirects);
  setOrDelete(document, target, "maxRedirects", value.maxRedirects);
  setOrDelete(
    document,
    target,
    "forwardAuthorizationHeader",
    value.forwardAuthorizationHeader,
  );
}

function setOrDelete(
  document: Document,
  path: string[],
  key: string,
  value: unknown,
): void {
  if (value === undefined) {
    document.deleteIn([...path, key]);
  } else {
    document.setIn([...path, key], value);
  }
}

export function updateRequestConfig(
  source: string,
  input: {
    auth?: AuthModel | null;
    variables?: VariableRow[] | null;
    settings?: SettingsModel | null;
    docs?: string | null;
  },
): string {
  return updateConfigDocument(source, {
    authPath: ["http", "auth"],
    auth: input.auth,
    variablesPath: ["runtime", "variables"],
    variables: input.variables,
    settingsPath: ["settings"],
    settings: input.settings,
    docsPath: ["docs"],
    docs: input.docs,
  });
}

export function updateCollectionConfig(
  source: string,
  input: {
    headers?: HeaderRow[] | null;
    variables?: VariableRow[] | null;
    auth?: AuthModel | null;
    settings?: SettingsModel | null;
  },
): string {
  return updateConfigDocument(source, {
    headersPath: ["request", "headers"],
    headers: input.headers,
    variablesPath: ["request", "variables"],
    variables: input.variables,
    authPath: ["request", "auth"],
    auth: input.auth,
    settingsPath: ["request", "settings"],
    settingsNested: true,
    settings: input.settings,
  });
}

export function updateEnvironmentDocument(
  source: string,
  input: {
    name: string;
    variables?: VariableRow[] | null;
  },
): string {
  if (!input.name.trim()) {
    throw new ConfigDocumentError("环境名称不能为空", 1, 1);
  }
  const name = input.name.trim();
  const document = parse(source);
  if (document.getIn(["name"]) !== name) {
    document.setIn(["name"], name);
  }
  if (input.variables) {
    updateMappingRows(document, ["variables"], variableRows(input.variables, true));
  }
  return finish(document);
}
