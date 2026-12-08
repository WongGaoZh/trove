<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open, save as saveFileDialog } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { getVersion } from "@tauri-apps/api/app";
import { stringify as stringifyYaml } from "yaml";
import { updateCollectionScripts } from "./lib/collectionDocument";
import {
  updateRequestDocument,
  updateRequestName,
} from "./lib/requestDocument";
import {
  authModelFromValue,
  authValueFromModel,
  docsFromRaw,
  headerRowsFromValues,
  settingsModelFromValue,
  settingsValueFromModel,
  variableRowsFromValues,
  variableRowsToValues,
  type AuthModel,
  type HeaderRow,
  type SettingsModel,
  type VariableRow,
} from "./lib/configModels";
import {
  updateCollectionConfig,
  updateConfigDocument,
  updateEnvironmentDocument,
  updateRequestConfig,
} from "./lib/configDocument";
import ConfigEditor from "./components/ConfigEditor.vue";
import { convertPostmanToOpenCollection } from "./lib/postmanDocument";
import {
  convertPostmanNativeGitV3,
  type ConvertPostmanNativeGitV3Input,
} from "./lib/postmanNativeGit";
import { buildCurlCommand } from "./lib/curl";
import {
  parseCurlCommand,
  type CurlImportAuth,
  type CurlImportBodyData,
  type CurlImportBodyType,
  type CurlImportQuery,
} from "./lib/curlImport";
import { variableTokenAt } from "./lib/variableToken";
import { closeTab, isCloseTabShortcut, openTab, requestTabKey } from "./lib/requestTabs";
import {
  buildContextMenu,
  itemAbsolutePath,
  itemParentPath,
  type ContextMenuItem,
  type ContextMenuTarget,
} from "./lib/contextMenu";
import { collectionDisplayName } from "./lib/collectionLabel";
import {
  removeRecentWorkspace,
  upsertRecentWorkspace,
  workspaceDisplayName,
} from "./lib/workspaceState";
import { moveWorkspaceMember } from "./lib/workspaceMembers";
import { selectWorkspaceEnvironment } from "./lib/workspaceEnvironment";

interface DiagnosticView {
  path: string;
  field?: string | null;
  kind: string;
  message: string;
  blocks_execution: boolean;
}

interface ItemView {
  kind: string;
  id?: string | null;
  name: string;
  path: string;
  method?: string | null;
  url?: string | null;
  status?: string | null;
  reason?: string | null;
  children: ItemView[];
}

interface EnvironmentView {
  name: string;
  path: string;
  source: string;
  hash: string;
  variables: VariableView[];
}

interface CollectionView {
  name?: string | null;
  version?: string | null;
  root: string;
  root_file: string;
  source: string;
  hash: string;
  headers: HeaderView[];
  variables: VariableView[];
  auth?: unknown;
  settings?: unknown;
  environments: EnvironmentView[];
  scripts: ScriptView[];
  items: ItemView[];
  diagnostics: DiagnosticView[];
}

interface FolderConfigView {
  name: string;
  path: string;
  source: string;
  hash: string;
  headers: HeaderView[];
  variables: VariableView[];
  auth?: unknown;
  settings?: unknown;
}

interface OpenFailureView {
  path: string;
  error: string;
}

interface WorkspaceView {
  name: string;
  root: string;
  collections: CollectionView[];
  failures: OpenFailureView[];
  environments: EnvironmentView[];
  environment_conflicts: string[];
}

interface WorkspaceEnvironmentResponse {
  environments: EnvironmentView[];
  conflicts: string[];
}

interface WorkspaceEnvironmentSaveResponse extends WorkspaceEnvironmentResponse {
  hash: string;
}

interface RecentTabView {
  collection_root: string;
  request_id: string;
}

interface RecentWorkspaceView {
  name: string;
  path: string;
  exists: boolean;
  environment: string;
  environments: Record<string, string>;
  tabs: RecentTabView[];
  active_tab: number | null;
}

interface RecentWorkspacesView {
  workspaces: RecentWorkspaceView[];
  active_path: string | null;
}

interface HeaderView {
  name: string;
  value: string;
  disabled: boolean;
}

interface ParamView {
  name: string;
  value: string;
  kind?: string | null;
  disabled: boolean;
}

interface VariableView {
  name: string;
  value?: unknown;
  value_type?: string | null;
  disabled: boolean;
  secret: boolean;
}

interface VariableValueView {
  name: string;
  value?: string | null;
  source: string;
  secret: boolean;
}

interface VariableTipState {
  name: string;
  left: number;
  top: number;
}

interface ScriptView {
  stage: string;
  code: string;
}

interface RequestView {
  id: string;
  name: string;
  path: string;
  method?: string | null;
  url?: string | null;
  headers: HeaderView[];
  own_headers: HeaderView[];
  params: ParamView[];
  body?: { type?: string; data?: unknown } | null;
  auth?: unknown;
  settings?: unknown;
  variables: VariableView[];
  own_variables: VariableView[];
  scripts: ScriptView[];
  status: string;
  diagnostics: DiagnosticView[];
  raw: unknown;
  source: string;
  hash: string;
}

interface HeaderInput {
  name: string;
  value: string;
  disabled: boolean;
}

interface ParamInput {
  name: string;
  value: string;
  disabled: boolean;
}

interface RequestDraftInput {
  id: string;
  name: string;
  method: string;
  url: string;
  headers: HeaderInput[];
  params: ParamInput[];
  body_type: string;
  body_data: string;
  before_script: string;
  after_script: string;
  auth_model: AuthModel;
  settings_model: SettingsModel;
  variables: VariableRow[];
  docs: string;
}

interface RequestTabState {
  key: string;
  collectionRoot: string;
  request: RequestView;
  draft: RequestDraftInput;
  yamlSource: string;
  savedSource: string;
  savedDraft: string;
  requestHash: string;
  bodyUnsupported: boolean;
  activeTab: RequestTab;
  response: ResponseView | null;
  logs: LogView[];
  error: string | null;
  running: boolean;
  saving: boolean;
  lastEdited: "form" | "yaml" | null;
  yamlUserEdited: boolean;
  conflict: boolean;
  currentExecutionId: number | null;
  history: HistoryView[];
  historyLoading: boolean;
  responseTab: ResponseTab;
  responseFormat: string;
  htmlPreview: boolean;
}

interface LogView {
  level: string;
  message: string;
  timestamp_millis: number;
}

interface ResponseView {
  status: number;
  headers: [string, string][];
  body: string;
  duration_ms: number;
  truncated: boolean;
  original_bytes: number;
}

interface ExecutionEventView {
  execution_id: number;
  request_id: string;
  status: string;
  logs: LogView[];
  response?: ResponseView | null;
  error?: string | null;
}

interface HistoryView {
  chain_id: number;
  request_id: string;
  key: string;
  status: string;
  log_count: number;
  duration_ms: number;
}

interface FlatRow {
  kind: string;
  collectionRoot: string;
  id?: string | null;
  name: string;
  path: string;
  method?: string | null;
  url?: string | null;
  status?: string | null;
  reason?: string | null;
  depth: number;
  hasChildren: boolean;
  collapsed: boolean;
}

interface ContextMenuState {
  target: ContextMenuTarget;
  row: FlatRow | null;
  tabKey: string | null;
  left: number;
  top: number;
}

interface CreateDialogState {
  kind: "request" | "folder";
  collectionRoot: string;
  parentPath: string;
  name: string;
  filename: string;
  curlSource: string;
  method: string;
  url: string;
}

interface CurlImportDialogState {
  collectionRoot: string;
  parentPath: string;
  name: string;
  request: CurlImportedRequest;
  warnings: string[];
}

interface CurlImportedRequest {
  method: string;
  url: string;
  headers: Array<{ name: string; value: string; disabled?: boolean }>;
  body: CurlImportBodyData | "";
  bodyType: CurlImportBodyType | "";
  auth?: CurlImportAuth;
  params: CurlImportQuery[];
}

interface InfoDialogState {
  title: string;
  rows: Array<{ label: string; value: string }>;
}

interface EnvironmentEditorState {
  mode: "new" | "edit";
  collectionRoot: string;
  originalName: string;
  name: string;
  source: string;
  hash: string;
  variables: VariableRow[];
}

interface NewCollectionDialogState {
  parentPath: string;
  name: string;
  folderName: string;
}

interface ClipboardRowState {
  collectionRoot: string;
  kind: "request" | "folder";
  path: string;
  name: string;
  id?: string | null;
}

interface RunnerDialogState {
  row: FlatRow;
  recursive: boolean;
  delayMs: number;
}

interface CodeDialogState {
  title: string;
  format: "curl" | "http";
  curl: string;
  http: string;
}

interface PostmanNativeCollectionChoice {
  path: string;
  name: string;
  manifestBased?: boolean;
}

interface PostmanImportDialogState {
  parentPath: string;
  name: string;
  source: string;
  warnings: string[];
  format: "postman-json" | "postman-native-git-v3";
  sourcePath?: string;
  sourceChoices?: PostmanNativeCollectionChoice[];
  selectedSourcePaths?: string[];
  targetMode?: "current" | "new";
  workspaceParentPath?: string;
  workspaceName?: string;
  workspaceFolderName?: string;
}

type RequestTab =
  | "params"
  | "body"
  | "headers"
  | "auth"
  | "vars"
  | "script"
  | "assert"
  | "tests"
  | "docs"
  | "file"
  | "settings"
  | "history"
  | "yaml"
  | "diagnostics";

interface RequestTabDef {
  id: RequestTab;
  label: string;
  count?: number;
}

type ResponseTab = "response" | "headers" | "timeline" | "tests";

interface ResponseTabDef {
  id: ResponseTab;
  label: string;
  count?: number;
}

const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const SUPPORTED_BODY_TYPES = ["json", "text", "form-urlencoded", "multipart-form", "file"];
const METHOD_COLORS: Record<string, string> = {
  GET: "#2e8a54",
  POST: "#8d43b1",
  PUT: "#c67a10",
  PATCH: "#8d43b1",
  DELETE: "#ce4f3b",
  HEAD: "#3089a6",
  OPTIONS: "#2e8a87",
};
const STATUS_TEXT: Record<number, string> = {
  200: "200 OK",
  201: "201 Created",
  202: "202 Accepted",
  204: "204 No Content",
  301: "301 Moved Permanently",
  302: "302 Found",
  304: "304 Not Modified",
  400: "400 Bad Request",
  401: "401 Unauthorized",
  403: "403 Forbidden",
  404: "404 Not Found",
  405: "405 Method Not Allowed",
  409: "409 Conflict",
  422: "422 Unprocessable Entity",
  429: "429 Too Many Requests",
  500: "500 Internal Server Error",
  502: "502 Bad Gateway",
  503: "503 Service Unavailable",
  504: "504 Gateway Timeout",
};

const workspace = ref<WorkspaceView | null>(null);
const recentPath = ref("");
const recentWorkspaces = ref<RecentWorkspaceView[]>([]);
const restoringRecentWorkspace = ref(true);
const openingWorkspace = ref(false);
const activeCollectionRoot = ref("");
const workspaceEnvironment = ref("");
const openRequestTabs = ref<RequestTabState[]>([]);
const activeRequestTabKey = ref("");
const globalError = ref<string | null>(null);
const pendingEvents = new Map<number, ExecutionEventView>();
const loading = ref(false);
const notice = ref("");
const expandedNodes = ref<Set<string>>(new Set());
const sidebarVisible = ref(true);
const searchOpen = ref(false);
const treeFilter = ref("");
const searchInput = ref<HTMLInputElement | null>(null);
const collectionMenuOpen = ref(false);
const workspaceMenuOpen = ref(false);
const workspaceManagerOpen = ref(false);
const addMenuOpen = ref(false);
const contextMenu = ref<ContextMenuState | null>(null);
const createDialog = ref<CreateDialogState | null>(null);
const createDialogSaving = ref(false);
const curlImportDialog = ref<CurlImportDialogState | null>(null);
const curlImportSaving = ref(false);
const infoDialog = ref<InfoDialogState | null>(null);
const environmentEditor = ref<EnvironmentEditorState | null>(null);
const environmentSaving = ref(false);
const newCollectionDialog = ref<NewCollectionDialogState | null>(null);
const newCollectionSaving = ref(false);
const clipboardRow = ref<ClipboardRowState | null>(null);
const runnerDialog = ref<RunnerDialogState | null>(null);
const runnerSaving = ref(false);
const codeDialog = ref<CodeDialogState | null>(null);
const postmanImportDialog = ref<PostmanImportDialogState | null>(null);
const postmanImportSaving = ref(false);
const environmentsCollapsed = ref(false);
const variableValues = ref<Record<string, VariableValueView>>({});
const variableValuesLoading = ref(false);
const variableValuesError = ref<string | null>(null);
const variableTip = ref<VariableTipState | null>(null);
let variableRequestSeq = 0;
let restoringTabs = false;
let variableTipHideTimer: ReturnType<typeof setTimeout> | null = null;
let measureCanvas: HTMLCanvasElement | null = null;
const collectionViewActive = ref(false);
const folderViewActive = ref(false);
const activeFolderRow = ref<FlatRow | null>(null);
const folderConfig = ref<FolderConfigView | null>(null);
const folderTab = ref<"headers" | "vars" | "overview">("headers");
const folderHeaders = ref<HeaderRow[]>([]);
const folderVariables = ref<VariableRow[]>([]);
const folderConfigOriginal = ref("");
const folderSaving = ref(false);
const collectionTab = ref<
  "scripts" | "headers" | "vars" | "auth" | "settings" | "overview"
>("scripts");
const collectionSource = ref("");
const collectionHash = ref("");
const collectionPre = ref("");
const collectionPost = ref("");
const collectionPreOriginal = ref("");
const collectionPostOriginal = ref("");
const collectionHeaders = ref<HeaderRow[]>([]);
const collectionVariables = ref<VariableRow[]>([]);
const collectionAuth = ref<AuthModel>(authModelFromValue(null));
const collectionSettings = ref<SettingsModel>(settingsModelFromValue(null));
const collectionConfigOriginal = ref("");
const collectionSaving = ref(false);
const bulkEdit = ref(false);
const bulkText = ref("");
const appVersion = ref("0.1.1");
let unlisten: UnlistenFn | null = null;
let noticeTimer: ReturnType<typeof setTimeout> | null = null;

const activeCollection = computed(
  () =>
    workspace.value?.collections.find(
      (candidate) => candidate.root === activeCollectionRoot.value,
    ) ?? null,
);

const activeCollectionDisplayName = computed(() =>
  activeCollection.value
    ? collectionDisplayName(activeCollection.value, workspace.value?.collections ?? [])
    : "",
);

const environment = computed({
  get: () => workspaceEnvironment.value,
  set: (value: string) => {
    workspaceEnvironment.value = value;
    void persistRecentWorkspace().then((persistenceError) => {
      if (persistenceError) globalError.value = persistenceError;
    });
  },
});

const activeRequestTab = computed(
  () =>
    openRequestTabs.value.find(
      (tab) => tab.key === activeRequestTabKey.value,
    ) ?? null,
);

const activeTabDirty = computed(() =>
  activeRequestTab.value ? requestTabDirty(activeRequestTab.value) : false,
);

const activeTabSaving = computed(
  () => activeRequestTab.value?.saving ?? false,
);

const inheritedRequestHeaders = computed(() => {
  const view = request.value;
  if (!view) return [];
  const count = Math.max(0, view.headers.length - view.own_headers.length);
  return view.headers.slice(0, count);
});

const inheritedRequestVariables = computed(() => {
  const view = request.value;
  if (!view) return [];
  const count = Math.max(0, view.variables.length - view.own_variables.length);
  return view.variables.slice(0, count);
});

const inheritedVariableRows = computed(() =>
  variableRowsFromValues(inheritedRequestVariables.value),
);

const runningTabCount = computed(
  () => openRequestTabs.value.filter((tab) => tab.running).length,
);

function tabField<T>(
  read: (tab: RequestTabState) => T,
  write: (tab: RequestTabState, value: T) => void,
  fallback: T,
) {
  return computed<T>({
    get: () => {
      const tab = activeRequestTab.value;
      return tab ? read(tab) : fallback;
    },
    set: (value) => {
      const tab = activeRequestTab.value;
      if (tab) write(tab, value);
    },
  });
}

const request = computed<RequestView | null>(
  () => activeRequestTab.value?.request ?? null,
);
const draft = computed<RequestDraftInput | null>(
  () => activeRequestTab.value?.draft ?? null,
);
const activeTab = tabField(
  (tab) => tab.activeTab,
  (tab, value) => {
    tab.activeTab = value;
  },
  "params" as RequestTab,
);
const yamlSource = tabField(
  (tab) => tab.yamlSource,
  (tab, value) => {
    tab.yamlSource = value;
  },
  "",
);
const response = tabField(
  (tab) => tab.response,
  (tab, value) => {
    tab.response = value;
  },
  null as ResponseView | null,
);
const logs = tabField(
  (tab) => tab.logs,
  (tab, value) => {
    tab.logs = value;
  },
  [] as LogView[],
);
const error = computed<string | null>({
  get: () => activeRequestTab.value?.error ?? globalError.value,
  set: (value) => {
    if (activeRequestTab.value && !collectionViewActive.value) {
      activeRequestTab.value.error = value;
    } else {
      globalError.value = value;
    }
  },
});
const running = tabField(
  (tab) => tab.running,
  (tab, value) => {
    tab.running = value;
  },
  false,
);
const bodyUnsupported = tabField(
  (tab) => tab.bodyUnsupported,
  (tab, value) => {
    tab.bodyUnsupported = value;
  },
  false,
);
const responseTab = tabField(
  (tab) => tab.responseTab,
  (tab, value) => {
    tab.responseTab = value;
  },
  "response" as ResponseTab,
);
const responseFormat = tabField(
  (tab) => tab.responseFormat,
  (tab, value) => {
    tab.responseFormat = value;
  },
  "auto",
);
const htmlPreview = tabField(
  (tab) => tab.htmlPreview,
  (tab, value) => {
    tab.htmlPreview = value;
  },
  true,
);
const history = tabField(
  (tab) => tab.history,
  (tab, value) => {
    tab.history = value;
  },
  [] as HistoryView[],
);
const historyLoading = tabField(
  (tab) => tab.historyLoading,
  (tab, value) => {
    tab.historyLoading = value;
  },
  false,
);

const hoveredVariable = computed<VariableValueView | null>(() =>
  variableTip.value ? (variableValues.value[variableTip.value.name] ?? null) : null,
);

const workspaceName = computed(() => {
  if (workspace.value?.name) return workspace.value.name;
  const path = recentPath.value.replace(/\\/g, "/").replace(/\/+$/, "");
  return path.split("/").filter(Boolean).pop() || "My Workspace";
});

function applyWorkspaceEnvironmentResponse(response: WorkspaceEnvironmentResponse) {
  if (!workspace.value) return;
  workspace.value = {
    ...workspace.value,
    environments: response.environments,
    environment_conflicts: response.conflicts,
    collections: workspace.value.collections.map((collection) => ({
      ...collection,
      environments: response.environments,
    })),
  };
  if (response.conflicts.length > 0) {
    globalError.value = response.conflicts.join("；");
  }
}

const diagnostics = computed<DiagnosticView[]>(() => [
  ...(activeCollection.value?.diagnostics ?? []),
  ...(request.value?.diagnostics ?? []),
]);

const collectionPreScript = computed(() =>
  (activeCollection.value?.scripts ?? [])
    .filter((script) => script.stage === "before-request")
    .map((script) => script.code)
    .join("\n\n"),
);

const collectionPostScript = computed(() =>
  (activeCollection.value?.scripts ?? [])
    .filter((script) => script.stage === "after-response")
    .map((script) => script.code)
    .join("\n\n"),
);

const collectionFile = computed(() => {
  if (!activeCollection.value) return "";
  return (
    activeCollection.value.root_file ||
    `${activeCollection.value.root}/opencollection.yml`
  );
});

const collectionDiagnostics = computed(() => activeCollection.value?.diagnostics ?? []);

const collectionPreCount = computed(
  () =>
    (activeCollection.value?.scripts ?? []).filter(
      (script) => script.stage === "before-request",
    ).length,
);

const collectionPostCount = computed(
  () =>
    (activeCollection.value?.scripts ?? []).filter(
      (script) => script.stage === "after-response",
    ).length,
);

const collectionScriptDirty = computed(
  () =>
    collectionPre.value !== collectionPreOriginal.value ||
    collectionPost.value !== collectionPostOriginal.value,
);

const collectionConfigSnapshot = computed(() =>
  JSON.stringify({
    headers: collectionHeaders.value,
    variables: collectionVariables.value,
    auth: collectionAuth.value,
    settings: collectionSettings.value,
  }),
);

const collectionConfigDirty = computed(
  () => collectionConfigSnapshot.value !== collectionConfigOriginal.value,
);

const collectionDirty = computed(
  () => collectionScriptDirty.value || collectionConfigDirty.value,
);

const folderConfigSnapshot = computed(() =>
  JSON.stringify({
    headers: folderHeaders.value,
    variables: folderVariables.value,
  }),
);

const folderDirty = computed(
  () => folderConfigSnapshot.value !== folderConfigOriginal.value,
);

const contextMenuItems = computed<ContextMenuItem[]>(() =>
  contextMenu.value ? buildContextMenu(contextMenu.value.target) : [],
);

const requestTabs = computed<RequestTabDef[]>(() => {
  const tabs: RequestTabDef[] = [
    { id: "params", label: "Params" },
    { id: "body", label: "Body" },
    { id: "headers", label: "Headers", count: request.value?.headers.length ?? 0 },
    { id: "auth", label: "Auth" },
    { id: "vars", label: "Vars", count: draft.value?.variables.length ?? 0 },
    { id: "script", label: "Script" },
    { id: "assert", label: "Assert" },
    { id: "tests", label: "Tests" },
    { id: "docs", label: "Docs" },
    { id: "file", label: "File" },
    { id: "settings", label: "Settings" },
    { id: "history", label: "History" },
    { id: "yaml", label: "YAML" },
  ];
  if (diagnostics.value.length > 0) {
    tabs.push({ id: "diagnostics", label: "诊断", count: diagnostics.value.length });
  }
  return tabs;
});

const responseTabs = computed<ResponseTabDef[]>(() => [
  { id: "response", label: "Response" },
  { id: "headers", label: "Headers", count: response.value?.headers.length ?? 0 },
  { id: "timeline", label: "Timeline", count: logs.value.length },
  { id: "tests", label: "Tests" },
]);

const responseContentType = computed(() => {
  const header = response.value?.headers.find(
    ([name]) => name.toLowerCase() === "content-type",
  );
  return header?.[1]?.toLowerCase() ?? "";
});

const resolvedResponseFormat = computed<"json" | "html" | "text">(() => {
  if (responseFormat.value === "json") return "json";
  if (responseFormat.value === "html") return "html";
  if (responseFormat.value === "text") return "text";
  const contentType = responseContentType.value;
  if (contentType.includes("json")) return "json";
  if (contentType.includes("html")) return "html";
  const body = response.value?.body?.trimStart() ?? "";
  if (body.startsWith("{") || body.startsWith("[")) return "json";
  if (/^<!doctype html/i.test(body) || /^<html[\s>]/i.test(body)) return "html";
  return "text";
});

const responseBodyText = computed(() => {
  const body = response.value?.body ?? "";
  if (resolvedResponseFormat.value !== "json") return body;
  try {
    return JSON.stringify(JSON.parse(body), null, 2);
  } catch {
    return body;
  }
});

const activeRequestFolderPath = computed(() => {
  if (collectionViewActive.value) return "";
  const id = request.value?.id;
  if (!id) return "";
  const find = (items: ItemView[], parent: string): string => {
    for (const item of items) {
      if (item.kind === "request" && item.id === id) return parent;
      if (item.children.length > 0) {
        const found = find(item.children, item.kind === "folder" ? item.path : parent);
        if (found) return found;
      }
    }
    return "";
  };
  return find(activeCollection.value?.items ?? [], "");
});

const flatRows = computed<FlatRow[]>(() => {
  const collections = workspace.value?.collections ?? [];
  const query = treeFilter.value.trim().toLowerCase();
  const multiple = collections.length > 1;
  const rows: FlatRow[] = [];
  const walk = (items: ItemView[], depth: number, collectionRoot: string) => {
    for (const item of items) {
      if (query && !matchesTree(item, query)) continue;
      const key = `${collectionRoot}::${item.kind}::${item.path}`;
      const hasChildren = item.children.length > 0;
      const collapsed = !query && !expandedNodes.value.has(key);
      rows.push({
        kind: item.kind,
        collectionRoot,
        id: item.id,
        name: item.name,
        path: item.path,
        method: item.method,
        url: item.url,
        status: item.status,
        reason: item.reason,
        depth,
        hasChildren,
        collapsed,
      });
      if (hasChildren && !collapsed) walk(item.children, depth + 1, collectionRoot);
    }
  };
  for (const candidate of collections) {
    const visibleItems = query
      ? candidate.items.filter((item) => matchesTree(item, query))
      : candidate.items;
    if (query && visibleItems.length === 0) continue;
    if (multiple) {
      const key = `${candidate.root}::collection::${candidate.root}`;
      const collapsed = !query && !expandedNodes.value.has(key);
      rows.push({
        kind: "collection",
        collectionRoot: candidate.root,
        name: collectionDisplayName(candidate, collections),
        path: candidate.root,
        method: null,
        depth: 0,
        hasChildren: candidate.items.length > 0,
        collapsed,
      });
      if (collapsed) continue;
    }
    walk(visibleItems, multiple ? 1 : 0, candidate.root);
  }
  return rows;
});

function matchesTree(item: ItemView, query: string): boolean {
  if (item.name.toLowerCase().includes(query)) return true;
  if (item.method?.toLowerCase().includes(query)) return true;
  if (item.url?.toLowerCase().includes(query)) return true;
  return item.children.some((child) => matchesTree(child, query));
}

function nodeKey(row: FlatRow) {
  return `${row.collectionRoot}::${row.kind}::${row.path}`;
}

function methodColor(method?: string | null) {
  return METHOD_COLORS[(method ?? "").toUpperCase()] ?? "#343434";
}

function statusClass(status: number) {
  if (status >= 400) return "status-error";
  if (status >= 300) return "status-info";
  return "status-ok";
}

function statusText(status: number) {
  return STATUS_TEXT[status] ?? String(status);
}

function formatBytes(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatLogTime(millis: number) {
  return new Date(millis).toLocaleTimeString([], { hour12: false });
}

function flash(message: string) {
  notice.value = message;
  if (noticeTimer) clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => {
    notice.value = "";
    noticeTimer = null;
  }, 3600);
}

function openSearch() {
  sidebarVisible.value = true;
  searchOpen.value = true;
  void nextTick(() => searchInput.value?.focus());
}

function closeSearch() {
  searchOpen.value = false;
  treeFilter.value = "";
}

function toggleSearch() {
  if (searchOpen.value) closeSearch();
  else openSearch();
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") {
    closeContextMenu();
    createDialog.value = null;
    infoDialog.value = null;
    environmentEditor.value = null;
    newCollectionDialog.value = null;
    return;
  }
  const meta = event.metaKey || event.ctrlKey;
  if (isCloseTabShortcut(event)) {
    event.preventDefault();
    const tab = activeRequestTab.value;
    if (tab) closeRequestTab(tab.key);
    return;
  }
  if (meta && event.key.toLowerCase() === "k") {
    event.preventDefault();
    toggleSearch();
    return;
  }
  if (meta && event.key.toLowerCase() === "s") {
    event.preventDefault();
    if (environmentEditor.value) {
      void saveEnvironmentEditor();
      return;
    }
    if (newCollectionDialog.value) {
      void createCollection();
      return;
    }
    if (collectionViewActive.value) {
      if (collectionTab.value !== "overview") void saveCollectionScripts();
      return;
    }
    if (folderViewActive.value) {
      if (folderTab.value !== "overview") void saveFolderConfig();
      return;
    }
    void saveRequestTab(activeRequestTab.value);
    return;
  }
  if (meta && event.key === "Enter") {
    event.preventDefault();
    if (
      draft.value &&
      !running.value &&
      !collectionViewActive.value &&
      !folderViewActive.value
    ) {
      void send();
    }
  }
}

async function chooseCollection() {
  workspaceMenuOpen.value = false;
  if (restoringRecentWorkspace.value) return;
  try {
    const path = await open({
      directory: true,
      multiple: false,
      title: "选择 OpenCollection 工作区，或 Postman Native Git v3 目录",
    });
    if (typeof path !== "string") return;
    const choices = await invoke<PostmanNativeCollectionChoice[]>(
      "list_postman_native_git_collections",
      { path },
    );
    if (choices.length) {
      await offerPostmanNativeImport(choices);
      return;
    }
    const looksLikePostman = await invoke<boolean>(
      "looks_like_postman_native_workspace",
      { path },
    );
    if (looksLikePostman) {
      throw new Error(
        "检测到 Postman Native Git v3 目录，但缺少有效的 Workspace manifest 或顶层 Collection；源目录未修改。",
      );
    }
    await loadCollectionPath(path);
  } catch (caught) {
    error.value = String(caught);
  }
}

async function createWorkspace() {
  workspaceMenuOpen.value = false;
  try {
    const parentPath = await open({
      directory: true,
      multiple: false,
      title: "选择 Workspace 的上级目录",
    });
    if (typeof parentPath !== "string") return;
    const name = window.prompt("Workspace 名称", "My Workspace")?.trim();
    if (!name) return;
    const folderName = window.prompt("Workspace 文件夹名称", name)?.trim();
    if (!folderName) return;
    const path = await invoke<string>("create_workspace", {
      parentPath,
      folderName,
      name,
    });
    await loadCollectionPath(path);
    flash("Workspace 已创建");
  } catch (caught) {
    globalError.value = `无法创建 Workspace：${String(caught)}`;
  }
}

async function renameWorkspace() {
  workspaceMenuOpen.value = false;
  if (!workspace.value || !recentPath.value) return;
  const name = window.prompt("Workspace 名称", workspace.value.name)?.trim();
  if (!name || name === workspace.value.name) return;
  try {
    const renamed = await invoke<string>("rename_workspace", {
      path: recentPath.value,
      name,
    });
    workspace.value = { ...workspace.value, name: renamed };
    const existing = recentWorkspaces.value.find(
      (entry) => entry.path === recentPath.value,
    ) ?? {
      path: recentPath.value,
      exists: true,
      environment: workspaceEnvironment.value,
      environments: {},
      tabs: [],
      active_tab: null,
      name: workspaceDisplayName(recentPath.value),
    };
    recentWorkspaces.value = upsertRecentWorkspace(recentWorkspaces.value, {
      ...existing,
      name: renamed,
    });
    flash("Workspace 已重命名");
  } catch (caught) {
    globalError.value = `无法重命名 Workspace：${String(caught)}`;
  }
}

async function openRecentWorkspace(entry: RecentWorkspaceView) {
  workspaceMenuOpen.value = false;
  workspaceManagerOpen.value = false;
  await loadCollectionPath(
    entry.path,
    entry.environment
      ? { "__workspace__": entry.environment }
      : entry.environments,
    false,
    entry.tabs ?? [],
    entry.active_tab ?? null,
    true,
  );
}

async function removeRecentWorkspaceEntry(entry: RecentWorkspaceView) {
  const removingCurrent = entry.path === recentPath.value;
  if (removingCurrent) {
    const dirtyTabs = openRequestTabs.value.filter(requestTabDirty);
    const dirtyView =
      (collectionViewActive.value && collectionDirty.value) ||
      (folderViewActive.value && folderDirty.value);
    if (
      (dirtyTabs.length > 0 || dirtyView) &&
      !window.confirm(
        "当前 Workspace 有未保存修改，移除最近记录并关闭它会丢弃这些修改。继续吗？",
      )
    ) {
      return;
    }
  }
  if (
    !window.confirm(
      `只从最近 Workspace 列表移除“${entry.name}”，不会删除磁盘文件。继续吗？`,
    )
  ) {
    return;
  }
  try {
    const state = await invoke<RecentWorkspacesView>("remove_recent_workspace", {
      path: entry.path,
    });
    recentWorkspaces.value = removeRecentWorkspace(
      state.workspaces,
      entry.path,
    );
    if (removingCurrent) {
      workspace.value = null;
      recentPath.value = "";
      activeCollectionRoot.value = "";
      openRequestTabs.value = [];
      activeRequestTabKey.value = "";
      collectionViewActive.value = false;
      folderViewActive.value = false;
      activeFolderRow.value = null;
      globalError.value = null;
    }
    flash("已从最近 Workspace 移除，文件未删除");
  } catch (caught) {
    globalError.value = `无法移除最近 Workspace：${String(caught)}`;
  }
}

async function offerPostmanNativeImport(
  choices: PostmanNativeCollectionChoice[],
) {
  try {
    let targetMode: "current" | "new" = "current";
    let parentPath = recentPath.value;
    let workspaceParentPath: string | undefined;
    let workspaceName: string | undefined;
    let workspaceFolderName: string | undefined;
    if (!workspace.value || !recentPath.value) {
      targetMode = "new";
      const selectedParent = await open({
        directory: true,
        multiple: false,
        title: "选择新 Trove Workspace 的上级目录",
      });
      if (typeof selectedParent !== "string") return;
      workspaceParentPath = selectedParent;
      workspaceName = window.prompt("导入 Workspace 名称", "Imported Workspace")?.trim();
      if (!workspaceName) return;
      workspaceFolderName = window.prompt("导入 Workspace 文件夹名称", workspaceName)?.trim();
      if (!workspaceFolderName) return;
      parentPath = "";
    }
    await showPostmanNativeImportDialog(
      parentPath,
      choices,
      choices[0].path,
      targetMode,
      workspaceParentPath,
      workspaceName,
      workspaceFolderName,
    );
  } catch (caught) {
    globalError.value = `无法导入 Postman Native Git v3 集合：${String(caught)}`;
  }
}

async function importWorkspace() {
  workspaceMenuOpen.value = false;
  await chooseCollection();
}

function defaultNewCollectionParent(): string | null {
  return workspace.value && recentPath.value ? recentPath.value : null;
}

async function openNewCollectionDialog() {
  collectionMenuOpen.value = false;
  if (!workspace.value || !recentPath.value) {
    globalError.value = "请先创建或打开 Workspace，再新建 Collection。";
    return;
  }
  const defaultParent = defaultNewCollectionParent();
  if (!defaultParent) return;
  newCollectionDialog.value = {
    parentPath: defaultParent,
    name: "New Collection",
    folderName: "",
  };
}

async function createCollection() {
  const dialog = newCollectionDialog.value;
  if (!dialog || newCollectionSaving.value) return;
  const name = dialog.name.trim();
  if (!name) {
    globalError.value = "集合名称不能为空。";
    return;
  }
  const folderName = effectiveCollectionFolderName(dialog);
  if (
    folderName === "." ||
    folderName === ".." ||
    folderName.includes("/") ||
    folderName.includes("\\") ||
    /[\u0000-\u001f]/.test(folderName)
  ) {
    globalError.value = "文件夹名称不能包含路径分隔符、点路径或控制字符。";
    return;
  }
  newCollectionSaving.value = true;
  try {
    if (!confirmDiscardWorkspaceChanges()) return;
    const createdPath = await invoke<string>("create_collection", {
      parentPath: dialog.parentPath,
      name,
      folderName,
    });
    const reloaded = await loadCollectionPath(
      dialog.parentPath,
      {},
      false,
      [],
      null,
      false,
      true,
    );
    if (!reloaded) return;
    newCollectionDialog.value = null;
    const created = workspace.value?.collections.find(
      (collection) => collection.root === createdPath,
    );
    if (created) showCollection(created.root, true);
    const createdFolderName = pathBasename(createdPath);
    flash(
      createdFolderName === folderName
        ? "集合已创建"
        : `目标目录已存在，已创建为 ${createdFolderName}`,
    );
  } catch (caught) {
    globalError.value = String(caught);
  } finally {
    newCollectionSaving.value = false;
  }
}

async function addExistingCollection() {
  collectionMenuOpen.value = false;
  addMenuOpen.value = false;
  if (!recentPath.value || !workspace.value) return;
  if (!confirmDiscardWorkspaceChanges()) return;
  try {
    const collectionPath = await open({
      directory: true,
      multiple: false,
      title: "选择要添加到当前 Workspace 的 Collection",
    });
    if (typeof collectionPath !== "string") return;
    await invoke("add_collection_member", {
      workspacePath: recentPath.value,
      collectionPath,
    });
    const reloaded = await loadCollectionPath(
      recentPath.value,
      {},
      false,
      [],
      null,
      false,
      true,
    );
    if (!reloaded) return;
    flash("Collection 已添加到 Workspace");
  } catch (caught) {
    globalError.value = `无法添加 Collection：${String(caught)}`;
  }
}

async function removeActiveCollectionMember() {
  collectionMenuOpen.value = false;
  if (!recentPath.value || !activeCollectionRoot.value || !workspace.value) return;
  if (
    !window.confirm(
      `只从 Workspace 移除“${activeCollectionDisplayName.value}”，不会删除 Collection 文件。继续吗？`,
    )
  ) {
    return;
  }
  if (!confirmDiscardWorkspaceChanges()) return;
  try {
    await invoke("remove_collection_member", {
      workspacePath: recentPath.value,
      collectionPath: activeCollectionRoot.value,
    });
    const reloaded = await loadCollectionPath(
      recentPath.value,
      {},
      false,
      [],
      null,
      false,
      true,
    );
    if (!reloaded) return;
    flash("Collection 已从 Workspace 移除，文件未删除");
  } catch (caught) {
    globalError.value = `无法移除 Collection：${String(caught)}`;
  }
}

async function moveActiveCollection(delta: -1 | 1) {
  collectionMenuOpen.value = false;
  if (!recentPath.value || !workspace.value || !activeCollectionRoot.value) return;
  const paths = workspace.value.collections.map((collection) => collection.root);
  const index = paths.indexOf(activeCollectionRoot.value);
  const next = index + delta;
  if (index < 0 || next < 0 || next >= paths.length) return;
  const reorderedPaths = moveWorkspaceMember(paths, index, delta);
  if (!confirmDiscardWorkspaceChanges()) return;
  try {
    await invoke("reorder_collection_members", {
      workspacePath: recentPath.value,
      collectionPaths: reorderedPaths,
    });
    const reloaded = await loadCollectionPath(
      recentPath.value,
      {},
      false,
      [],
      null,
      false,
      true,
    );
    if (!reloaded) return;
    flash("Collection 顺序已更新");
  } catch (caught) {
    globalError.value = `无法调整 Collection 顺序：${String(caught)}`;
  }
}

function effectiveCollectionFolderName(dialog: NewCollectionDialogState): string {
  return dialog.folderName.trim() || dialog.name.trim() || "New Collection";
}

function newCollectionTargetPath(dialog: NewCollectionDialogState): string {
  const parentPath = dialog.parentPath.replace(/[\\/]+$/, "");
  return `${parentPath}/${effectiveCollectionFolderName(dialog)}`;
}

async function openPostmanImportDialog(collectionRoot: string) {
  const collection = workspace.value?.collections.find((item) => item.root === collectionRoot);
  if (!collection) return;
  try {
    const selected = await open({
      directory: false,
      multiple: false,
      filters: [{ name: "Postman JSON", extensions: ["json"] }],
      title: "选择 Postman collection JSON",
    });
    if (typeof selected !== "string") return;
    const source = await invoke<string>("read_text_file", { path: selected });
    const converted = convertPostmanToOpenCollection(JSON.parse(source));
    const infoName = converted.document.info?.name?.trim();
    const fileName = selected.replace(/\\/g, "/").split("/").pop() ?? "Imported Collection.json";
    postmanImportDialog.value = {
      parentPath: parentDirectory(collection.root),
      name: infoName || fileName.replace(/\.json$/i, "") || "Imported Collection",
      source: stringifyYaml(converted.document, { lineWidth: 0 }),
      warnings: converted.warnings,
      format: "postman-json",
    };
  } catch (caught) {
    globalError.value = `无法导入 Postman JSON：${String(caught)}`;
  }
}

async function openPostmanNativeGitImportDialog(collectionRoot: string) {
  const collection = workspace.value?.collections.find((item) => item.root === collectionRoot);
  if (!collection) return;
  try {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "选择 Postman Native Git v3 集合目录（或包含 collections 的上级目录）",
    });
    if (typeof selected !== "string") return;
    const choices = await invoke<PostmanNativeCollectionChoice[]>(
      "list_postman_native_git_collections",
      { path: selected },
    );
    if (!choices.length) {
      throw new Error(
        "所选目录不包含 Postman 集合（缺少 .resources/definition.yaml）。请选择集合目录、collections 目录或包含 postman/collections 的工作区根目录。",
      );
    }
    await showPostmanNativeImportDialog(
      recentPath.value,
      choices,
      choices[0].path,
      "current",
      undefined,
      undefined,
      undefined,
    );
  } catch (caught) {
    globalError.value = `无法导入 Postman Native Git v3 集合：${String(caught)}`;
  }
}

async function showPostmanNativeImportDialog(
  parentPath: string,
  choices: PostmanNativeCollectionChoice[],
  sourcePath: string,
  targetMode: "current" | "new" = "current",
  workspaceParentPath?: string,
  workspaceName?: string,
  workspaceFolderName?: string,
) {
  const input = await invoke<ConvertPostmanNativeGitV3Input>(
    "read_postman_native_git_source",
    { path: sourcePath },
  );
  const converted = convertPostmanNativeGitV3(input);
  const infoName = converted.document.info?.name?.trim();
  const directoryName = sourcePath.replace(/\\/g, "/").split("/").filter(Boolean).pop();
  const warnings = [...converted.warnings];
  if (choices.some((choice) => choice.manifestBased === false)) {
    warnings.push("来源目录没有 Postman Workspace manifest，已使用 collections 目录降级扫描。");
  }
  postmanImportDialog.value = {
    parentPath,
    name: infoName || directoryName || "Imported Collection",
    source: stringifyYaml(converted.document, { lineWidth: 0 }),
    warnings,
    format: "postman-native-git-v3",
    sourcePath,
    sourceChoices: choices.length > 1 ? choices : undefined,
    selectedSourcePaths: choices.map((choice) => choice.path),
    targetMode,
    workspaceParentPath,
    workspaceName,
    workspaceFolderName,
  };
}

function togglePostmanNativeChoice(path: string) {
  const dialog = postmanImportDialog.value;
  if (!dialog) return;
  const selected = new Set(dialog.selectedSourcePaths ?? []);
  if (selected.has(path)) {
    selected.delete(path);
  } else {
    selected.add(path);
  }
  if (selected.size === 0) {
    globalError.value = "至少选择一个 Postman Collection。";
    return;
  }
  dialog.selectedSourcePaths = [...selected];
}

function postmanImportTargetPath(dialog: PostmanImportDialogState): string {
  if (dialog.targetMode === "new" && dialog.workspaceParentPath && dialog.workspaceFolderName) {
    return `${dialog.workspaceParentPath.replace(/[\\/]+$/, "")}/${dialog.workspaceFolderName}`;
  }
  const parentPath = dialog.parentPath.replace(/[\\/]+$/, "");
  return `${parentPath}/${dialog.name.trim()}`;
}

async function submitPostmanImport() {
  const dialog = postmanImportDialog.value;
  if (!dialog || postmanImportSaving.value) return;
  if (!dialog.name.trim()) {
    globalError.value = "集合名称不能为空。";
    return;
  }
  postmanImportSaving.value = true;
  try {
    if (dialog.format === "postman-native-git-v3") {
      const selectedPaths = dialog.selectedSourcePaths?.length
        ? dialog.selectedSourcePaths
        : dialog.sourcePath
          ? [dialog.sourcePath]
          : [];
      if (!selectedPaths.length) throw new Error("至少选择一个 Postman Collection。");
      const usedNames = new Set<string>();
      const warnings: string[] = [];
      const convertedImports: Array<{ name: string; source: string }> = [];
      for (const sourcePath of selectedPaths) {
        const input = await invoke<ConvertPostmanNativeGitV3Input>(
          "read_postman_native_git_source",
          { path: sourcePath },
        );
        const converted = convertPostmanNativeGitV3(input);
        warnings.push(...converted.warnings);
        const fallback = sourcePath.replace(/\\/g, "/").split("/").filter(Boolean).pop() || "Imported Collection";
        const baseName = selectedPaths.length === 1
          ? dialog.name.trim()
          : converted.document.info?.name?.trim() || fallback;
        let name = baseName || "Imported Collection";
        let suffix = 2;
        while (usedNames.has(name)) name = `${baseName} (${suffix++})`;
        usedNames.add(name);
        convertedImports.push({
          name,
          source: stringifyYaml(converted.document, { lineWidth: 0 }),
        });
      }
      let targetPath = dialog.parentPath;
      const result = await invoke<{ workspace_path: string; paths: string[] }>(
        "import_postman_collections",
        {
        parentPath: targetPath,
          items: convertedImports,
          newWorkspace:
            dialog.targetMode === "new"
              ? {
                  parentPath: dialog.workspaceParentPath!,
                  folderName: dialog.workspaceFolderName!,
                  name: dialog.workspaceName!,
                }
              : null,
        },
      );
      targetPath = result.workspace_path;
      postmanImportDialog.value = null;
      const reloaded = await loadCollectionPath(targetPath);
      if (warnings.length) {
        globalError.value = `导入完成，但有 ${new Set(warnings).size} 条字段提示。`;
      }
      flash(reloaded ? "Postman Workspace 已导入" : "导入已写入，但当前界面未刷新");
      return;
    }
    const result = await invoke<{ path: string }>("import_postman_collection", {
      parentPath: dialog.parentPath,
      name: dialog.name.trim(),
      source: dialog.source,
    });
    postmanImportDialog.value = null;
    const reloaded = await loadCollectionPath(dialog.parentPath);
    if (reloaded && workspace.value?.collections.some((collection) => collection.root === result.path)) {
      showCollection(result.path, true);
    }
    flash(reloaded ? "Postman collection 已导入" : "集合已写入，但当前界面未刷新");
    if (!reloaded && !globalError.value) {
      globalError.value = "集合已写入；当前有未保存修改，请稍后手动重新加载工作区。";
    }
    if (dialog.warnings.length) {
      const warning = `导入完成，但有 ${dialog.warnings.length} 条字段提示。`;
      globalError.value = globalError.value ? `${globalError.value}；${warning}` : warning;
    }
  } catch (caught) {
    globalError.value = String(caught);
  } finally {
    postmanImportSaving.value = false;
  }
}

async function exportPostmanCollection(collectionRoot: string) {
  try {
    const result = await invoke<{ json: string; warnings: string[] }>("export_postman_collection", {
      collectionRoot,
    });
    const collection = workspace.value?.collections.find((item) => item.root === collectionRoot);
    const defaultName = `${collection?.name || "collection"}.postman_collection.json`;
    const target = await saveFileDialog({
      defaultPath: defaultName,
      filters: [{ name: "Postman JSON", extensions: ["json"] }],
      title: "导出为 Postman collection JSON",
    });
    if (typeof target !== "string") return;
    await invoke("write_text_file", { path: target, source: result.json });
    flash("Postman collection 已导出");
    if (result.warnings.length) {
      globalError.value = `导出完成，但有 ${result.warnings.length} 条字段提示。`;
    }
  } catch (caught) {
    globalError.value = `无法导出 Postman JSON：${String(caught)}`;
  }
}

async function loadCollectionPath(
  path: string,
  restoredEnvironments: Record<string, string> = {},
  restoring = false,
  restoredTabs: RecentTabView[] = [],
  restoredActiveTab: number | null = null,
  restoreState = restoring,
  skipDirtyConfirmation = false,
): Promise<boolean> {
  if (!restoring && !skipDirtyConfirmation && !confirmDiscardWorkspaceChanges()) {
    return false;
  }
  openingWorkspace.value = true;
  loading.value = true;
  globalError.value = null;
  collectionMenuOpen.value = false;
  try {
    const view = await invoke<WorkspaceView>("open_collection", { path });
    workspace.value = view;
    treeFilter.value = "";
    searchOpen.value = false;
    const restoredActiveRoot =
      restoredActiveTab !== null && restoredTabs[restoredActiveTab]
        ? restoredTabs[restoredActiveTab].collection_root
        : "";
    workspaceEnvironment.value = selectWorkspaceEnvironment(
      view.environments,
      restoredEnvironments["__workspace__"] ?? "",
      restoredEnvironments,
      restoredActiveRoot,
    );
    recentPath.value = view.root;
    openRequestTabs.value = [];
    activeRequestTabKey.value = "";
    pendingEvents.clear();
    collectionViewActive.value = false;
    folderViewActive.value = false;
    activeFolderRow.value = null;
    const firstCollection = view.collections[0];
    activeCollectionRoot.value = firstCollection?.root ?? "";
    if (restoreState && restoredTabs.length > 0) {
      restoringTabs = true;
      try {
        for (const restored of restoredTabs) {
          if (
            !view.collections.some(
              (collection) => collection.root === restored.collection_root,
            )
          ) {
            continue;
          }
          const tab = await selectRequest(
            restored.collection_root,
            restored.request_id,
          );
          if (!tab) continue;
        }
      } finally {
        restoringTabs = false;
      }
      const activeRestored =
        restoredActiveTab !== null &&
        restoredActiveTab >= 0 &&
        restoredActiveTab < restoredTabs.length
          ? restoredTabs[restoredActiveTab]
          : null;
      const activeKey = activeRestored
        ? requestTabKey(
            activeRestored.collection_root,
            activeRestored.request_id,
          )
        : "";
      const activeTab =
        openRequestTabs.value.find((tab) => tab.key === activeKey) ??
        openRequestTabs.value[0];
      if (activeTab) {
        activateRequestTab(activeTab.key);
      } else {
        const firstRequest = firstCollection
          ? firstRequestId(firstCollection.items)
          : null;
        if (firstCollection && firstRequest) {
          await selectRequest(firstCollection.root, firstRequest);
        } else if (firstCollection) {
          showCollection(firstCollection.root);
        }
      }
    } else {
      const firstRequest = firstCollection
        ? firstRequestId(firstCollection.items)
        : null;
      if (firstCollection && firstRequest) {
        await selectRequest(firstCollection.root, firstRequest);
      } else if (firstCollection) {
        showCollection(firstCollection.root);
      }
    }
    const persistenceError = await persistRecentWorkspace();
    if (view.failures.length > 0) {
      globalError.value = `以下集合打开失败：${view.failures
        .map((failure) => `${failure.path}: ${failure.error}`)
        .join("；")}`;
    }
    if (persistenceError) {
      globalError.value = globalError.value
        ? `${globalError.value}；${persistenceError}`
        : persistenceError;
    }
    if (view.environment_conflicts.length > 0) {
      globalError.value = globalError.value
        ? `${globalError.value}；${view.environment_conflicts.join("；")}`
        : view.environment_conflicts.join("；");
    }
    return true;
  } catch (caught) {
    const message = String(caught);
    if (restoring) {
      globalError.value = `上次打开的路径无法恢复：${message}`;
    } else if (message.includes("no OpenCollection found")) {
      globalError.value = `在 ${path} 未找到 OpenCollection 集合。如需在这里新建集合，请使用 + → 新建集合，上级目录选 ${parentDirectory(path)}，文件夹名称填 ${pathBasename(path)}。`;
    } else {
      globalError.value = message;
    }
    return false;
  } finally {
    openingWorkspace.value = false;
    loading.value = false;
  }
}

function confirmDiscardWorkspaceChanges(): boolean {
  const dirtyTabs = openRequestTabs.value.filter(requestTabDirty);
  const dirtyView =
    (collectionViewActive.value && collectionDirty.value) ||
    (folderViewActive.value && folderDirty.value);
  if (dirtyTabs.length === 0 && !dirtyView) return true;
  return window.confirm(
    dirtyTabs.length > 0
      ? `有 ${dirtyTabs.length} 个请求页签或当前配置存在未保存修改，重新加载 Workspace 会丢弃这些修改。继续吗？`
      : "当前集合或文件夹配置存在未保存修改，重新加载 Workspace 会丢弃这些修改。继续吗？",
  );
}

async function persistRecentWorkspace(): Promise<string | null> {
  if (!recentPath.value || !workspace.value) return null;
  try {
    const activeIndex = openRequestTabs.value.findIndex(
      (tab) => tab.key === activeRequestTabKey.value,
    );
    await invoke("save_recent_workspace", {
      path: recentPath.value,
      name: workspace.value.name,
      environment: workspaceEnvironment.value,
      environments: {},
      tabs: openRequestTabs.value.map((tab) => ({
        collection_root: tab.collectionRoot,
        request_id: tab.request.id,
      })),
      activeTab: activeIndex >= 0 ? activeIndex : null,
    });
    recentWorkspaces.value = upsertRecentWorkspace(recentWorkspaces.value, {
      name: workspace.value.name,
      path: recentPath.value,
      exists: true,
      environment: workspaceEnvironment.value,
      environments: {},
      tabs: openRequestTabs.value.map((tab) => ({
        collection_root: tab.collectionRoot,
        request_id: tab.request.id,
      })),
      active_tab: activeIndex >= 0 ? activeIndex : null,
    });
    return null;
  } catch (caught) {
    return `无法保存最近打开的集合：${String(caught)}`;
  }
}

let recentPersistTimer: ReturnType<typeof setTimeout> | null = null;

function schedulePersistRecentWorkspace() {
  if (recentPersistTimer) clearTimeout(recentPersistTimer);
  recentPersistTimer = setTimeout(() => {
    recentPersistTimer = null;
    void persistRecentWorkspace().then((persistenceError) => {
      if (persistenceError) globalError.value = persistenceError;
    });
  }, 250);
}

function firstRequestId(items: ItemView[]): string | null {
  for (const item of items) {
    if (item.kind === "request" && item.id) return item.id;
    const nested = firstRequestId(item.children);
    if (nested) return nested;
  }
  return null;
}

function toggleNode(row: FlatRow) {
  if (!row.hasChildren || treeFilter.value.trim()) return;
  const key = nodeKey(row);
  const next = new Set(expandedNodes.value);
  if (next.has(key)) {
    next.delete(key);
  } else {
    next.add(key);
  }
  expandedNodes.value = next;
}

function closeContextMenu() {
  contextMenu.value = null;
}

function showContextMenu(
  event: MouseEvent,
  target: ContextMenuTarget,
  row: FlatRow | null = null,
  tabKey: string | null = null,
) {
  event.preventDefault();
  event.stopPropagation();
  const width = 218;
  const height = target === "request" || target === "toolbar" ? 360 : 260;
  contextMenu.value = {
    target,
    row,
    tabKey,
    left: Math.min(event.clientX, Math.max(8, window.innerWidth - width - 8)),
    top: Math.min(event.clientY, Math.max(8, window.innerHeight - height - 8)),
  };
  collectionMenuOpen.value = false;
}

function rowAbsolutePath(row: FlatRow): string {
  if (row.kind === "collection") {
    return row.collectionRoot;
  }
  return itemAbsolutePath(row.collectionRoot, row.kind, row.path);
}

function rowMenuTarget(row: FlatRow): ContextMenuTarget {
  if (row.kind === "collection" || row.kind === "folder") return row.kind;
  return "request";
}

function relativeRowPath(row: FlatRow): string {
  if (row.kind === "collection") return "";
  const absolute = rowAbsolutePath(row).replace(/\\/g, "/");
  const root = row.collectionRoot.replace(/\\/g, "/").replace(/\/+$/, "");
  return absolute.startsWith(`${root}/`) ? absolute.slice(root.length + 1) : row.path;
}

function rowParentPath(row: FlatRow): string {
  return itemParentPath(row.kind, relativeRowPath(row));
}

function rowHasRunningTab(row: FlatRow): boolean {
  if (row.kind === "request") {
    return Boolean(row.id && openRequestTabs.value.find(
      (tab) => tab.collectionRoot === row.collectionRoot && tab.request.id === row.id && tab.running,
    ));
  }
  if (row.kind === "folder" || row.kind === "collection") {
    const root = row.kind === "collection" ? "" : `${relativeRowPath(row).replace(/\/+$/, "")}/`;
    return openRequestTabs.value.some((tab) => {
      if (!tab.running || tab.collectionRoot !== row.collectionRoot) return false;
      const requestPath = relativeRowPath({
        kind: "request",
        collectionRoot: tab.collectionRoot,
        id: tab.request.id,
        name: tab.request.name,
        path: tab.request.path,
        method: tab.request.method,
        status: tab.request.status,
        reason: null,
        depth: 0,
        hasChildren: false,
        collapsed: false,
      });
      return row.kind === "collection" || requestPath === root.slice(0, -1) || requestPath.startsWith(root);
    });
  }
  return false;
}

function contextItemDisabled(id: string): boolean {
  const menu = contextMenu.value;
  if (!menu) return true;
  if (id === "delete" || id === "rename" || id === "clone") {
    if (menu.row?.kind === "unsupported") return true;
    return menu.row ? rowHasRunningTab(menu.row) : Boolean(menu.tabKey && openRequestTabs.value.find((tab) => tab.key === menu.tabKey)?.running);
  }
  if (id === "send") {
    return menu.row?.kind !== "request" || rowHasRunningTab(menu.row);
  }
  if (id === "run") {
    return !menu.row || rowHasRunningTab(menu.row);
  }
  if (id === "paste") {
    return (
      !menu.row ||
      !["collection", "folder"].includes(menu.row.kind) ||
      !clipboardRow.value ||
      clipboardRow.value.collectionRoot !== menu.row.collectionRoot ||
      rowHasRunningTab(menu.row)
    );
  }
  if (id === "copy") {
    return menu.row?.kind !== "request" && menu.row?.kind !== "folder";
  }
  if (id === "generate-code") {
    return menu.row?.kind !== "request" && !menu.tabKey;
  }
  if (id === "close-tab") {
    const key = menu.tabKey || (menu.row?.kind === "request" && menu.row.id
      ? requestTabKey(menu.row.collectionRoot, menu.row.id)
      : "");
    return !key || Boolean(openRequestTabs.value.find((tab) => tab.key === key)?.running) || !openRequestTabs.value.some((tab) => tab.key === key);
  }
  return false;
}

function openInfoForRow(row: FlatRow) {
  const collection = workspace.value?.collections.find((item) => item.root === row.collectionRoot);
  const details: Array<{ label: string; value: string }> = [
    { label: "类型", value: row.kind === "collection" ? "集合" : row.kind === "folder" ? "文件夹" : "请求" },
    { label: "名称", value: row.name },
    { label: "路径", value: rowAbsolutePath(row) },
  ];
  if (row.kind === "request") {
    const tab = row.id
      ? openRequestTabs.value.find(
          (entry) => entry.collectionRoot === row.collectionRoot && entry.request.id === row.id,
        )
      : undefined;
    const requestView = tab?.request;
    details.push(
      { label: "方法", value: row.method || requestView?.method || "" },
      { label: "URL", value: requestView?.url || "" },
      { label: "状态", value: row.status || requestView?.status || "" },
      { label: "Hash", value: requestView?.hash || "" },
    );
    if (requestView?.diagnostics.length) details.push({ label: "诊断", value: String(requestView.diagnostics.length) });
  } else if (collection) {
    details.push({
      label: "集合",
      value: collectionDisplayName(collection, workspace.value?.collections ?? []),
    });
  }
  infoDialog.value = { title: row.name, rows: details.filter((item) => item.value) };
}

function openInfoForTab(tabKey: string) {
  const tab = openRequestTabs.value.find((entry) => entry.key === tabKey);
  if (!tab) return;
  openInfoForRow({
    kind: "request",
    collectionRoot: tab.collectionRoot,
    id: tab.request.id,
    name: tab.request.name,
    path: tab.request.path,
    method: tab.request.method,
    status: tab.request.status,
    reason: null,
    depth: 0,
    hasChildren: false,
    collapsed: false,
  });
}

function selectRow(row: FlatRow) {
  if (restoringRecentWorkspace.value) return;
  if (row.kind === "collection") {
    showCollection(row.collectionRoot);
    return;
  }
  if (row.kind === "folder") {
    toggleNode(row);
    return;
  }
  if (row.kind === "request" && row.id) {
    void selectRequest(row.collectionRoot, row.id);
  }
}

function confirmDiscardConfigEdits(): boolean {
  if (collectionViewActive.value && collectionDirty.value) {
    return window.confirm("集合配置有未保存修改，离开会丢失。继续吗？");
  }
  if (folderViewActive.value && folderDirty.value) {
    return window.confirm("文件夹配置有未保存修改，离开会丢失。继续吗？");
  }
  return true;
}

async function showCollection(root: string, force = false, preserveTab = false) {
  const candidate = workspace.value?.collections.find((entry) => entry.root === root);
  if (!candidate) return;
  if (!force && collectionViewActive.value && root === activeCollectionRoot.value && !preserveTab) return;
  if (
    !force &&
    !preserveTab &&
    (collectionViewActive.value || folderViewActive.value) &&
    !confirmDiscardConfigEdits()
  ) {
    return;
  }
  activeCollectionRoot.value = root;
  collectionViewActive.value = true;
  folderViewActive.value = false;
  activeFolderRow.value = null;
  if (!preserveTab) collectionTab.value = "scripts";
  globalError.value = null;
  bulkEdit.value = false;
  bulkText.value = "";
  hideVariableTip();
  collectionSource.value = candidate.source;
  collectionHash.value = candidate.hash;
  collectionPre.value = scriptsForStage(candidate.scripts, "before-request");
  collectionPost.value = scriptsForStage(candidate.scripts, "after-response");
  collectionPreOriginal.value = collectionPre.value;
  collectionPostOriginal.value = collectionPost.value;
  collectionHeaders.value = headerRowsFromValues(candidate.headers);
  collectionVariables.value = variableRowsFromValues(candidate.variables);
  collectionAuth.value = authModelFromValue(candidate.auth);
  collectionSettings.value = settingsModelFromValue(candidate.settings);
  collectionConfigOriginal.value = collectionConfigSnapshot.value;
  collectionMenuOpen.value = false;
}

async function showFolder(row: FlatRow, preserveTab = false) {
  const switchingFolder =
    folderViewActive.value &&
    activeFolderRow.value &&
    relativeRowPath(activeFolderRow.value) !== relativeRowPath(row);
  if (
    !preserveTab &&
    (collectionViewActive.value ||
      switchingFolder ||
      (folderViewActive.value && folderDirty.value)) &&
    !confirmDiscardConfigEdits()
  ) {
    return;
  }
  try {
    loading.value = true;
    const config = await invoke<FolderConfigView>("get_folder_config", {
      collectionRoot: row.collectionRoot,
      path: relativeRowPath(row),
    });
    activeCollectionRoot.value = row.collectionRoot;
    activeFolderRow.value = row;
    folderConfig.value = config;
    collectionViewActive.value = false;
    folderViewActive.value = true;
    if (!preserveTab) folderTab.value = "headers";
    folderHeaders.value = headerRowsFromValues(config.headers);
    folderVariables.value = variableRowsFromValues(config.variables);
    folderConfigOriginal.value = folderConfigSnapshot.value;
    collectionMenuOpen.value = false;
    hideVariableTip();
  } catch (caught) {
    globalError.value = `无法读取文件夹配置：${String(caught)}`;
  } finally {
    loading.value = false;
  }
}

async function saveFolderConfig() {
  const row = activeFolderRow.value;
  const config = folderConfig.value;
  if (!row || !config || !folderDirty.value) return;
  folderSaving.value = true;
  globalError.value = null;
  try {
    const source = updateConfigDocument(config.source, {
      headersPath: ["request", "headers"],
      headers: folderHeaders.value,
      variablesPath: ["request", "variables"],
      variables: folderVariables.value.map((variable) =>
        variable.secret ? { ...variable, value: "" } : variable,
      ),
    });
    await invoke("save_folder_config", {
      collectionRoot: row.collectionRoot,
      path: relativeRowPath(row),
      source,
      expectedHash: config.hash || null,
    });
    await reloadCollection(row.collectionRoot);
    flash("文件夹配置已保存");
  } catch (caught) {
    globalError.value = String(caught);
  } finally {
    folderSaving.value = false;
  }
}

function scriptsForStage(scripts: ScriptView[], stage: string) {
  return scripts
    .filter((script) => script.stage === stage)
    .map((script) => script.code)
    .join("\n\n");
}

function collectionName(root: string) {
  return (
    workspace.value?.collections.find((entry) => entry.root === root)?.name ||
    root
  );
}

function switchCollection(root: string) {
  collectionMenuOpen.value = false;
  showCollection(root);
}

async function selectRequest(collectionRoot: string, id: string): Promise<RequestTabState | null> {
  if (
    (collectionViewActive.value || folderViewActive.value) &&
    !confirmDiscardConfigEdits()
  ) {
    return null;
  }
  collectionViewActive.value = false;
  folderViewActive.value = false;
  const key = requestTabKey(collectionRoot, id);
  if (openRequestTabs.value.some((tab) => tab.key === key)) {
    activateRequestTab(key);
    return openRequestTabs.value.find((tab) => tab.key === key) ?? null;
  }
  try {
    loading.value = true;
    globalError.value = null;
    collectionMenuOpen.value = false;
    const view = await invoke<RequestView>("get_request", {
      collectionRoot,
      requestId: id,
    });
    const result = openTab(
      openRequestTabs.value,
      createRequestTab(collectionRoot, view),
    );
    openRequestTabs.value = result.tabs;
    activateRequestTab(result.key);
    return openRequestTabs.value.find((tab) => tab.key === result.key) ?? null;
  } catch (caught) {
    if (!restoringTabs) globalError.value = String(caught);
    return null;
  } finally {
    loading.value = false;
  }
}

async function reloadCollection(root: string, focusRequestId?: string) {
  try {
    loading.value = true;
    const refreshed = await invoke<CollectionView>("reload_collection", {
      collectionRoot: root,
    });
    if (!workspace.value) return;
    workspace.value = {
      ...workspace.value,
      collections: workspace.value.collections.map((candidate) =>
        candidate.root === root ? refreshed : candidate,
      ),
    };
    if (!workspace.value.environments.some((item) => item.name === workspaceEnvironment.value)) {
      workspaceEnvironment.value = workspace.value.environments[0]?.name ?? "";
    }
    if (collectionViewActive.value && activeCollectionRoot.value === root) {
      showCollection(root, true, true);
    } else if (folderViewActive.value && activeFolderRow.value) {
      await showFolder(activeFolderRow.value, true);
    }
    if (focusRequestId) {
      await selectRequest(root, focusRequestId);
    }
  } catch (caught) {
    globalError.value = `重新加载集合失败：${String(caught)}`;
  } finally {
    loading.value = false;
  }
}

function openCreateDialog(kind: "request" | "folder", row: FlatRow | null) {
  const collectionRoot = row?.collectionRoot || activeCollectionRoot.value;
  if (!collectionRoot) return;
  createDialog.value = {
    kind,
    collectionRoot,
    parentPath: row ? (row.kind === "collection" ? "" : row.kind === "folder" ? relativeRowPath(row) : rowParentPath(row)) : "",
    name: kind === "request" ? "New Request" : "New Folder",
    filename: kind === "request" ? "New Request" : "New Folder",
    curlSource: "",
    method: "GET",
    url: "https://example.com",
  };
}

async function submitCreateDialog() {
  const dialog = createDialog.value;
  if (!dialog || createDialogSaving.value) return;
  if (!dialog.name.trim()) {
    globalError.value = "名称不能为空。";
    return;
  }
  if (dialog.kind === "request" && !dialog.filename.trim()) {
    globalError.value = "文件名不能为空。";
    return;
  }
  createDialogSaving.value = true;
  try {
    if (dialog.kind === "request") {
      let source: string | undefined;
      if (dialog.curlSource.trim()) {
        const parsed = parseCurlCommand(dialog.curlSource);
        if (!parsed.ok) {
          globalError.value = `无法解析 cURL：${parsed.error}`;
          return;
        }
        source = buildCurlRequestSource(dialog.name.trim(), {
          method: parsed.method,
          url: parsed.url,
          headers: parsed.headers,
          body: parsed.body?.data ?? "",
          bodyType: parsed.body?.type ?? "",
          auth: parsed.auth,
          params: parsed.params ?? [],
        });
      }
      const result = await invoke<{ requestId: string }>("create_request", {
        collectionRoot: dialog.collectionRoot,
        parentPath: dialog.parentPath,
        name: dialog.name.trim(),
        filename: dialog.filename.trim(),
        method: dialog.method,
        url: dialog.url,
        source,
      });
      createDialog.value = null;
      await reloadCollection(dialog.collectionRoot, result.requestId);
      flash("请求已创建");
    } else {
      await invoke("create_folder", {
        collectionRoot: dialog.collectionRoot,
        parentPath: dialog.parentPath,
        name: dialog.name.trim(),
      });
      createDialog.value = null;
      await reloadCollection(dialog.collectionRoot);
      flash("文件夹已创建");
    }
  } catch (caught) {
    globalError.value = String(caught);
  } finally {
    createDialogSaving.value = false;
  }
}

function looksLikeCurl(source: string): boolean {
  return /^\s*curl(?:\s|$)/i.test(source.replace(/\\\r?\n/g, " "));
}

function tabParentPath(tab: RequestTabState): string {
  const root = tab.collectionRoot.replace(/\\/g, "/").replace(/\/+$/, "");
  const absolute = tab.request.path.replace(/\\/g, "/");
  const relative = absolute.startsWith(`${root}/`)
    ? absolute.slice(root.length + 1)
    : absolute;
  return itemParentPath("request", relative);
}

function importedRequestName(request: CurlImportedRequest): string {
  const path = request.url.split(/[?#]/, 1)[0].replace(/\/+$/, "");
  const last = path.split("/").filter(Boolean).pop();
  return last ? `${request.method} ${last}` : `${request.method} Request`;
}

function curlBodyText(body: CurlImportBodyData | ""): string {
  if (typeof body === "string") return body;
  if (!body.length) return "";
  return JSON.stringify(body, null, 2);
}

function buildCurlRequestSource(name: string, request: CurlImportedRequest): string {
  const http: Record<string, unknown> = {
    method: request.method,
    url: request.url,
  };
  if (request.headers.length > 0) {
    http.headers = request.headers.map((header) => ({
      name: header.name,
      value: header.value,
      ...(header.disabled ? { disabled: true } : {}),
    }));
  }
  if (request.params.length > 0) {
    http.params = request.params.map((param) => ({
      name: param.name,
      value: param.value,
      type: "query",
    }));
  }
  if (request.auth) {
    http.auth = {
      type: request.auth.type,
      username: request.auth.username,
      password: request.auth.password,
    };
  }
  if (curlBodyText(request.body).trim()) {
    http.body = {
      type: request.bodyType,
      data: request.body,
    };
  }
  return stringifyYaml(
    {
      info: { name, type: "http" },
      http,
    },
    { lineWidth: 0 },
  );
}

async function openCurlImport(source: string) {
  const tab = activeRequestTab.value;
  if (!tab) return;
  try {
    const parsed = parseCurlCommand(source);
    if (!parsed.ok) throw new Error(parsed.error);
    const request: CurlImportedRequest = {
      method: parsed.method,
      url: parsed.url,
      headers: parsed.headers,
      body: parsed.body?.data ?? "",
      bodyType: parsed.body?.type ?? "",
      auth: parsed.auth,
      params: parsed.params ?? [],
    };
    curlImportDialog.value = {
      collectionRoot: tab.collectionRoot,
      parentPath: tabParentPath(tab),
      name: importedRequestName(request),
      request,
      warnings: parsed.warnings,
    };
  } catch (caught) {
    globalError.value = `无法解析 cURL：${String(caught)}`;
  }
}

function handleUrlPaste(event: ClipboardEvent) {
  const source = event.clipboardData?.getData("text/plain") ?? "";
  if (!looksLikeCurl(source)) return;
  event.preventDefault();
  void openCurlImport(source);
}

async function submitCurlImport() {
  const dialog = curlImportDialog.value;
  if (!dialog || curlImportSaving.value) return;
  if (!dialog.name.trim()) {
    globalError.value = "名称不能为空。";
    return;
  }
  curlImportSaving.value = true;
  try {
    const source = buildCurlRequestSource(dialog.name.trim(), dialog.request);
    const result = await invoke<{ requestId: string }>("create_request", {
      collectionRoot: dialog.collectionRoot,
      parentPath: dialog.parentPath,
      name: dialog.name.trim(),
      source,
    });
    curlImportDialog.value = null;
    await reloadCollection(dialog.collectionRoot, result.requestId);
    flash("cURL 请求已创建");
  } catch (caught) {
    globalError.value = String(caught);
  } finally {
    curlImportSaving.value = false;
  }
}

async function cloneRequest(tab: RequestTabState) {
  if (tab.running) return;
  const name = window.prompt("克隆后的请求名称", `${tab.draft.name} copy`);
  if (!name?.trim()) return;
  try {
    if (requestTabDirty(tab)) {
      await saveRequestTab(tab);
      if (requestTabDirty(tab)) return;
    }
    const source = updateRequestName(tab.yamlSource, name.trim());
    const result = await invoke<{ requestId: string }>("clone_request", {
      collectionRoot: tab.collectionRoot,
      requestId: tab.request.id,
      name: name.trim(),
      source,
    });
    await reloadCollection(tab.collectionRoot, result.requestId);
    flash("请求已克隆");
  } catch (caught) {
    globalError.value = String(caught);
  }
}

async function renameRequest(tab: RequestTabState) {
  if (tab.running) return;
  const name = window.prompt("请求名称", tab.draft.name);
  if (!name?.trim() || name.trim() === tab.draft.name) return;
  try {
    if (requestTabDirty(tab)) {
      await saveRequestTab(tab);
      if (requestTabDirty(tab)) return;
    }
    const source = updateRequestName(tab.yamlSource, name.trim());
    const result = await invoke<{ requestId: string }>("rename_request", {
      collectionRoot: tab.collectionRoot,
      requestId: tab.request.id,
      name: name.trim(),
      source,
    });
    closeRequestTab(tab.key, true);
    await reloadCollection(tab.collectionRoot, result.requestId);
    flash("请求已重命名");
  } catch (caught) {
    globalError.value = String(caught);
  }
}

async function deleteRow(row: FlatRow) {
  if (rowHasRunningTab(row)) {
    globalError.value = "执行中的请求不能删除。";
    return;
  }
  const noun = row.kind === "folder" ? "文件夹" : "请求";
  if (!window.confirm(`确认将${noun}“${row.name}”移到废纸篓吗？`)) return;
  try {
    const tabsToClose: string[] = [];
    if (row.kind === "request" && row.id) {
      const tab = openRequestTabs.value.find((entry) => entry.collectionRoot === row.collectionRoot && entry.request.id === row.id);
      if (tab) tabsToClose.push(tab.key);
    } else if (row.kind === "folder") {
      const prefix = `${relativeRowPath(row).replace(/\/+$/, "")}/`;
      for (const tab of [...openRequestTabs.value]) {
        if (tab.collectionRoot !== row.collectionRoot) continue;
        const path = relativeRowPath({
          kind: "request",
          collectionRoot: tab.collectionRoot,
          id: tab.request.id,
          name: tab.request.name,
          path: tab.request.path,
          method: tab.request.method,
          status: tab.request.status,
          reason: null,
          depth: 0,
          hasChildren: false,
          collapsed: false,
        });
        if (path.startsWith(prefix)) tabsToClose.push(tab.key);
      }
    }
    await invoke("delete_item", {
      collectionRoot: row.collectionRoot,
      kind: row.kind,
      path: relativeRowPath(row),
    });
    for (const key of tabsToClose) closeRequestTab(key, true);
    if (row.kind === "folder" && folderViewActive.value && activeFolderRow.value) {
      const activePath = relativeRowPath(activeFolderRow.value);
      const deletedPath = relativeRowPath(row);
      if (
        activeFolderRow.value.collectionRoot === row.collectionRoot &&
        (activePath === deletedPath || activePath.startsWith(`${deletedPath}/`))
      ) {
        folderViewActive.value = false;
        activeFolderRow.value = null;
      }
    }
    await reloadCollection(row.collectionRoot);
    flash(`${noun}已移到废纸篓`);
  } catch (caught) {
    globalError.value = String(caught);
  }
}

function parentDirectory(path: string): string {
  const normalized = path.replace(/\\/g, "/").replace(/\/+$/, "");
  const slash = normalized.lastIndexOf("/");
  return slash > 0 ? normalized.slice(0, slash) : normalized;
}

function pathBasename(path: string): string {
  const normalized = path.replace(/\\/g, "/").replace(/\/+$/, "");
  const slash = normalized.lastIndexOf("/");
  return slash >= 0 ? normalized.slice(slash + 1) : normalized;
}

async function openTerminalForPath(path: string) {
  try {
    await invoke("open_terminal", { path: parentDirectory(path) });
  } catch (caught) {
    globalError.value = String(caught);
  }
}

function inheritedHeadersForTab(tab: RequestTabState) {
  const count = Math.max(
    0,
    tab.request.headers.length - tab.request.own_headers.length,
  );
  return tab.request.headers.slice(0, count);
}

async function copyCurlForTab(tab: RequestTabState) {
  const body = tab.draft.body_type === "none" ? "" : tab.draft.body_data;
  await copyText(
    buildCurlCommand({
      method: tab.draft.method,
      url: tab.draft.url,
      headers: [...inheritedHeadersForTab(tab), ...tab.draft.headers],
      body,
    }),
    "cURL 已复制",
  );
}

function requestIdsUnderRow(row: FlatRow, recursive = true): string[] {
  const collection = workspace.value?.collections.find(
    (candidate) => candidate.root === row.collectionRoot,
  );
  if (!collection) return [];
  const matches: ItemView[] = [];
  const walk = (items: ItemView[]) => {
    for (const item of items) {
      if (
        row.kind === "collection" ||
        (row.kind === "folder" && item.kind === "folder" && item.path === row.path)
      ) {
        matches.push(item);
        return;
      }
      if (item.children.length) walk(item.children);
    }
  };
  if (row.kind === "collection") {
    matches.push({
      kind: "collection",
      name: collection.name ?? collection.root,
      path: collection.root,
      children: collection.items,
    });
  } else {
    walk(collection.items);
  }
  const ids: string[] = [];
  const collect = (items: ItemView[]) => {
    for (const item of items) {
      if (item.kind === "request" && item.id) ids.push(item.id);
      if (recursive && item.children.length) collect(item.children);
    }
  };
  for (const match of matches) collect(match.children);
  return ids;
}

async function runFolder(row: FlatRow, recursive = true, delayMs = 0) {
  const ids = requestIdsUnderRow(row, recursive);
  for (const id of ids) {
    const tab = await selectRequest(row.collectionRoot, id);
    if (tab) {
      activateRequestTab(tab.key);
      await send();
    }
    if (delayMs > 0 && id !== ids[ids.length - 1]) {
      await new Promise((resolve) => setTimeout(resolve, delayMs));
    }
  }
  flash(ids.length ? `已提交 ${ids.length} 个请求` : "没有可运行的请求");
}

function openRunner(row: FlatRow) {
  runnerDialog.value = { row, recursive: true, delayMs: 0 };
}

async function submitRunner() {
  const runner = runnerDialog.value;
  if (!runner || runnerSaving.value) return;
  runnerSaving.value = true;
  try {
    runnerDialog.value = null;
    await runFolder(runner.row, runner.recursive, Math.max(0, runner.delayMs));
  } finally {
    runnerSaving.value = false;
  }
}

function copyRow(row: FlatRow) {
  if (row.kind !== "request" && row.kind !== "folder") return;
  clipboardRow.value = {
    collectionRoot: row.collectionRoot,
    kind: row.kind,
    path: relativeRowPath(row),
    name: row.name,
    id: row.id,
  };
  flash(`${row.kind === "folder" ? "文件夹" : "请求"}已复制，可粘贴到目标文件夹`);
}

async function pasteRow(row: FlatRow) {
  const clipboard = clipboardRow.value;
  if (!clipboard || (row.kind !== "collection" && row.kind !== "folder")) return;
  if (clipboard.collectionRoot !== row.collectionRoot) {
    globalError.value = "暂不支持跨集合粘贴。";
    return;
  }
  const parentPath = row.kind === "collection" ? "" : relativeRowPath(row);
  const copyName = `${clipboard.name} copy`;
  try {
    const result = await invoke<{ requestId?: string }>("clone_item", {
      collectionRoot: row.collectionRoot,
      sourcePath: clipboard.path,
      parentPath,
      name: copyName,
    });
    await reloadCollection(row.collectionRoot, result.requestId);
    flash("已粘贴副本");
  } catch (caught) {
    globalError.value = String(caught);
  }
}

function rawHttpForTab(tab: RequestTabState): string {
  const lines = [`${tab.draft.method.toUpperCase()} ${tab.draft.url || "/"} HTTP/1.1`];
  for (const header of tab.draft.headers) {
    if (header.disabled || !header.name.trim()) continue;
    lines.push(`${header.name}: ${header.value}`);
  }
  return `${lines.join("\n")}\n\n${tab.draft.body_type === "none" ? "" : tab.draft.body_data}`;
}

function openCodeDialog(tab: RequestTabState) {
  codeDialog.value = {
    title: tab.draft.name,
    format: "curl",
    curl: buildCurlCommand({
      method: tab.draft.method,
      url: tab.draft.url,
      headers: tab.draft.headers,
      body: tab.draft.body_type === "none" ? "" : tab.draft.body_data,
    }),
    http: rawHttpForTab(tab),
  };
}

async function copyCodeDialog() {
  if (!codeDialog.value) return;
  await copyText(
    codeDialog.value.format === "curl" ? codeDialog.value.curl : codeDialog.value.http,
    "代码已复制",
  );
}

async function renameFolder(row: FlatRow) {
  if (rowHasRunningTab(row)) return;
  const name = window.prompt("文件夹名称", row.name);
  if (!name?.trim() || name.trim() === row.name) return;
  try {
    const item = await invoke<{ source?: string | null }>("get_item_source", {
      collectionRoot: row.collectionRoot,
      path: relativeRowPath(row),
    });
    const source = item.source ? updateRequestName(item.source, name.trim()) : null;
    await invoke("rename_item", {
      collectionRoot: row.collectionRoot,
      sourcePath: relativeRowPath(row),
      name: name.trim(),
      source,
    });
    if (
      folderViewActive.value &&
      activeFolderRow.value?.collectionRoot === row.collectionRoot &&
      relativeRowPath(activeFolderRow.value) === relativeRowPath(row)
    ) {
      folderViewActive.value = false;
      activeFolderRow.value = null;
    }
    await reloadCollection(row.collectionRoot);
    flash("文件夹已重命名");
  } catch (caught) {
    globalError.value = String(caught);
  }
}

async function handleContextMenuItem(id: string) {
  const menu = contextMenu.value;
  closeContextMenu();
  if (!menu) return;
  if (menu.target === "tab") {
    const tabKey = menu.tabKey;
    if (!tabKey) return;
    if (id === "close-tab") closeRequestTab(tabKey);
    else if (id === "close-others") {
      for (const tab of [...openRequestTabs.value]) {
        if (tab.key !== tabKey && !tab.running) closeRequestTab(tab.key);
      }
      activateRequestTab(tabKey);
    } else if (id === "close-all") {
      for (const tab of [...openRequestTabs.value]) {
        if (!tab.running) closeRequestTab(tab.key);
      }
    } else if (id === "copy-path") {
      const tab = openRequestTabs.value.find((entry) => entry.key === tabKey);
      if (tab) await copyText(tab.request.path, "路径已复制");
    }
    return;
  }

  const row = menu.row;
  if (menu.target === "toolbar") {
    const tab = activeRequestTab.value;
    if (!tab) return;
    if (id === "send") await send();
    else if (id === "reveal") await revealItemInDir(tab.request.path);
    else if (id === "copy-path") await copyText(tab.request.path, "路径已复制");
    else if (id === "copy-curl") await copyCurlForTab(tab);
    else if (id === "open-terminal") await openTerminalForPath(tab.request.path);
    else if (id === "generate-code") openCodeDialog(tab);
    else if (id === "info") openInfoForTab(tab.key);
    else if (id === "settings") activeTab.value = "settings";
    else if (id === "reload") await reloadRequestTab(tab);
    else if (id === "clone") await cloneRequest(tab);
    else if (id === "rename") await renameRequest(tab);
    else if (id === "delete") await deleteRow({ kind: "request", collectionRoot: tab.collectionRoot, id: tab.request.id, name: tab.request.name, path: tab.request.path, method: tab.request.method, status: tab.request.status, reason: null, depth: 0, hasChildren: false, collapsed: false });
    else if (id === "close-tab") closeRequestTab(tab.key);
    return;
  }
  if (!row) return;
  if (id === "import-postman" && row.kind === "collection") await openPostmanImportDialog(row.collectionRoot);
  else if (id === "import-postman-native-git-v3" && row.kind === "collection") await openPostmanNativeGitImportDialog(row.collectionRoot);
  else if (id === "export-postman" && row.kind === "collection") await exportPostmanCollection(row.collectionRoot);
  else if (id === "new-request") openCreateDialog("request", row);
  else if (id === "new-folder") openCreateDialog("folder", row);
  else if (id === "run" && (row.kind === "folder" || row.kind === "collection")) openRunner(row);
  else if (id === "copy") copyRow(row);
  else if (id === "paste") await pasteRow(row);
  else if (id === "toggle") toggleNode(row);
  else if (id === "folder-settings" && row.kind === "folder") await showFolder(row);
  else if (id === "reveal") await revealItemInDir(rowAbsolutePath(row));
  else if (id === "copy-path") await copyText(rowAbsolutePath(row), "路径已复制");
  else if (id === "info") {
    if (row.kind === "request" && row.id) {
      const tab = await selectRequest(row.collectionRoot, row.id);
      if (tab) openInfoForTab(tab.key);
    } else {
      openInfoForRow(row);
    }
  }
  else if (id === "reload-collection") await reloadCollection(row.collectionRoot);
  else if (id === "send" && row.id) {
    const tab = await selectRequest(row.collectionRoot, row.id);
    if (tab) {
      activateRequestTab(tab.key);
      await send();
    }
  } else if (id === "settings" && row.id) {
    const tab = await selectRequest(row.collectionRoot, row.id);
    if (tab) {
      activateRequestTab(tab.key);
      activeTab.value = "settings";
    }
  } else if (id === "reload" && row.id) {
    const tab = openRequestTabs.value.find((entry) => entry.collectionRoot === row.collectionRoot && entry.request.id === row.id);
    if (tab) {
      await reloadRequestTab(tab);
    } else {
      await selectRequest(row.collectionRoot, row.id);
    }
  } else if (id === "clone" && row.id) {
    const tab = await selectRequest(row.collectionRoot, row.id);
    if (tab) await cloneRequest(tab);
  } else if (id === "rename" && row.id) {
    const tab = await selectRequest(row.collectionRoot, row.id);
    if (tab) await renameRequest(tab);
  } else if (id === "generate-code" && row.kind === "request" && row.id) {
    const tab = await selectRequest(row.collectionRoot, row.id);
    if (tab) openCodeDialog(tab);
  } else if (id === "rename" && row.kind === "folder") {
    await renameFolder(row);
  } else if (id === "close-tab" && row.kind === "request" && row.id) {
    const tab = openRequestTabs.value.find((entry) => entry.collectionRoot === row.collectionRoot && entry.request.id === row.id);
    if (tab) closeRequestTab(tab.key);
  } else if (id === "delete") await deleteRow(row);
}

function activateRequestTab(key: string) {
  const tab = openRequestTabs.value.find((entry) => entry.key === key);
  if (!tab) return;
  if (
    (collectionViewActive.value || folderViewActive.value) &&
    !confirmDiscardConfigEdits()
  ) {
    return;
  }
  activeRequestTabKey.value = key;
  activeCollectionRoot.value = tab.collectionRoot;
  collectionViewActive.value = false;
  folderViewActive.value = false;
  activeFolderRow.value = null;
  collectionMenuOpen.value = false;
  bulkEdit.value = false;
  bulkText.value = "";
  hideVariableTip();
  schedulePersistRecentWorkspace();
  void nextTick(() => scrollTabIntoView(key));
}

function scrollTabIntoView(key: string) {
  const bar = document.querySelector<HTMLElement>(".request-tabbar");
  if (!bar) return;
  const tab = Array.from(
    bar.querySelectorAll<HTMLElement>("[data-tab-key]"),
  ).find((element) => element.dataset.tabKey === key);
  if (!tab) return;
  const barRect = bar.getBoundingClientRect();
  const tabRect = tab.getBoundingClientRect();
  if (tabRect.left < barRect.left) {
    bar.scrollLeft -= barRect.left - tabRect.left;
  } else if (tabRect.right > barRect.right) {
    bar.scrollLeft += tabRect.right - barRect.right;
  }
}

function createRequestTab(
  collectionRoot: string,
  view: RequestView,
): RequestTabState {
  const bodyType = view.body?.type ?? "";
  const unsupported =
    bodyType !== "" && !SUPPORTED_BODY_TYPES.includes(bodyType);
  const draft = draftFromView(view, unsupported);
  return {
    key: requestTabKey(collectionRoot, view.id),
    collectionRoot,
    request: view,
    draft,
    yamlSource: view.source,
    savedSource: view.source,
    savedDraft: draftSnapshot(draft),
    requestHash: view.hash,
    bodyUnsupported: unsupported,
    activeTab: "params",
    response: null,
    logs: [],
    error: requestViewMessage(view, unsupported),
    running: false,
    saving: false,
    lastEdited: null,
    yamlUserEdited: false,
    conflict: false,
    currentExecutionId: null,
    history: [],
    historyLoading: false,
    responseTab: "response",
    responseFormat: "auto",
    htmlPreview: true,
  };
}

function draftFromView(
  view: RequestView,
  unsupported: boolean,
): RequestDraftInput {
  const bodyType = view.body?.type ?? "";
  const before = view.scripts
    .filter((script) => script.stage === "before-request")
    .map((script) => script.code)
    .join("\n");
  const after = view.scripts
    .filter((script) => script.stage === "after-response")
    .map((script) => script.code)
    .join("\n");
  return {
    id: view.id,
    name: view.name,
    method: view.method ?? "GET",
    url: view.url ?? "",
    headers: view.own_headers.map((header) => ({
      name: header.name,
      value: header.value,
      disabled: header.disabled,
    })),
    params: view.params.map((param) => ({
      name: param.name,
      value: param.value,
      disabled: param.disabled,
    })),
    body_type: unsupported ? "none" : bodyType || "none",
    body_data:
      typeof view.body?.data === "string"
        ? view.body.data
        : view.body?.data === undefined
          ? ""
          : JSON.stringify(view.body.data, null, 2),
    before_script: before,
    after_script: after,
    auth_model: authModelFromValue(view.auth),
    settings_model: settingsModelFromValue(view.settings),
    variables: variableRowsFromValues(view.own_variables),
    docs: docsFromRaw(view.raw),
  };
}

function requestViewMessage(
  view: RequestView,
  unsupported: boolean,
): string | null {
  if (view.status === "blocked") {
    return "该请求存在诊断，当前仍可查看，但执行会被阻止。";
  }
  if (unsupported) {
    return `当前界面暂不支持编辑 ${view.body?.type ?? ""} 请求体。`;
  }
  return null;
}

function applyRequestViewToTab(
  tab: RequestTabState,
  view: RequestView,
  options: { preserveResponse?: boolean } = {},
) {
  const bodyType = view.body?.type ?? "";
  const unsupported =
    bodyType !== "" && !SUPPORTED_BODY_TYPES.includes(bodyType);
  const draft = draftFromView(view, unsupported);
  tab.request = view;
  tab.savedSource = view.source;
  tab.savedDraft = draftSnapshot(draft);
  tab.yamlSource = view.source;
  tab.requestHash = view.hash;
  tab.bodyUnsupported = unsupported;
  tab.draft = draft;
  tab.lastEdited = null;
  tab.yamlUserEdited = false;
  tab.conflict = false;
  tab.saving = false;
  if (!options.preserveResponse) {
    tab.response = null;
    tab.logs = [];
    tab.htmlPreview = true;
  }
  tab.error = requestViewMessage(view, unsupported);
  if (tab.key === activeRequestTabKey.value) {
    bulkEdit.value = false;
    void refreshVariables();
  }
}

async function reloadRequestTab(tab: RequestTabState) {
  if (
    requestTabDirty(tab) &&
    !window.confirm(
      `“${tab.draft.name}”有未保存修改，重新加载会丢弃这些修改。继续吗？`,
    )
  ) {
    return;
  }
  const fresh = await invoke<RequestView>("refresh_request", {
    collectionRoot: tab.collectionRoot,
    requestId: tab.request.id,
  });
  applyRequestViewToTab(tab, fresh);
}

function closeRequestTab(key: string, force = false) {
  const closing = openRequestTabs.value.find((tab) => tab.key === key);
  if (!closing || closing.running) return;
  if (
    !force &&
    requestTabDirty(closing) &&
    !window.confirm(`“${closing.draft.name}”有未保存修改，仍要关闭吗？`)
  ) {
    return;
  }
  if (closing.currentExecutionId !== null) {
    pendingEvents.delete(closing.currentExecutionId);
  }
  const wasActive = activeRequestTabKey.value === key;
  const result = closeTab(
    openRequestTabs.value,
    activeRequestTabKey.value,
    key,
  );
  openRequestTabs.value = result.tabs;
  activeRequestTabKey.value = result.activeKey;
  schedulePersistRecentWorkspace();
  if (!wasActive || collectionViewActive.value) return;
  if (result.activeKey) {
    activateRequestTab(result.activeKey);
    return;
  }
  activeCollectionRoot.value = closing.collectionRoot;
  if (activeCollection.value) {
    showCollection(closing.collectionRoot);
  } else {
    collectionViewActive.value = false;
  }
}

async function refreshVariables() {
  const sequence = ++variableRequestSeq;
  const requestId = request.value?.id;
  const collectionRoot = activeCollectionRoot.value;
  const environmentName = environment.value;
  variableValuesError.value = null;
  if (
    !requestId ||
    !draft.value ||
    draft.value.id !== requestId ||
    collectionViewActive.value
  ) {
    variableValues.value = {};
    variableValuesLoading.value = false;
    return;
  }
  variableValuesLoading.value = true;
  try {
    const values = await invoke<VariableValueView[]>("get_variables", {
      collectionRoot,
      requestId,
      environment: environmentName,
    });
    if (
      sequence !== variableRequestSeq ||
      request.value?.id !== requestId ||
      activeCollectionRoot.value !== collectionRoot ||
      environment.value !== environmentName ||
      collectionViewActive.value
    ) {
      return;
    }
    variableValues.value = Object.fromEntries(
      values.map((value) => [value.name, value]),
    );
  } catch (caught) {
    if (sequence !== variableRequestSeq) return;
    variableValues.value = {};
    variableValuesError.value = `无法读取变量：${String(caught)}`;
  } finally {
    if (sequence === variableRequestSeq) {
      variableValuesLoading.value = false;
    }
  }
}

function variableSourceLabel(source: string) {
  if (source === "environment") return "Environment";
  if (source === "request") return "Request";
  if (source === "collection") return "Collection";
  return "Variable";
}

function variableValueLabel(variable: VariableValueView) {
  if (variable.secret) return "••••••";
  if (!variable.value) return "（空值）";
  return variable.value;
}

function measureTextWidth(text: string, font: string) {
  if (!text) return 0;
  if (!measureCanvas) measureCanvas = document.createElement("canvas");
  const context = measureCanvas.getContext("2d");
  if (!context) return text.length * 7;
  context.font = font;
  return context.measureText(text).width;
}

function textOffsetAtX(text: string, x: number, font: string) {
  let low = 0;
  let high = text.length;
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if (measureTextWidth(text.slice(0, middle), font) <= x) {
      low = middle;
    } else {
      high = middle - 1;
    }
  }
  return low;
}

function onVariableMouseMove(event: MouseEvent) {
  const input = event.currentTarget as HTMLInputElement;
  const style = window.getComputedStyle(input);
  const paddingLeft = Number.parseFloat(style.paddingLeft) || 0;
  const font = style.font || `${style.fontSize} ${style.fontFamily}`;
  const rect = input.getBoundingClientRect();
  const offsetX =
    event.clientX - rect.left - paddingLeft + input.scrollLeft;
  if (offsetX < 0 || offsetX > input.scrollWidth) {
    scheduleHideVariableTip();
    return;
  }
  const token = variableTokenAt(
    input.value,
    textOffsetAtX(input.value, offsetX, font),
  );
  if (!token) {
    scheduleHideVariableTip();
    return;
  }
  cancelHideVariableTip();
  const prefixWidth = measureTextWidth(
    input.value.slice(0, token.start),
    font,
  );
  const left = Math.min(
    Math.max(8, rect.left + paddingLeft + prefixWidth - input.scrollLeft),
    Math.max(8, window.innerWidth - 448),
  );
  const top = rect.bottom + 8;
  if (
    variableTip.value?.name === token.name &&
    Math.abs(variableTip.value.left - left) < 0.5
  ) {
    return;
  }
  variableTip.value = { name: token.name, left, top };
}

function scheduleHideVariableTip() {
  if (variableTipHideTimer) clearTimeout(variableTipHideTimer);
  variableTipHideTimer = setTimeout(() => {
    variableTip.value = null;
    variableTipHideTimer = null;
  }, 140);
}

function cancelHideVariableTip() {
  if (variableTipHideTimer) {
    clearTimeout(variableTipHideTimer);
    variableTipHideTimer = null;
  }
}

function hideVariableTip() {
  cancelHideVariableTip();
  variableTip.value = null;
}

function draftSnapshot(draft: RequestDraftInput): string {
  return JSON.stringify(draft);
}

function updateRequestDocs(value: string) {
  if (draft.value) draft.value.docs = value;
}

function requestTabDirty(tab: RequestTabState): boolean {
  return (
    tab.lastEdited !== null ||
    JSON.stringify(tab.draft) !== tab.savedDraft ||
    (tab.yamlUserEdited && tab.yamlSource !== tab.savedSource)
  );
}

function requestSourceFromDraft(tab: RequestTabState): string {
  const baseline = JSON.parse(tab.savedDraft) as RequestDraftInput;
  let source = updateRequestDocument(tab.savedSource, {
    method: tab.draft.method,
    url: tab.draft.url,
    headers: tab.draft.headers,
    params: tab.draft.params,
    body: tab.bodyUnsupported
      ? null
      : {
          type: tab.draft.body_type === "" ? "none" : tab.draft.body_type,
          data: tab.draft.body_data,
        },
    beforeScript:
      tab.draft.before_script === baseline.before_script
        ? null
        : tab.draft.before_script,
    afterScript:
      tab.draft.after_script === baseline.after_script
        ? null
        : tab.draft.after_script,
  });
  const variablesForYaml = tab.draft.variables.map((variable) =>
    variable.secret ? { ...variable, value: "" } : variable,
  );
  source = updateRequestConfig(source, {
    auth:
      JSON.stringify(tab.draft.auth_model) ===
      JSON.stringify(baseline.auth_model)
        ? undefined
        : tab.draft.auth_model,
    settings:
      JSON.stringify(tab.draft.settings_model) ===
      JSON.stringify(baseline.settings_model)
        ? undefined
        : tab.draft.settings_model,
    variables:
      JSON.stringify(tab.draft.variables) ===
      JSON.stringify(baseline.variables)
        ? undefined
        : variablesForYaml,
    docs:
      tab.draft.docs === baseline.docs ? undefined : tab.draft.docs,
  });
  return source;
}

function syncYamlFromDraft(tab: RequestTabState | null = activeRequestTab.value) {
  if (!tab || tab.conflict) return;
  if (JSON.stringify(tab.draft) === tab.savedDraft) return;
  try {
    tab.yamlSource = requestSourceFromDraft(tab);
    tab.error = null;
  } catch (caught) {
    tab.error = String(caught);
  }
}

function markYamlEdited() {
  const tab = activeRequestTab.value;
  if (!tab) return;
  const formChanged = JSON.stringify(tab.draft) !== tab.savedDraft;
  tab.lastEdited = "yaml";
  tab.yamlUserEdited = true;
  if (formChanged) tab.conflict = true;
}

async function saveRequestTab(
  tab: RequestTabState | null = activeRequestTab.value,
) {
  if (!tab || tab.saving || tab.running) return;

  const formChanged = JSON.stringify(tab.draft) !== tab.savedDraft;
  const yamlChanged =
    tab.yamlUserEdited && tab.yamlSource !== tab.savedSource;
  if (!formChanged && !yamlChanged) {
    tab.lastEdited = null;
    if (tab.yamlSource === tab.savedSource) tab.yamlUserEdited = false;
    return;
  }

  let source: string;
  try {
    if (yamlChanged && formChanged) {
      const useForm = window.confirm(
        "YAML 和表单都有未保存修改。点“确定”用表单内容保存并覆盖 YAML；点“取消”保存当前 YAML。",
      );
      if (useForm) {
        source = requestSourceFromDraft(tab);
        tab.yamlUserEdited = false;
        tab.conflict = false;
      } else {
        source = tab.yamlSource;
      }
    } else if (yamlChanged) {
      source = tab.yamlSource;
    } else {
      source = requestSourceFromDraft(tab);
    }
  } catch (caught) {
    tab.error = String(caught);
    return;
  }

  tab.saving = true;
  tab.error = null;
  loading.value = true;
  try {
    const result = await invoke<{ hash: string }>("save_request", {
      collectionRoot: tab.collectionRoot,
      requestId: tab.request.id,
      source,
      expectedHash: tab.requestHash || null,
    });
    tab.requestHash = result.hash;
    const view = await invoke<RequestView>("refresh_request", {
      collectionRoot: tab.collectionRoot,
      requestId: tab.request.id,
    });
    applyRequestViewToTab(tab, view, { preserveResponse: true });
    flash("请求已保存");
  } catch (caught) {
    tab.error = String(caught);
  } finally {
    tab.saving = false;
    loading.value = false;
  }
}

async function saveYaml() {
  await saveRequestTab(activeRequestTab.value);
}

function buildCollectionScripts(): Array<{ type: string; code: string }> {
  const original = activeCollection.value?.scripts ?? [];
  const preChanged = collectionPre.value !== collectionPreOriginal.value;
  const postChanged = collectionPost.value !== collectionPostOriginal.value;
  const scripts: Array<{ type: string; code: string }> = [];
  let preHandled = false;
  let postHandled = false;

  for (const script of original) {
    if (script.stage === "before-request") {
      if (!preChanged) {
        scripts.push({ type: script.stage, code: script.code });
      } else if (!preHandled) {
        if (collectionPre.value.trim()) {
          scripts.push({ type: "before-request", code: collectionPre.value });
        }
        preHandled = true;
      }
      continue;
    }
    if (script.stage === "after-response") {
      if (!postChanged) {
        scripts.push({ type: script.stage, code: script.code });
      } else if (!postHandled) {
        if (collectionPost.value.trim()) {
          scripts.push({ type: "after-response", code: collectionPost.value });
        }
        postHandled = true;
      }
      continue;
    }
    scripts.push({ type: script.stage, code: script.code });
  }

  if (preChanged && !preHandled && collectionPre.value.trim()) {
    scripts.unshift({ type: "before-request", code: collectionPre.value });
  }
  if (postChanged && !postHandled && collectionPost.value.trim()) {
    scripts.push({ type: "after-response", code: collectionPost.value });
  }
  return scripts;
}

async function saveCollectionScripts() {
  const collection = activeCollection.value;
  if (!collection || !collectionDirty.value) return;
  collectionSaving.value = true;
  globalError.value = null;
  try {
    let source = collectionSource.value;
    if (collectionScriptDirty.value) {
      source = updateCollectionScripts(source, buildCollectionScripts());
    }
    if (collectionConfigDirty.value) {
      const baseline = JSON.parse(collectionConfigOriginal.value || "{}") as {
        auth?: unknown;
        settings?: unknown;
      };
      source = updateCollectionConfig(source, {
        headers: collectionHeaders.value,
        variables: collectionVariables.value.map((variable) =>
          variable.secret ? { ...variable, value: "" } : variable,
        ),
        auth:
          JSON.stringify(collectionAuth.value) === JSON.stringify(baseline.auth)
            ? undefined
            : collectionAuth.value,
        settings:
          JSON.stringify(collectionSettings.value) ===
          JSON.stringify(baseline.settings)
            ? undefined
            : collectionSettings.value,
      });
    }
    const result = await invoke<{ hash: string }>("save_collection_source", {
      collectionRoot: collection.root,
      source,
      expectedHash: collectionHash.value || null,
    });
    collectionHash.value = result.hash;
    await reloadCollection(collection.root);
    flash("集合配置已保存");
  } catch (caught) {
    globalError.value = String(caught);
  } finally {
    collectionSaving.value = false;
  }
}

async function saveEnvironment() {
  if (!environment.value || !activeCollectionRoot.value) return;
  try {
    await invoke("save_environment", {
      collectionRoot: activeCollectionRoot.value,
      environment: environment.value,
    });
    flash("环境已保存；秘密变量写入 macOS Keychain，其他私有值写入应用数据目录。");
    void refreshVariables();
  } catch (caught) {
    globalError.value = String(caught);
  }
}

function openEnvironmentEditor(name?: string) {
  const environments = workspace.value?.environments ?? [];
  if (!workspace.value || !activeCollectionRoot.value) return;
  if (!name) {
    environmentEditor.value = {
      mode: "new",
      collectionRoot: activeCollectionRoot.value,
      originalName: "",
      name: "",
      source: "",
      hash: "",
      variables: [],
    };
    return;
  }
  const environmentRecord = environments.find(
    (candidate) => candidate.name === name,
  );
  if (!environmentRecord) return;
  if (!environmentRecord.source) {
    globalError.value = "这个环境是内联在集合根文件里的，暂时不能在应用内编辑。";
    return;
  }
  environmentEditor.value = {
    mode: "edit",
    collectionRoot: activeCollectionRoot.value,
    originalName: environmentRecord.name,
    name: environmentRecord.name,
    source: environmentRecord.source,
    hash: environmentRecord.hash,
    variables: variableRowsFromValues(environmentRecord.variables),
  };
}

async function saveEnvironmentEditor() {
  const editor = environmentEditor.value;
  if (!editor || environmentSaving.value) return;
  const name = editor.name.trim();
  if (!name) {
    globalError.value = "环境名称不能为空。";
    return;
  }
  environmentSaving.value = true;
  globalError.value = null;
  try {
    const rowsForYaml = editor.variables.map((variable) =>
      variable.secret ? { ...variable, value: "" } : variable,
    );
    const baseSource =
      editor.mode === "new"
        ? `name: ${JSON.stringify(name)}\nvariables: []\n`
        : editor.source;
    const source = updateEnvironmentDocument(baseSource, {
      name,
      variables: rowsForYaml,
    });

    if (editor.mode === "new") {
      const created = await invoke<WorkspaceEnvironmentResponse>("create_environment", {
        collectionRoot: editor.collectionRoot,
        name,
      });
      applyWorkspaceEnvironmentResponse(created);
      const saved = await invoke<WorkspaceEnvironmentSaveResponse>("save_environment_source", {
        collectionRoot: editor.collectionRoot,
        name,
        source,
        expectedHash: null,
      });
      applyWorkspaceEnvironmentResponse(saved);
    } else if (name !== editor.originalName) {
      const renamed = await invoke<WorkspaceEnvironmentResponse>("rename_environment", {
        collectionRoot: editor.collectionRoot,
        name: editor.originalName,
        newName: name,
        source,
        expectedHash: editor.hash || null,
      });
      applyWorkspaceEnvironmentResponse(renamed);
    } else {
      const saved = await invoke<WorkspaceEnvironmentSaveResponse>("save_environment_source", {
        collectionRoot: editor.collectionRoot,
        name: editor.originalName,
        source,
        expectedHash: editor.hash || null,
      });
      applyWorkspaceEnvironmentResponse(saved);
    }

    const secretValues: Record<string, string> = {};
    for (const variable of editor.variables) {
      if (variable.secret && variable.value.trim() !== "") {
        secretValues[variable.name] = variable.value;
      }
    }
    if (Object.keys(secretValues).length > 0) {
      await invoke("save_environment_private", {
        collectionRoot: editor.collectionRoot,
        environment: name,
        values: secretValues,
        secretNames: Object.keys(secretValues),
      });
    }

    workspaceEnvironment.value = name;
    environmentEditor.value = null;
    flash("环境已保存");
    void refreshVariables();
    void persistRecentWorkspace();
  } catch (caught) {
    globalError.value = String(caught);
  } finally {
    environmentSaving.value = false;
  }
}

async function deleteEnvironment(name: string) {
  if (!workspace.value || !activeCollectionRoot.value) return;
  if (!window.confirm(`确认删除 Workspace 环境“${name}”吗？`)) return;
  try {
    const response = await invoke<WorkspaceEnvironmentResponse>("delete_environment", {
      collectionRoot: activeCollectionRoot.value,
      name,
    });
    applyWorkspaceEnvironmentResponse(response);
    if (environment.value === name) {
      const next = response.environments.find(
        (candidate) => candidate.name !== name,
      );
      workspaceEnvironment.value = next?.name ?? "";
    }
    flash("环境已删除");
    void persistRecentWorkspace();
  } catch (caught) {
    globalError.value = String(caught);
  }
}

function applyEventToTab(tab: RequestTabState, payload: ExecutionEventView) {
  tab.running = false;
  tab.response = payload.response ?? null;
  tab.logs = payload.logs ?? [];
  tab.error = payload.error ?? null;
  tab.htmlPreview = true;
  if (tab.key === activeRequestTabKey.value) void refreshVariables();
}

async function send() {
  const tab = activeRequestTab.value;
  if (!tab || !tab.collectionRoot) return;
  if (tab.request.status === "blocked") {
    tab.error = "该请求被诊断阻止，请先修复 YAML 或诊断中的配置。";
    return;
  }
  if (tab.bodyUnsupported) {
    tab.error = "该请求体类型尚未支持，请先在 YAML 中修改。";
    return;
  }
  const environmentName = workspaceEnvironment.value;
  tab.running = true;
  tab.error = null;
  tab.response = null;
  tab.logs = [];
  tab.history = [];
  tab.responseTab = "response";
  tab.responseFormat = "auto";
  tab.htmlPreview = true;
  tab.currentExecutionId = null;
  try {
    const settings = settingsValueFromModel(tab.draft.settings_model);
    const draft = {
      ...tab.draft,
      auth: authValueFromModel(tab.draft.auth_model),
      settings: Object.keys(settings).length > 0 ? settings : null,
      variables: variableRowsToValues(tab.draft.variables),
    };
    const result = await invoke<{ execution_id: number }>("send_request", {
      collectionRoot: tab.collectionRoot,
      draft,
      environment: environmentName,
    });
    tab.currentExecutionId = result.execution_id;
    const pending = pendingEvents.get(result.execution_id);
    if (pending) {
      pendingEvents.delete(result.execution_id);
      applyEventToTab(tab, pending);
    }
  } catch (caught) {
    tab.running = false;
    tab.error = String(caught);
  }
}

async function cancel() {
  const tab = activeRequestTab.value;
  if (!tab) return;
  if (tab.currentExecutionId === null) {
    tab.running = false;
    return;
  }
  try {
    const cancelled = await invoke<boolean>("cancel_execution", {
      executionId: tab.currentExecutionId,
    });
    if (!cancelled) {
      tab.running = false;
      tab.error = "该执行已经结束。";
    }
  } catch (caught) {
    tab.error = String(caught);
  }
}

function addHeader() {
  draft.value?.headers.push({ name: "", value: "", disabled: false });
}

function removeHeader(index: number) {
  draft.value?.headers.splice(index, 1);
}

function toggleHeader(header: HeaderInput) {
  header.disabled = !header.disabled;
}

function addParam() {
  draft.value?.params.push({ name: "", value: "", disabled: false });
}

function removeParam(index: number) {
  draft.value?.params.splice(index, 1);
}

function toggleParam(param: ParamInput) {
  param.disabled = !param.disabled;
}

function enterBulkEdit() {
  bulkText.value =
    draft.value?.params
      .map((param) => `${param.disabled ? "// " : ""}${param.name}: ${param.value}`)
      .join("\n") ?? "";
  bulkEdit.value = true;
}

function applyBulkEdit() {
  if (!draft.value) return;
  const params: ParamInput[] = [];
  for (const rawLine of bulkText.value.split("\n")) {
    let line = rawLine.trim();
    if (!line) continue;
    let disabled = false;
    if (line.startsWith("//")) {
      disabled = true;
      line = line.slice(2).trim();
    }
    const colon = line.indexOf(":");
    if (colon < 0) continue;
    const name = line.slice(0, colon).trim();
    const value = line.slice(colon + 1).trim();
    if (!name) continue;
    params.push({ name, value, disabled });
  }
  draft.value.params = params;
  bulkEdit.value = false;
  flash(`已应用 ${params.length} 个查询参数`);
}

function formatBodyJson() {
  if (!draft.value) return;
  try {
    draft.value.body_data = JSON.stringify(JSON.parse(draft.value.body_data), null, 2);
    flash("JSON 已格式化");
  } catch {
    flash("请求体不是有效 JSON");
  }
}

async function copyText(value: string, message: string) {
  if (!value) return;
  try {
    await navigator.clipboard.writeText(value);
    flash(message);
  } catch (caught) {
    error.value = `复制失败：${String(caught)}`;
  }
}

async function copyResponse() {
  if (!response.value) return;
  await copyText(response.value.body, "响应正文已复制");
}

async function revealRequestFile() {
  if (!request.value) return;
  try {
    await revealItemInDir(request.value.path);
  } catch (caught) {
    error.value = String(caught);
  }
}

async function revealCollectionFile() {
  if (!collectionFile.value) return;
  try {
    await revealItemInDir(collectionFile.value);
  } catch (caught) {
    error.value = String(caught);
  }
}

async function loadHistory() {
  const tab = activeRequestTab.value;
  if (!tab) return;
  tab.historyLoading = true;
  try {
    const all = await invoke<HistoryView[]>("get_history");
    const rootPrefix = `${tab.collectionRoot}::`;
    tab.history = all.filter(
      (entry) =>
        entry.request_id === tab.request.id && entry.key.startsWith(rootPrefix),
    );
  } catch (caught) {
    tab.error = String(caught);
  } finally {
    tab.historyLoading = false;
  }
}

function statusLabel(row: FlatRow) {
  if (row.kind === "unsupported") return "未支持";
  if (row.status === "blocked") return "不可执行";
  return "";
}

onMounted(async () => {
  window.addEventListener("keydown", onKeydown);
  void getVersion()
    .then((version) => {
      appVersion.value = version;
    })
    .catch(() => {});
  try {
    unlisten = await listen<ExecutionEventView>("execution-event", (event) => {
      const payload = event.payload;
      const tab = openRequestTabs.value.find(
        (entry) => entry.currentExecutionId === payload.execution_id,
      );
      if (tab) {
        applyEventToTab(tab, payload);
        return;
      }
      if (
        openRequestTabs.value.some(
          (entry) => entry.running && entry.currentExecutionId === null,
        )
      ) {
        pendingEvents.set(payload.execution_id, payload);
      }
    });
  } catch (caught) {
    globalError.value = `无法监听请求事件：${String(caught)}`;
  }
  try {
    const recent = await invoke<RecentWorkspacesView>("get_recent_workspaces");
    recentWorkspaces.value = recent.workspaces;
    const active =
      recent.workspaces.find((entry) => entry.path === recent.active_path) ??
      recent.workspaces[0];
    if (active) {
      await loadCollectionPath(
        active.path,
        active.environment
          ? { "__workspace__": active.environment }
          : active.environments,
        true,
        active.tabs ?? [],
        active.active_tab ?? null,
      );
    }
  } catch (caught) {
    globalError.value = `无法读取最近打开的集合：${String(caught)}`;
  } finally {
    restoringRecentWorkspace.value = false;
  }
});

onUnmounted(() => {
  window.removeEventListener("keydown", onKeydown);
  unlisten?.();
  if (noticeTimer) clearTimeout(noticeTimer);
  if (variableTipHideTimer) clearTimeout(variableTipHideTimer);
  if (recentPersistTimer) clearTimeout(recentPersistTimer);
});

watch(activeTab, (tab) => {
  if (tab === "history") void loadHistory();
  if (tab === "yaml") syncYamlFromDraft(activeRequestTab.value);
});

let watchedDraftKey = "";
watch(
  () => activeRequestTab.value?.draft,
  () => {
    const tab = activeRequestTab.value;
    if (!tab) return;
    if (tab.key !== watchedDraftKey) {
      watchedDraftKey = tab.key;
      return;
    }
    if (tab.saving) return;
    if (JSON.stringify(tab.draft) === tab.savedDraft) {
      if (!tab.yamlUserEdited) tab.lastEdited = null;
      return;
    }
    tab.lastEdited = "form";
    if (tab.yamlUserEdited) tab.conflict = true;
  },
  { deep: true },
);

watch(
  [
    () => activeRequestTabKey.value,
    () => activeCollectionRoot.value,
    () => environment.value,
    () => collectionViewActive.value,
  ],
  () => {
    hideVariableTip();
    void refreshVariables();
  },
);

watch(
  () => draft.value?.body_type,
  (type) => {
    const tab = activeRequestTab.value;
    if (tab?.bodyUnsupported && type && SUPPORTED_BODY_TYPES.includes(type)) {
      tab.bodyUnsupported = false;
    }
  },
);
</script>

<template>
  <div class="app">
    <header class="titlebar">
      <div class="titlebar-drag" data-tauri-drag-region></div>
      <div class="titlebar-left">
        <div class="workspace-switcher-wrap">
          <button
            class="workspace-switcher"
            :title="recentPath || '打开工作区'"
            @click.stop="workspaceMenuOpen = !workspaceMenuOpen"
          >
            <span class="workspace-name">{{ workspaceName }}</span>
            <svg viewBox="0 0 12 12"><path d="m3 4.5 3 3 3-3" /></svg>
          </button>
          <div v-if="workspaceMenuOpen" class="menu-backdrop" @click="workspaceMenuOpen = false"></div>
          <div v-if="workspaceMenuOpen" class="dropdown workspace-dropdown" @click.stop>
            <div class="workspace-menu-current" v-if="workspace">
              <strong>{{ workspace.name }}</strong>
              <code>{{ recentPath }}</code>
            </div>
            <div class="dropdown-heading">Workspaces</div>
            <button class="dropdown-item" @click="createWorkspace">＋ 创建 Workspace</button>
            <button class="dropdown-item" @click="chooseCollection">▣ 打开 Workspace</button>
            <button class="dropdown-item" @click="importWorkspace">⇩ 导入 Workspace…</button>
            <div class="dropdown-separator"></div>
            <button
              v-for="entry in recentWorkspaces"
              :key="entry.path"
              class="workspace-recent-item"
              :class="{ active: entry.path === recentPath, missing: !entry.exists }"
              @click="openRecentWorkspace(entry)"
            >
              <span class="workspace-recent-name">{{ entry.name || workspaceDisplayName(entry.path) }}</span>
              <span class="workspace-recent-path">{{ entry.path }}</span>
              <span v-if="!entry.exists" class="workspace-recent-missing">路径不存在</span>
            </button>
            <div class="dropdown-separator"></div>
            <button class="dropdown-item" :disabled="!workspace" @click="renameWorkspace">✎ 重命名 Workspace…</button>
            <button class="dropdown-item" @click="workspaceManagerOpen = true; workspaceMenuOpen = false">⚙ 管理 Workspaces…</button>
          </div>
        </div>
      </div>
      <div class="titlebar-center" data-tauri-drag-region>
        <svg class="brand-mark" viewBox="0 0 16 16">
          <path d="M8 1.6 13.2 5.4 8 14.4 2.8 5.4z" />
        </svg>
        <span>Trove</span>
      </div>
      <div class="titlebar-actions">
        <button
          class="icon-button"
          :title="sidebarVisible ? '收起侧栏' : '展开侧栏'"
          @click="sidebarVisible = !sidebarVisible"
        >
          <svg viewBox="0 0 16 16">
            <rect x="2" y="2.5" width="12" height="11" rx="1.5" />
            <path d="M6 2.5v11" />
          </svg>
        </button>
        <button class="icon-button" title="搜索（⌘K）" @click="toggleSearch">
          <svg viewBox="0 0 16 16">
            <circle cx="7" cy="7" r="4.5" />
            <path d="m10.5 10.5 3 3" />
          </svg>
        </button>
        <button class="icon-button" title="打开工作区" @click="chooseCollection">
          <svg viewBox="0 0 16 16">
            <path
              d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 2h4.5A1.5 1.5 0 0 1 14 6.5v5A1.5 1.5 0 0 1 12.5 13h-9A1.5 1.5 0 0 1 2 11.5z"
            />
          </svg>
        </button>
      </div>
    </header>

    <div class="app-body" :class="{ 'sidebar-hidden': !sidebarVisible }">
      <aside class="sidebar">
        <div class="sidebar-header">
          <span class="sidebar-title">Collections</span>
          <div class="sidebar-header-actions">
            <button class="icon-button small" title="搜索（⌘K）" @click="toggleSearch">
              <svg viewBox="0 0 16 16">
                <circle cx="7" cy="7" r="4.5" />
                <path d="m10.5 10.5 3 3" />
              </svg>
            </button>
            <div class="sidebar-add">
              <button
                class="icon-button small"
                :title="addMenuOpen ? '收起添加菜单' : '添加'"
                @click.stop="addMenuOpen = !addMenuOpen"
              >
                <svg viewBox="0 0 16 16"><path d="M8 3v10M3 8h10" /></svg>
              </button>
              <div v-if="addMenuOpen" class="menu-backdrop" @click="addMenuOpen = false"></div>
              <div v-if="addMenuOpen" class="dropdown add-dropdown">
                <button
                  class="dropdown-item"
                  @click="
                    addMenuOpen = false;
                    openNewCollectionDialog();
                  "
                >
                  新建集合…
                </button>
                <button
                  class="dropdown-item"
                  :disabled="!workspace"
                  :title="workspace ? '' : '请先打开 Workspace'"
                  @click="addExistingCollection"
                >
                  添加已有集合…
                </button>
                <button
                  class="dropdown-item"
                  @click="
                    addMenuOpen = false;
                    chooseCollection();
                  "
                >
                  打开工作区…
                </button>
                <div class="dropdown-separator"></div>
                <button
                  class="dropdown-item"
                  :disabled="!workspace"
                  :title="workspace ? '' : '请先打开或新建集合'"
                  @click="
                    addMenuOpen = false;
                    openPostmanImportDialog(activeCollectionRoot);
                  "
                >
                  导入 Postman JSON…
                </button>
                <button
                  class="dropdown-item"
                  :disabled="!workspace"
                  :title="workspace ? '' : '请先打开或新建集合'"
                  @click="
                    addMenuOpen = false;
                    openPostmanNativeGitImportDialog(activeCollectionRoot);
                  "
                >
                  导入 Postman Git v3…
                </button>
              </div>
            </div>
          </div>
        </div>
        <div v-if="searchOpen" class="sidebar-search">
          <svg viewBox="0 0 16 16">
            <circle cx="7" cy="7" r="4.5" />
            <path d="m10.5 10.5 3 3" />
          </svg>
          <input
            ref="searchInput"
            v-model="treeFilter"
            placeholder="搜索请求、文件夹或方法"
            spellcheck="false"
            @keydown.esc="closeSearch"
          />
          <button v-if="treeFilter" class="search-clear" title="清除筛选" @click="treeFilter = ''">
            ×
          </button>
        </div>

        <div class="tree">
          <div v-if="!workspace" class="sidebar-empty">
            打开一个包含 <code>opencollection.yml</code> 的目录，或包含多个集合的上级目录。
          </div>
          <div v-else-if="!flatRows.length" class="sidebar-empty">
            {{ treeFilter ? "没有匹配的请求。" : "这个工作区没有可显示的请求。" }}
          </div>
          <div
            v-for="row in flatRows"
            :key="`${row.kind}-${row.collectionRoot}-${row.path}-${row.name}`"
            class="tree-row"
            :class="{
              collection: row.kind === 'collection',
              selected:
                (row.kind === 'collection' &&
                  collectionViewActive &&
                  row.collectionRoot === activeCollectionRoot) ||
                (row.kind === 'request' &&
                  !collectionViewActive &&
                  row.collectionRoot === activeCollectionRoot &&
                  row.id === request?.id),
              'selected-folder':
                row.kind === 'folder' &&
                row.collectionRoot === activeCollectionRoot &&
                row.path === activeRequestFolderPath,
              unsupported: row.kind === 'unsupported',
            }"
            :title="row.name"
            @click="selectRow(row)"
            @contextmenu="showContextMenu($event, rowMenuTarget(row), row)"
          >
            <span class="tree-indent" :style="{ width: `${8 + row.depth * 14}px` }"></span>
            <span
              v-if="row.hasChildren"
              class="tree-chevron"
              :class="{ collapsed: row.collapsed }"
              @click.stop="toggleNode(row)"
            >
              <svg viewBox="0 0 12 12"><path d="m3 4.5 3 3 3-3" /></svg>
            </span>
            <span v-else class="tree-chevron"></span>
            <template v-if="row.kind === 'collection'">
              <svg class="tree-icon" viewBox="0 0 16 16">
                <path d="M2.5 5 8 2l5.5 3v6L8 14l-5.5-3z" />
                <path d="M2.5 5 8 8l5.5-3M8 8v6" />
              </svg>
            </template>
            <template v-else-if="row.kind === 'folder'">
              <svg class="tree-icon" viewBox="0 0 16 16">
                <path
                  d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 2h4.5A1.5 1.5 0 0 1 14 6.5v5A1.5 1.5 0 0 1 12.5 13h-9A1.5 1.5 0 0 1 2 11.5z"
                />
              </svg>
            </template>
            <template v-else>
              <span
                class="method-tag"
                :style="{ color: row.method ? methodColor(row.method) : 'var(--text-0)' }"
              >
                {{ row.method || (row.kind === "request" ? "REQ" : "—") }}
              </span>
            </template>
            <span class="tree-label">{{ row.name }}</span>
            <span v-if="statusLabel(row)" class="tree-status">{{ statusLabel(row) }}</span>
          </div>
        </div>

        <div v-if="activeCollection" class="env-section">
          <button
            class="env-header"
            :title="environmentsCollapsed ? '展开环境' : '收起环境'"
            @click="environmentsCollapsed = !environmentsCollapsed"
          >
            <svg
              class="env-chevron"
              :class="{ collapsed: environmentsCollapsed }"
              viewBox="0 0 12 12"
            >
              <path d="m3 4.5 3 3 3-3" />
            </svg>
            <span>ENVIRONMENTS</span>
          </button>
          <div v-if="!environmentsCollapsed" class="env-list">
            <div
              v-for="item in workspace?.environments ?? []"
              :key="item.name"
              class="env-row"
              :class="{ active: item.name === environment }"
              :title="item.name"
              role="button"
              tabindex="0"
              @click="environment = item.name"
              @keydown.enter="environment = item.name"
            >
              <span class="env-name">{{ item.name }}</span>
              <span class="env-actions">
                <button
                  class="env-action"
                  title="编辑环境"
                  @click.stop="openEnvironmentEditor(item.name)"
                >
                  ✎
                </button>
                <button
                  class="env-action"
                  title="删除环境"
                  @click.stop="deleteEnvironment(item.name)"
                >
                  ×
                </button>
              </span>
              <svg v-if="item.name === environment" class="env-check" viewBox="0 0 16 16">
                <circle cx="8" cy="8" r="6.5" />
                <path d="m5.2 8.2 1.9 1.9 3.9-4.2" />
              </svg>
            </div>
            <button class="env-add" @click="openEnvironmentEditor()">
              + New Environment
            </button>
            <div v-if="!(workspace?.environments.length ?? 0)" class="env-empty">
              这个 Workspace 没有环境。
            </div>
          </div>
        </div>

        <div class="sidebar-footer">
          <button class="sidebar-section" @click="flash('API Specs 将在后续版本提供')">
            <svg viewBox="0 0 16 16">
              <path d="M4 2.5h6L13 5.5v8H4z" />
              <path d="M6.5 2.5v3h4v-3M6.5 10h3" />
            </svg>
            <span>API Specs</span>
            <span class="section-plus">+</span>
          </button>
          <button class="sidebar-section" @click="flash('Mock Servers 将在后续版本提供')">
            <svg viewBox="0 0 16 16">
              <rect x="2.5" y="3" width="11" height="4" rx="1" />
              <rect x="2.5" y="9" width="11" height="4" rx="1" />
              <path d="M5 5h.1M5 11h.1" />
            </svg>
            <span>Mock Servers</span>
            <span class="section-plus">+</span>
          </button>
        </div>
      </aside>

      <main class="content">
        <div class="collection-header">
          <div class="collection-switcher">
            <button
              class="collection-button"
              :disabled="!workspace"
              @click.stop="collectionMenuOpen = !collectionMenuOpen"
            >
              <svg viewBox="0 0 16 16">
                <path d="M2.5 5 8 2l5.5 3v6L8 14l-5.5-3z" />
                <path d="M2.5 5 8 8l5.5-3M8 8v6" />
              </svg>
              <span>{{ activeCollectionDisplayName || "未打开集合" }}</span>
              <svg class="chevron" viewBox="0 0 12 12"><path d="m3 4.5 3 3 3-3" /></svg>
            </button>
            <div v-if="collectionMenuOpen" class="menu-backdrop" @click="collectionMenuOpen = false"></div>
            <div v-if="collectionMenuOpen" class="dropdown">
              <button
                v-for="item in workspace?.collections ?? []"
                :key="item.root"
                class="dropdown-item"
                :class="{ active: item.root === activeCollectionRoot }"
                @click="switchCollection(item.root)"
              >
                <span class="dropdown-name">{{ collectionDisplayName(item, workspace?.collections ?? []) }}</span>
                <span v-if="item.root === activeCollectionRoot" class="dropdown-check">✓</span>
              </button>
              <div class="dropdown-separator"></div>
              <button class="dropdown-item" @click="addExistingCollection">
                添加已有集合…
              </button>
              <button class="dropdown-item" @click="openNewCollectionDialog">
                新建集合…
              </button>
              <button
                class="dropdown-item"
                :disabled="!activeCollectionRoot || (workspace?.collections.length ?? 0) < 2"
                @click="moveActiveCollection(-1)"
              >
                ↑ 上移当前集合
              </button>
              <button
                class="dropdown-item"
                :disabled="!activeCollectionRoot || (workspace?.collections.length ?? 0) < 2"
                @click="moveActiveCollection(1)"
              >
                ↓ 下移当前集合
              </button>
              <button
                class="dropdown-item danger-text"
                :disabled="!activeCollectionRoot"
                @click="removeActiveCollectionMember"
              >
                从 Workspace 移除当前集合
              </button>
              <button
                class="dropdown-item"
                @click="
                  collectionMenuOpen = false;
                  openPostmanNativeGitImportDialog(activeCollectionRoot);
                "
              >
                导入 Postman Git v3…
              </button>
              <button
                class="dropdown-item"
                @click="
                  collectionMenuOpen = false;
                  openPostmanImportDialog(activeCollectionRoot);
                "
              >
                导入 Postman JSON…
              </button>
              <button
                class="dropdown-item"
                @click="
                  collectionMenuOpen = false;
                  chooseCollection();
                "
              >
                打开其他工作区…
              </button>
            </div>
          </div>
          <div class="collection-actions">
            <span v-if="runningTabCount" class="running-pill">
              <span class="spinner"></span>
              {{ runningTabCount > 1 ? `${runningTabCount} 个执行中` : "执行中" }}
            </span>
            <label class="env-pill" :class="{ disabled: !activeCollection }">
              <svg viewBox="0 0 16 16">
                <circle cx="8" cy="8" r="5.5" />
                <path d="M2.5 8h11M8 2.5c1.8 1.7 1.8 9.3 0 11M8 2.5c-1.8 1.7-1.8 9.3 0 11" />
              </svg>
              <select
                v-model="environment"
                :disabled="!activeCollection || restoringRecentWorkspace || openingWorkspace"
              >
                <option value="">无环境</option>
                <option
                  v-for="item in workspace?.environments ?? []"
                  :key="item.name"
                  :value="item.name"
                >
                  {{ item.name }}
                </option>
              </select>
              <svg class="chevron" viewBox="0 0 12 12"><path d="m3 4.5 3 3 3-3" /></svg>
            </label>
            <button
              class="icon-button framed"
              title="保存当前环境（秘密值写入 Keychain）"
              :disabled="!environment || !activeCollection || running"
              @click="saveEnvironment"
            >
              <svg viewBox="0 0 16 16">
                <path d="M3 2.5h8L13.5 5v8.5h-11z" />
                <path d="M5 2.5v4h6v-4M5 13.5v-4h6v4" />
              </svg>
            </button>
          </div>
        </div>

        <div v-if="activeCollection" class="request-tabbar">
          <div
            class="request-tab collection-tab"
            :class="{ active: collectionViewActive }"
            role="tab"
            :aria-selected="collectionViewActive"
            tabindex="0"
            title="集合概览"
            @click="showCollection(activeCollectionRoot)"
            @keydown.enter="showCollection(activeCollectionRoot)"
            @keydown.space.prevent="showCollection(activeCollectionRoot)"
          >
            <svg class="collection-tab-icon" viewBox="0 0 16 16">
              <path d="M2.5 5 8 2l5.5 3v6L8 14l-5.5-3z" />
              <path d="M2.5 5 8 8l5.5-3M8 8v6" />
            </svg>
            <span class="tab-name">{{ activeCollectionDisplayName || "集合" }}</span>
          </div>
          <div
            v-for="tab in openRequestTabs"
            :key="tab.key"
            class="request-tab"
            :class="{
              active: !collectionViewActive && tab.key === activeRequestTabKey,
            }"
            :data-tab-key="tab.key"
            role="tab"
            :aria-selected="
              !collectionViewActive && tab.key === activeRequestTabKey
            "
            tabindex="0"
            :title="`${collectionName(tab.collectionRoot)} / ${tab.draft.name}`"
            @click="activateRequestTab(tab.key)"
            @keydown.enter="activateRequestTab(tab.key)"
            @keydown.space.prevent="activateRequestTab(tab.key)"
            @contextmenu="showContextMenu($event, 'tab', null, tab.key)"
          >
            <span class="tab-method" :style="{ color: methodColor(tab.draft.method) }">
              {{ tab.draft.method }}
            </span>
            <span class="tab-name">{{ tab.draft.name }}</span>
            <span
              v-if="requestTabDirty(tab)"
              class="tab-dirty"
              title="有未保存修改"
            ></span>
            <span v-if="tab.running" class="spinner tab-spinner"></span>
            <button
              class="tab-close"
              :disabled="tab.running"
              :title="tab.running ? '执行中，暂不能关闭' : '关闭请求'"
              @click.stop="closeRequestTab(tab.key)"
            >
              ×
            </button>
          </div>
          <button
            class="icon-button tab-add"
            :disabled="!activeCollection"
            title="新建请求"
            @click="openCreateDialog('request', null)"
          >+</button>
        </div>

        <template v-if="collectionViewActive">
          <div class="collection-view">
            <div class="collection-toolbar">
              <div class="collection-tabs">
                <button
                  :class="{ active: collectionTab === 'scripts' }"
                  @click="collectionTab = 'scripts'"
                >
                  Scripts
                </button>
                <button
                  :class="{ active: collectionTab === 'headers' }"
                  @click="collectionTab = 'headers'"
                >
                  Headers
                </button>
                <button
                  :class="{ active: collectionTab === 'vars' }"
                  @click="collectionTab = 'vars'"
                >
                  Vars
                </button>
                <button
                  :class="{ active: collectionTab === 'auth' }"
                  @click="collectionTab = 'auth'"
                >
                  Auth
                </button>
                <button
                  :class="{ active: collectionTab === 'settings' }"
                  @click="collectionTab = 'settings'"
                >
                  Settings
                </button>
                <button
                  :class="{ active: collectionTab === 'overview' }"
                  @click="collectionTab = 'overview'"
                >
                  Overview
                </button>
              </div>
              <button
                v-if="collectionTab !== 'overview'"
                class="send-button collection-save"
                :disabled="collectionSaving || !collectionSource || !collectionDirty"
                @click="saveCollectionScripts"
              >
                {{ collectionSaving ? "保存中…" : "Save" }}
              </button>
            </div>
            <div v-if="globalError" class="alert error collection-alert">
              <svg class="alert-icon" viewBox="0 0 16 16">
                <circle cx="8" cy="8" r="6" />
                <path d="M8 7v4M8 5.2v.1" />
              </svg>
              <span>{{ globalError }}</span>
              <button class="alert-close" title="关闭" @click="globalError = null">×</button>
            </div>
            <div v-if="collectionTab === 'scripts'" class="collection-editor">
              <div v-if="!collectionSource" class="panel-empty">
                集合根文件不可读取，无法编辑集合级脚本。
              </div>
              <template v-else>
                <div class="panel-header">
                  <span class="panel-heading">
                    Collection Pre Request
                    <span class="inherited-badge">集合级</span>
                  </span>
                </div>
                <textarea
                  v-model="collectionPre"
                  class="code collection-script-editor"
                  spellcheck="false"
                  placeholder="// 集合内所有请求发送前执行"
                ></textarea>
                <div v-if="collectionPreCount > 1" class="panel-hint compact-hint">
                  此阶段有 {{ collectionPreCount }} 条集合级脚本；修改并保存后会合并为一条。
                </div>
                <div class="panel-header">
                  <span class="panel-heading">
                    Collection Post Response
                    <span class="inherited-badge">集合级</span>
                  </span>
                </div>
                <textarea
                  v-model="collectionPost"
                  class="code collection-script-editor"
                  spellcheck="false"
                  placeholder="// 集合内所有请求收到响应后执行"
                ></textarea>
                <div v-if="collectionPostCount > 1" class="panel-hint compact-hint">
                  此阶段有 {{ collectionPostCount }} 条集合级脚本；修改并保存后会合并为一条。
                </div>
                <div class="panel-hint">
                  保存时只更新 <code>request.scripts</code>，其他字段和集合文件保持原样；执行顺序为集合
                  Pre → 请求 Pre，请求 Post → 集合 Post。
                  <button class="link-button" @click="revealCollectionFile">在 Finder 中显示</button>
                </div>
              </template>
            </div>
            <div v-else-if="collectionTab === 'headers'" class="collection-editor">
              <ConfigEditor
                section="headers"
                :headers="collectionHeaders"
              />
            </div>
            <div v-else-if="collectionTab === 'vars'" class="collection-editor">
              <ConfigEditor
                section="variables"
                :variables="collectionVariables"
              />
            </div>
            <div v-else-if="collectionTab === 'auth'" class="collection-editor">
              <ConfigEditor
                section="auth"
                :auth="collectionAuth"
              />
            </div>
            <div v-else-if="collectionTab === 'settings'" class="collection-editor">
              <ConfigEditor
                section="settings"
                :settings="collectionSettings"
              />
            </div>
            <div v-else class="collection-overview">
              <div class="overview-row">
                <span class="overview-label">Name</span>
                <span>{{ activeCollectionDisplayName || "未命名" }}</span>
              </div>
              <div class="overview-row">
                <span class="overview-label">Path</span>
                <code>{{ activeCollection?.root }}</code>
              </div>
              <div class="overview-row">
                <span class="overview-label">Root file</span>
                <code>{{ collectionFile }}</code>
              </div>
              <div class="overview-row">
                <span class="overview-label">Environments</span>
                <span>{{ workspace?.environments.length ?? 0 }}</span>
              </div>
              <div class="overview-row">
                <span class="overview-label">Scripts</span>
                <span>{{ activeCollection?.scripts.length ?? 0 }}</span>
              </div>
              <div v-if="collectionDiagnostics.length" class="collection-diagnostics">
                <div class="panel-header"><span class="panel-heading">Diagnostics</span></div>
                <div
                  v-for="(item, index) in collectionDiagnostics"
                  :key="index"
                  class="diagnostic"
                >
                  <div class="diagnostic-head">
                    <span class="badge" :class="item.blocks_execution ? 'warn' : ''">
                      {{ item.kind }}
                    </span>
                    <span class="path">{{ item.path }}{{ item.field ? ` ${item.field}` : "" }}</span>
                  </div>
                  <div>{{ item.message }}</div>
                </div>
              </div>
              <div v-else class="panel-hint">没有集合级诊断。</div>
            </div>
          </div>
        </template>
        <template v-else-if="folderViewActive">
          <div class="collection-view">
            <div class="collection-toolbar">
              <div class="collection-tabs">
                <button
                  :class="{ active: folderTab === 'headers' }"
                  @click="folderTab = 'headers'"
                >
                  Headers
                </button>
                <button
                  :class="{ active: folderTab === 'vars' }"
                  @click="folderTab = 'vars'"
                >
                  Vars
                </button>
                <button
                  :class="{ active: folderTab === 'overview' }"
                  @click="folderTab = 'overview'"
                >
                  Overview
                </button>
              </div>
              <button
                v-if="folderTab !== 'overview'"
                class="send-button collection-save"
                :disabled="folderSaving || !folderDirty"
                @click="saveFolderConfig"
              >
                {{ folderSaving ? "保存中…" : "Save" }}
              </button>
            </div>
            <div v-if="globalError" class="alert error collection-alert">
              <span>{{ globalError }}</span>
              <button class="alert-close" title="关闭" @click="globalError = null">×</button>
            </div>
            <div v-if="folderTab === 'headers'" class="collection-editor">
              <ConfigEditor section="headers" :headers="folderHeaders" />
            </div>
            <div v-else-if="folderTab === 'vars'" class="collection-editor">
              <ConfigEditor section="variables" :variables="folderVariables" />
            </div>
            <div v-else class="collection-overview">
              <div class="overview-row">
                <span class="overview-label">Name</span>
                <span>{{ folderConfig?.name || activeFolderRow?.name || "文件夹" }}</span>
              </div>
              <div class="overview-row">
                <span class="overview-label">Path</span>
                <code>{{ folderConfig?.path }}</code>
              </div>
              <div class="overview-row">
                <span class="overview-label">Folder file</span>
                <code>{{ folderConfig?.hash ? "folder.yml" : "保存后创建 folder.yml" }}</code>
              </div>
              <div class="overview-row">
                <span class="overview-label">Headers</span>
                <span>{{ folderHeaders.length }}</span>
              </div>
              <div class="overview-row">
                <span class="overview-label">Variables</span>
                <span>{{ folderVariables.length }}</span>
              </div>
              <div class="panel-hint">
                文件夹级配置会应用到该文件夹下所有请求；保存后重新加载集合。
                当前可编辑 Header/Vars；文件夹级 Auth/Settings/Scripts 仍受执行器限制，保存时保持原样。
              </div>
            </div>
          </div>
        </template>
        <template v-else-if="draft">
          <div class="urlbar">
            <div class="url-shell">
              <select
                v-model="draft.method"
                class="method-select"
                :style="{ color: methodColor(draft.method) }"
                title="请求方法"
              >
                <option v-for="method in METHODS" :key="method" :value="method">
                  {{ method }}
                </option>
              </select>
              <span class="url-divider"></span>
              <input
                v-model="draft.url"
                class="url-input"
                placeholder="输入 URL 或粘贴 cURL"
                spellcheck="false"
                @paste="handleUrlPaste"
                @mousemove="onVariableMouseMove"
                @mouseleave="scheduleHideVariableTip"
                @input="hideVariableTip"
                @scroll="hideVariableTip"
                @blur="scheduleHideVariableTip"
              />
              <button
                class="icon-button save-icon"
                :class="{ dirty: activeTabDirty }"
                :disabled="!activeTabDirty || activeTabSaving"
                title="保存请求（⌘S）"
                @click="saveRequestTab(activeRequestTab)"
              >
                <svg viewBox="0 0 16 16">
                  <path d="M3 2.5h8.5L14 5v8.5H3z" />
                  <path d="M5.5 2.5v4h5v-4M5.5 10h5" />
                </svg>
                <span v-if="activeTabDirty" class="save-dot"></span>
              </button>
              <button class="icon-button" title="查看 YAML 源码" @click="activeTab = 'yaml'">
                <svg viewBox="0 0 16 16">
                  <path d="m5.5 4.5-3 3.5 3 3.5M10.5 4.5l3 3.5-3 3.5" />
                </svg>
              </button>
              <button class="icon-button" title="执行历史" @click="activeTab = 'history'">
                <svg viewBox="0 0 16 16">
                  <circle cx="8" cy="8" r="5.5" />
                  <path d="M8 4.5V8l2.5 1.5" />
                </svg>
              </button>
              <button
                class="icon-button"
                title="更多操作"
                @click.stop="showContextMenu($event, 'toolbar')"
              >
                ⋯
              </button>
            </div>
            <button
              v-if="!running"
              class="send-button"
              :disabled="request?.status === 'blocked' || bodyUnsupported"
              @click="send"
            >
              Send
            </button>
            <button v-else class="send-button cancel" @click="cancel">Cancel</button>
          </div>

          <div class="subtabs">
            <button
              v-for="tab in requestTabs"
              :key="tab.id"
              class="subtab"
              :class="{ active: activeTab === tab.id }"
              @click="activeTab = tab.id"
            >
              {{ tab.label }}
              <span v-if="tab.count" class="tab-count">{{ tab.count }}</span>
            </button>
          </div>

          <div v-if="diagnostics.length" class="diagnostics-bar">
            <svg viewBox="0 0 16 16">
              <circle cx="8" cy="8" r="6" />
              <path d="M8 7v4M8 5.2v.1" />
            </svg>
            <span>
              {{ diagnostics.length }} 条诊断{{ request?.status === "blocked" ? "，执行已阻止" : "" }}
            </span>
            <button class="link-button" @click="activeTab = 'diagnostics'">查看</button>
          </div>

          <div class="request-editor">
            <div v-if="activeTab === 'params'" class="panel">
              <div class="panel-header">
                <span class="panel-heading">Query</span>
                <div class="panel-actions">
                  <button class="link-button" @click="bulkEdit ? applyBulkEdit() : enterBulkEdit()">
                    {{ bulkEdit ? "Apply" : "Bulk Edit" }}
                  </button>
                  <button class="ghost-button" @click="addParam">+ Add</button>
                </div>
              </div>
              <textarea
                v-if="bulkEdit"
                v-model="bulkText"
                class="code bulk-editor"
                spellcheck="false"
                placeholder="name: value&#10;// 被禁用的参数: value"
              ></textarea>
              <table v-else class="kv-table">
                <thead>
                  <tr>
                    <th class="col-name">Name</th>
                    <th>Value</th>
                    <th class="col-enabled">Enabled</th>
                    <th class="col-actions"></th>
                  </tr>
                </thead>
                <tbody>
                  <tr v-for="(param, index) in draft.params" :key="index">
                    <td>
                      <input
                        v-model="param.name"
                        placeholder="Name"
                        spellcheck="false"
                        @mousemove="onVariableMouseMove"
                        @mouseleave="scheduleHideVariableTip"
                        @input="hideVariableTip"
                        @scroll="hideVariableTip"
                        @blur="scheduleHideVariableTip"
                      />
                    </td>
                    <td>
                      <input
                        v-model="param.value"
                        placeholder="Value"
                        spellcheck="false"
                        @mousemove="onVariableMouseMove"
                        @mouseleave="scheduleHideVariableTip"
                        @input="hideVariableTip"
                        @scroll="hideVariableTip"
                        @blur="scheduleHideVariableTip"
                      />
                    </td>
                    <td class="cell-center">
                      <input
                        type="checkbox"
                        :checked="!param.disabled"
                        title="启用参数"
                        @change="toggleParam(param)"
                      />
                    </td>
                    <td class="cell-actions">
                      <button class="row-action" title="删除参数" @click="removeParam(index)">×</button>
                    </td>
                  </tr>
                  <tr v-if="!draft.params.length" class="empty-row">
                    <td colspan="4">没有查询参数。URL 中的查询字符串会按原样发送。</td>
                  </tr>
                </tbody>
              </table>
              <div class="panel-header path-header">
                <span class="panel-heading">Path</span>
              </div>
              <div class="panel-hint">路径参数请直接在 URL 中编辑；Trove 会按原样发送 URL。</div>
            </div>

            <div v-else-if="activeTab === 'body'" class="panel">
              <div class="panel-header">
                <span class="panel-heading">Body</span>
                <div class="panel-actions">
                  <button
                    v-if="draft.body_type === 'json'"
                    class="ghost-button"
                    @click="formatBodyJson"
                  >
                    Format JSON
                  </button>
                  <select v-model="draft.body_type" class="compact-select">
                    <option value="none">None</option>
                    <option value="json">JSON / JSONC</option>
                    <option value="text">Text</option>
                    <option value="form-urlencoded">Form URL Encoded</option>
                    <option value="multipart-form">Multipart Form</option>
                    <option value="file">File</option>
                  </select>
                </div>
              </div>
              <textarea
                v-if="draft.body_type !== 'none'"
                v-model="draft.body_data"
                class="code body-editor"
                spellcheck="false"
                :placeholder="
                  draft.body_type === 'form-urlencoded'
                    ? '[{\&quot;name\&quot;:\&quot;field\&quot;,\&quot;value\&quot;:\&quot;value\&quot;}]'
                    : draft.body_type === 'multipart-form'
                      ? '[{\&quot;name\&quot;:\&quot;field\&quot;,\&quot;type\&quot;:\&quot;text\&quot;,\&quot;value\&quot;:\&quot;value\&quot;},{\&quot;name\&quot;:\&quot;upload\&quot;,\&quot;type\&quot;:\&quot;file\&quot;,\&quot;value\&quot;:\&quot;/path/file\&quot;}]'
                      : draft.body_type === 'file'
                        ? '[{\&quot;filePath\&quot;:\&quot;/path/file\&quot;,\&quot;contentType\&quot;:\&quot;application/octet-stream\&quot;,\&quot;selected\&quot;:true}]'
                        : '请求体'
                "
              ></textarea>
              <div v-else class="panel-hint">这个请求没有请求体。</div>
              <div
                v-if="['form-urlencoded', 'multipart-form', 'file'].includes(draft.body_type)"
                class="panel-hint"
              >
                Form、Multipart 与文件正文使用 JSON 结构编辑；文件字段值可填路径或路径数组。
              </div>
            </div>

            <div v-else-if="activeTab === 'headers'" class="panel">
              <div class="panel-header">
                <span class="panel-heading">Headers</span>
                <button class="ghost-button" @click="addHeader">+ Add</button>
              </div>
              <table class="kv-table">
                <thead>
                  <tr>
                    <th class="col-name">Name</th>
                    <th>Value</th>
                    <th class="col-enabled">Enabled</th>
                    <th class="col-actions"></th>
                  </tr>
                </thead>
                <tbody>
                  <tr v-for="(header, index) in draft.headers" :key="index">
                    <td>
                      <input
                        v-model="header.name"
                        placeholder="Name"
                        spellcheck="false"
                        @mousemove="onVariableMouseMove"
                        @mouseleave="scheduleHideVariableTip"
                        @input="hideVariableTip"
                        @scroll="hideVariableTip"
                        @blur="scheduleHideVariableTip"
                      />
                    </td>
                    <td>
                      <input
                        v-model="header.value"
                        placeholder="Value"
                        spellcheck="false"
                        @mousemove="onVariableMouseMove"
                        @mouseleave="scheduleHideVariableTip"
                        @input="hideVariableTip"
                        @scroll="hideVariableTip"
                        @blur="scheduleHideVariableTip"
                      />
                    </td>
                    <td class="cell-center">
                      <input
                        type="checkbox"
                        :checked="!header.disabled"
                        title="启用请求头"
                        @change="toggleHeader(header)"
                      />
                    </td>
                    <td class="cell-actions">
                      <button class="row-action" title="删除请求头" @click="removeHeader(index)">
                        ×
                      </button>
                    </td>
                  </tr>
                  <tr v-if="!draft.headers.length" class="empty-row">
                    <td colspan="4">这个请求没有自己的 Header；继承 Header 见下方。</td>
                  </tr>
                </tbody>
              </table>
              <div v-if="inheritedRequestHeaders.length" class="inherited-headers">
                <div class="panel-header path-header">
                  <span class="panel-heading">
                    Inherited Headers
                    <span class="inherited-badge">文件夹</span>
                  </span>
                </div>
                <table class="kv-table inherited-table">
                  <tbody>
                    <tr v-for="(header, index) in inheritedRequestHeaders" :key="index">
                      <td class="mono cell-text">{{ header.name }}</td>
                      <td class="mono cell-text">{{ header.value }}</td>
                      <td class="cell-center muted-note">
                        {{ header.disabled ? "disabled" : "" }}
                      </td>
                    </tr>
                  </tbody>
                </table>
                <div class="panel-hint">
                  来自 folder.yml，只读；保存只写请求文件里的 Header。
                </div>
              </div>
            </div>

            <div v-else-if="activeTab === 'auth'" class="panel">
              <ConfigEditor
                section="auth"
                :auth="draft.auth_model"
              />
            </div>

            <div v-else-if="activeTab === 'vars'" class="panel">
              <ConfigEditor
                section="variables"
                :variables="draft.variables"
                :inherited-variables="inheritedVariableRows"
              />
            </div>

            <div v-else-if="activeTab === 'script'" class="panel">
              <template v-if="collectionPreScript">
                <div class="panel-header">
                  <span class="panel-heading">
                    Collection Pre Request
                    <span class="inherited-badge">集合级</span>
                  </span>
                </div>
                <textarea
                  :value="collectionPreScript"
                  class="code script-editor readonly"
                  readonly
                  spellcheck="false"
                ></textarea>
              </template>
              <div class="panel-header"><span class="panel-heading">Pre Request</span></div>
              <textarea
                v-model="draft.before_script"
                class="code script-editor"
                spellcheck="false"
                placeholder="// 在发送请求前执行"
              ></textarea>
              <div class="panel-header"><span class="panel-heading">Post Response</span></div>
              <textarea
                v-model="draft.after_script"
                class="code script-editor"
                spellcheck="false"
                placeholder="// 在收到响应后执行"
              ></textarea>
              <template v-if="collectionPostScript">
                <div class="panel-header">
                  <span class="panel-heading">
                    Collection Post Response
                    <span class="inherited-badge">集合级</span>
                  </span>
                </div>
                <textarea
                  :value="collectionPostScript"
                  class="code script-editor readonly"
                  readonly
                  spellcheck="false"
                ></textarea>
              </template>
              <div v-if="collectionPreScript || collectionPostScript" class="panel-hint">
                集合级脚本来自 <code>{{ collectionFile }}</code>，当前只读；执行顺序为集合
                Pre → 请求 Pre，请求 Post → 集合 Post。
                <button class="link-button" @click="revealCollectionFile">在 Finder 中显示</button>
              </div>
            </div>

            <div v-else-if="activeTab === 'assert'" class="panel">
              <div class="panel-empty">
                断言编辑尚未实现。可以先用 Script 面板编写自定义校验。
              </div>
            </div>

            <div v-else-if="activeTab === 'tests'" class="panel">
              <div class="panel-empty">
                测试结果汇总尚未实现。脚本日志可在响应区的 Timeline 面板查看。
              </div>
            </div>

            <div v-else-if="activeTab === 'docs'" class="panel">
              <ConfigEditor
                section="docs"
                :docs="draft.docs"
                @update:docs="updateRequestDocs"
              />
            </div>

            <div v-else-if="activeTab === 'file'" class="panel">
              <div class="panel-header"><span class="panel-heading">File</span></div>
              <div class="file-path">{{ request?.path }}</div>
              <div class="panel-actions file-actions">
                <button class="ghost-button" @click="revealRequestFile">在 Finder 中显示</button>
                <button
                  class="ghost-button"
                  @click="copyText(request?.path ?? '', '路径已复制')"
                >
                  复制路径
                </button>
              </div>
              <div class="panel-hint">
                Trove 直接读写该 OpenCollection 文件，不会隐藏或重排原始字段。
              </div>
            </div>

            <div v-else-if="activeTab === 'settings'" class="panel">
              <ConfigEditor
                section="settings"
                :settings="draft.settings_model"
              />
            </div>

            <div v-else-if="activeTab === 'history'" class="panel">
              <div class="panel-header">
                <span class="panel-heading">History</span>
                <button class="ghost-button" :disabled="historyLoading" @click="loadHistory">
                  {{ historyLoading ? "加载中…" : "刷新" }}
                </button>
              </div>
              <table v-if="history.length" class="kv-table history-table">
                <thead>
                  <tr>
                    <th class="col-execution">Execution</th>
                    <th class="col-status">Status</th>
                    <th class="col-duration">Duration</th>
                    <th class="col-logs">Logs</th>
                  </tr>
                </thead>
                <tbody>
                  <tr v-for="entry in history" :key="entry.chain_id">
                    <td class="mono cell-text">#{{ entry.chain_id }}</td>
                    <td class="cell-text">
                      <span class="history-status" :class="entry.status">{{ entry.status }}</span>
                    </td>
                    <td class="cell-text">{{ entry.duration_ms }} ms</td>
                    <td class="cell-text">{{ entry.log_count }}</td>
                  </tr>
                </tbody>
              </table>
              <div v-else class="panel-empty">
                {{ historyLoading ? "正在读取执行历史…" : "还没有这个请求的执行记录。" }}
              </div>
            </div>

            <div v-else-if="activeTab === 'yaml'" class="panel">
              <div class="panel-header">
                <span class="panel-heading">请求 YAML 源码</span>
                <button
                  class="ghost-button primary-ghost"
                  :disabled="loading || running || activeTabSaving || !activeTabDirty"
                  @click="saveYaml"
                >
                  保存
                </button>
              </div>
              <textarea
                v-model="yamlSource"
                class="code yaml-editor"
                spellcheck="false"
                @input="markYamlEdited"
              ></textarea>
              <div class="panel-hint">
                保存会校验 YAML、检测外部修改并原子替换文件；在表单中修改后保存，只写入表单拥有的字段。
              </div>
            </div>

            <div v-else class="panel">
              <div v-if="!diagnostics.length" class="panel-empty">没有诊断。</div>
              <div v-for="(item, index) in diagnostics" :key="index" class="diagnostic">
                <div class="diagnostic-head">
                  <span class="badge" :class="item.blocks_execution ? 'warn' : ''">
                    {{ item.kind }}
                  </span>
                  <span class="path">{{ item.path }}{{ item.field ? ` ${item.field}` : "" }}</span>
                </div>
                <div>{{ item.message }}</div>
              </div>
            </div>
          </div>

          <section class="response-pane">
            <div class="response-tabs">
              <div class="response-tab-list">
                <button
                  v-for="tab in responseTabs"
                  :key="tab.id"
                  class="response-tab"
                  :class="{ active: responseTab === tab.id }"
                  @click="responseTab = tab.id"
                >
                  {{ tab.label }}
                  <span v-if="tab.count" class="tab-count">{{ tab.count }}</span>
                </button>
              </div>
              <div v-if="response" class="response-meta">
                <select v-model="responseFormat" class="compact-select format-select" title="响应显示格式">
                  <option value="auto">Auto</option>
                  <option value="json">JSON</option>
                  <option value="html">HTML</option>
                  <option value="text">Text</option>
                </select>
                <button
                  v-if="resolvedResponseFormat === 'html'"
                  class="icon-button"
                  :title="htmlPreview ? '查看源码' : '预览 HTML'"
                  @click="htmlPreview = !htmlPreview"
                >
                  <svg v-if="htmlPreview" viewBox="0 0 16 16">
                    <path d="M1.8 8s2.2-3.5 6.2-3.5S14.2 8 14.2 8 12 11.5 8 11.5 1.8 8 1.8 8Z" />
                    <circle cx="8" cy="8" r="1.7" />
                  </svg>
                  <svg v-else viewBox="0 0 16 16">
                    <path d="m5.5 4.5-3 3.5 3 3.5M10.5 4.5l3 3.5-3 3.5" />
                  </svg>
                </button>
                <span class="response-status" :class="statusClass(response.status)">
                  {{ statusText(response.status) }}
                </span>
                <span class="response-meta-text">{{ response.duration_ms }} ms</span>
                <span class="response-meta-text">{{ formatBytes(response.original_bytes) }}</span>
                <button class="icon-button" title="复制响应正文" @click="copyResponse">
                  <svg viewBox="0 0 16 16">
                    <rect x="5.5" y="5.5" width="7" height="7" rx="1.2" />
                    <path
                      d="M10.5 5.5v-1A1.5 1.5 0 0 0 9 3H4.5A1.5 1.5 0 0 0 3 4.5V9a1.5 1.5 0 0 0 1.5 1.5h1"
                    />
                  </svg>
                </button>
              </div>
            </div>
            <div class="response-content">
              <div v-if="error" class="alert error">
                <svg class="alert-icon" viewBox="0 0 16 16">
                  <circle cx="8" cy="8" r="6" />
                  <path d="M8 7v4M8 5.2v.1" />
                </svg>
                <span>{{ error }}</span>
                <button class="alert-close" title="关闭" @click="error = null">×</button>
              </div>
              <div v-if="running" class="response-loading">
                <span class="spinner"></span>请求发送中…
              </div>
              <template v-if="responseTab === 'response'">
                <div v-if="!response && !running" class="response-empty">
                  发送请求后在这里查看响应。
                </div>
                <template v-else-if="response">
                  <div v-if="response.truncated" class="alert warning">
                    <svg class="alert-icon" viewBox="0 0 16 16">
                      <circle cx="8" cy="8" r="6" />
                      <path d="M8 7v4M8 5.2v.1" />
                    </svg>
                    <span>
                      正文超过预览上限，仅显示前 2 MiB（原始
                      {{ response.original_bytes }} 字节）。
                    </span>
                  </div>
                  <iframe
                    v-if="resolvedResponseFormat === 'html' && htmlPreview"
                    class="html-frame"
                    :srcdoc="response.body"
                    sandbox=""
                    title="HTML 响应预览"
                  ></iframe>
                  <pre v-else class="response-body">{{ responseBodyText }}</pre>
                </template>
              </template>
              <template v-else-if="responseTab === 'headers'">
                <table v-if="response && response.headers.length" class="kv-table response-headers-table">
                  <thead>
                    <tr>
                      <th class="col-name">Name</th>
                      <th>Value</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr v-for="([name, value], index) in response.headers" :key="index">
                      <td class="mono header-name">{{ name }}</td>
                      <td class="mono header-value">{{ value }}</td>
                    </tr>
                  </tbody>
                </table>
                <div v-else class="panel-hint">还没有响应头。</div>
              </template>
              <template v-else-if="responseTab === 'timeline'">
                <div v-if="logs.length" class="timeline">
                  <div
                    v-for="(log, index) in logs"
                    :key="index"
                    class="timeline-row"
                    :class="log.level"
                  >
                    <span class="timeline-time">{{ formatLogTime(log.timestamp_millis) }}</span>
                    <span class="timeline-level">{{ log.level }}</span>
                    <span class="timeline-message">{{ log.message }}</span>
                  </div>
                </div>
                <div v-else class="panel-hint">还没有脚本日志。</div>
              </template>
              <template v-else>
                <div class="panel-empty">
                  测试与断言结果尚未汇总。脚本输出可在 Timeline 面板查看。
                </div>
              </template>
            </div>
          </section>
        </template>

        <div v-else class="content-empty">
          <div class="empty-mark">▤</div>
          <div v-if="workspace">从左侧选择一个请求开始。</div>
          <div v-else>
            打开一个 OpenCollection 工作区（或包含多个集合的上级目录）；选择 Postman Native Git v3 目录时会提示导入。
          </div>
          <button class="open-button" :disabled="openingWorkspace" @click="chooseCollection">
            {{ openingWorkspace ? "正在打开…" : "打开工作区" }}
          </button>
          <div v-if="globalError" class="alert error content-alert">
            <svg class="alert-icon" viewBox="0 0 16 16">
              <circle cx="8" cy="8" r="6" />
              <path d="M8 7v4M8 5.2v.1" />
            </svg>
            <span>{{ globalError }}</span>
          </div>
        </div>
      </main>
    </div>

    <div
      v-if="variableTip"
      class="variable-tip"
      :style="{ left: `${variableTip.left}px`, top: `${variableTip.top}px` }"
      @mouseenter="cancelHideVariableTip"
      @mouseleave="scheduleHideVariableTip"
    >
      <div class="variable-tip-head">
        <span class="variable-tip-name">{{ variableTip.name }}</span>
        <span
          v-if="hoveredVariable"
          class="variable-tip-source"
          :class="`source-${hoveredVariable.source}`"
        >
          {{ variableSourceLabel(hoveredVariable.source) }}
        </span>
      </div>
      <div v-if="hoveredVariable" class="variable-tip-value">
        <code>{{ variableValueLabel(hoveredVariable) }}</code>
        <button
          v-if="!hoveredVariable.secret && hoveredVariable.value"
          class="variable-tip-copy"
          title="复制变量值"
          @click="copyText(hoveredVariable.value ?? '', '变量值已复制')"
        >
          <svg viewBox="0 0 16 16">
            <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
            <path d="M10.5 5.5V4a1.5 1.5 0 0 0-1.5-1.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5" />
          </svg>
        </button>
      </div>
      <div v-if="hoveredVariable?.secret" class="variable-tip-note">
        秘密值已保存，界面不展示。
      </div>
      <div v-else-if="variableValuesLoading" class="variable-tip-note">读取中…</div>
      <div v-else-if="variableValuesError" class="variable-tip-note">
        {{ variableValuesError }}
      </div>
      <div v-else-if="!hoveredVariable" class="variable-tip-note">
        当前请求与环境没有生效的变量定义。
      </div>
    </div>

    <footer class="statusbar">
      <div class="status-left">
        <span class="status-dot" :class="{ off: !workspace }"></span>
        <span class="status-path" :title="recentPath">
          {{ workspace ? workspaceName : "未打开工作区" }}
        </span>
        <span v-if="workspace?.failures.length" class="status-warning">
          {{ workspace.failures.length }} 个集合打开失败
        </span>
      </div>
      <div class="status-right">
        <button class="status-button" @click="toggleSearch">
          <span>Search</span>
          <span class="status-key">⌘K</span>
        </button>
        <span v-if="environment" class="status-env">环境 {{ environment }}</span>
        <span class="status-version">v{{ appVersion }}</span>
      </div>
    </footer>

    <div v-if="notice" class="toast">
      <span>{{ notice }}</span>
      <button title="关闭" @click="notice = ''">×</button>
    </div>

    <div
      v-if="contextMenu"
      class="context-menu-backdrop"
      @click="closeContextMenu"
      @contextmenu.prevent="closeContextMenu"
    ></div>
    <div
      v-if="contextMenu"
      class="context-menu"
      :style="{ left: `${contextMenu.left}px`, top: `${contextMenu.top}px` }"
      @click.stop
    >
      <template v-for="item in contextMenuItems" :key="item.id">
        <div v-if="item.id.startsWith('separator')" class="context-menu-separator"></div>
        <button
          v-else
          class="context-menu-item"
          :class="{ danger: item.id === 'delete' }"
          :disabled="contextItemDisabled(item.id)"
          @click="void handleContextMenuItem(item.id)"
        >
          {{ item.label }}
        </button>
      </template>
    </div>

    <div v-if="createDialog" class="modal-backdrop" @click.self="createDialog = null">
      <form class="modal-card" @submit.prevent="submitCreateDialog">
        <div class="modal-header">
          <span>{{ createDialog.kind === "request" ? "新建请求" : "新建文件夹" }}</span>
          <button type="button" class="modal-close" title="关闭" @click="createDialog = null">×</button>
        </div>
        <label class="modal-field">
          <span>名称</span>
          <input v-model="createDialog.name" autofocus spellcheck="false" />
        </label>
        <template v-if="createDialog.kind === 'request'">
          <label class="modal-field">
            <span>文件名</span>
            <input v-model="createDialog.filename" spellcheck="false" />
          </label>
          <label class="modal-field">
            <span>方法</span>
            <select v-model="createDialog.method">
              <option v-for="method in METHODS" :key="method" :value="method">{{ method }}</option>
            </select>
          </label>
          <label class="modal-field">
            <span>URL</span>
            <input v-model="createDialog.url" spellcheck="false" />
          </label>
          <label class="modal-field">
            <span>cURL（可选）</span>
            <textarea
              v-model="createDialog.curlSource"
              class="code curl-create-editor"
              spellcheck="false"
              placeholder="粘贴 cURL 后创建"
            ></textarea>
          </label>
        </template>
        <div class="modal-hint">位置：{{ createDialog.parentPath || "集合根目录" }}</div>
        <div class="modal-actions">
          <button type="button" class="ghost-button" @click="createDialog = null">取消</button>
          <button type="submit" class="send-button" :disabled="createDialogSaving">
            {{ createDialogSaving ? "创建中…" : "创建" }}
          </button>
        </div>
      </form>
    </div>

    <div v-if="curlImportDialog" class="modal-backdrop" @click.self="curlImportDialog = null">
      <form class="modal-card curl-import-card" @submit.prevent="submitCurlImport">
        <div class="modal-header">
          <div>
            <span>从 cURL 创建请求</span>
            <div class="modal-subtitle">解析结果确认后写入当前文件夹</div>
          </div>
          <button type="button" class="modal-close" title="关闭" @click="curlImportDialog = null">×</button>
        </div>
        <label class="modal-field">
          <span>名称</span>
          <input v-model="curlImportDialog.name" autofocus spellcheck="false" />
        </label>
        <div class="curl-import-summary">
          <div class="curl-import-method" :style="{ color: methodColor(curlImportDialog.request.method) }">
            {{ curlImportDialog.request.method }}
          </div>
          <code class="curl-import-url">{{ curlImportDialog.request.url }}</code>
        </div>
        <div class="curl-import-meta">
          <span>{{ curlImportDialog.request.headers.length }} 个请求头</span>
          <span>{{ curlBodyText(curlImportDialog.request.body).trim() ? "包含请求体" : "无请求体" }}</span>
          <span>位置：{{ curlImportDialog.parentPath || "集合根目录" }}</span>
        </div>
        <div v-if="curlImportDialog.warnings.length" class="curl-import-warnings">
          <div class="panel-heading">已忽略的选项</div>
          <div v-for="warning in curlImportDialog.warnings" :key="warning" class="curl-import-warning">
            {{ warning }}
          </div>
        </div>
        <div v-if="curlBodyText(curlImportDialog.request.body).trim()" class="curl-import-body">
          <div class="panel-heading">请求体预览</div>
          <pre>{{ curlBodyText(curlImportDialog.request.body) }}</pre>
        </div>
        <div class="modal-actions">
          <button type="button" class="ghost-button" @click="curlImportDialog = null">取消</button>
          <button type="submit" class="send-button" :disabled="curlImportSaving">
            {{ curlImportSaving ? "创建中…" : "创建请求" }}
          </button>
        </div>
      </form>
    </div>

    <div v-if="newCollectionDialog" class="modal-backdrop" @click.self="newCollectionDialog = null">
      <form class="modal-card create-card" @submit.prevent="createCollection">
        <div class="modal-header">
          <span>新建集合</span>
          <button type="button" class="modal-close" title="关闭" @click="newCollectionDialog = null">×</button>
        </div>
        <label class="form-row">
          <span>集合名称</span>
          <input v-model="newCollectionDialog.name" autofocus spellcheck="false" />
        </label>
        <label class="form-row">
          <span>文件夹名称</span>
          <input
            v-model="newCollectionDialog.folderName"
            :placeholder="newCollectionDialog.name.trim() || 'New Collection'"
            spellcheck="false"
          />
        </label>
        <label class="form-row">
          <span>上级目录</span>
          <div class="new-collection-location">
            <code class="new-collection-path">{{ newCollectionDialog.parentPath }}</code>
          </div>
        </label>
        <div class="modal-hint new-collection-hint">
          目标：{{ newCollectionTargetPath(newCollectionDialog) }}。已存在的空文件夹会被复用；非空目录会创建带序号的新文件夹。
        </div>
        <div class="modal-actions">
          <button type="button" class="ghost-button" @click="newCollectionDialog = null">取消</button>
          <button type="submit" class="send-button" :disabled="newCollectionSaving">
            {{ newCollectionSaving ? "创建中…" : "创建集合" }}
          </button>
        </div>
      </form>
    </div>

    <div v-if="postmanImportDialog" class="modal-backdrop" @click.self="postmanImportDialog = null">
      <form class="modal-card create-card" @submit.prevent="submitPostmanImport">
        <div class="modal-header">
          <div>
            <span>{{ postmanImportDialog.format === "postman-native-git-v3" ? "导入 Postman Git v3" : "导入 Postman Collection" }}</span>
            <div class="modal-subtitle">转换为新的 OpenCollection 目录</div>
          </div>
          <button type="button" class="modal-close" title="关闭" @click="postmanImportDialog = null">×</button>
        </div>
        <div
          v-if="postmanImportDialog.sourceChoices && postmanImportDialog.sourceChoices.length > 1"
          class="form-row postman-source-choices"
        >
          <span>来源集合（可多选）</span>
          <label v-for="choice in postmanImportDialog.sourceChoices" :key="choice.path" class="postman-source-choice">
            <input
              type="checkbox"
              :checked="postmanImportDialog.selectedSourcePaths?.includes(choice.path)"
              @change="togglePostmanNativeChoice(choice.path)"
            />
            <span>{{ choice.name }}</span>
            <small v-if="choice.manifestBased === false">降级扫描</small>
          </label>
        </div>
        <label v-if="postmanImportDialog.sourcePath" class="form-row">
          <span>来源目录</span>
          <code class="new-collection-path">{{ postmanImportDialog.sourcePath }}</code>
        </label>
        <label v-if="!postmanImportDialog.sourceChoices || postmanImportDialog.sourceChoices.length <= 1" class="form-row">
          <span>集合名称</span>
          <input v-model="postmanImportDialog.name" autofocus spellcheck="false" />
        </label>
        <label class="form-row">
          <span>{{ postmanImportDialog.targetMode === "new" ? "新 Workspace" : "目标 Workspace" }}</span>
          <code class="new-collection-path">{{ postmanImportTargetPath(postmanImportDialog) }}</code>
        </label>
        <div v-if="postmanImportDialog.warnings.length" class="curl-import-warnings">
          <div class="panel-heading">转换提示</div>
          <div v-for="warning in postmanImportDialog.warnings" :key="warning" class="curl-import-warning">
            {{ warning }}
          </div>
        </div>
        <div class="modal-actions">
          <button type="button" class="ghost-button" @click="postmanImportDialog = null">取消</button>
          <button type="submit" class="send-button" :disabled="postmanImportSaving">
            {{ postmanImportSaving ? "导入中…" : "导入集合" }}
          </button>
        </div>
      </form>
    </div>

    <div v-if="runnerDialog" class="modal-backdrop" @click.self="runnerDialog = null">
      <form class="modal-card runner-card" @submit.prevent="submitRunner">
        <div class="modal-header">
          <div>
            <span>运行 {{ runnerDialog.row.name }}</span>
            <div class="modal-subtitle">提交集合或文件夹中的请求</div>
          </div>
          <button type="button" class="modal-close" title="关闭" @click="runnerDialog = null">×</button>
        </div>
        <div class="runner-summary">
          {{ requestIdsUnderRow(runnerDialog.row, runnerDialog.recursive).length }} 个请求待运行
        </div>
        <label class="runner-option">
          <input v-model="runnerDialog.recursive" type="checkbox" />
          <span>递归运行子文件夹</span>
        </label>
        <label class="form-row">
          <span>请求间隔（毫秒）</span>
          <input v-model.number="runnerDialog.delayMs" type="number" min="0" step="100" />
        </label>
        <div class="modal-hint">当前环境：{{ environment || "无环境" }}</div>
        <div class="modal-actions">
          <button type="button" class="ghost-button" @click="runnerDialog = null">取消</button>
          <button type="submit" class="send-button" :disabled="runnerSaving">运行</button>
        </div>
      </form>
    </div>

    <div v-if="codeDialog" class="modal-backdrop" @click.self="codeDialog = null">
      <div class="modal-card code-dialog-card">
        <div class="modal-header">
          <div>
            <span>生成代码</span>
            <div class="modal-subtitle">{{ codeDialog.title }}</div>
          </div>
          <button type="button" class="modal-close" title="关闭" @click="codeDialog = null">×</button>
        </div>
        <div class="code-dialog-toolbar">
          <select v-model="codeDialog.format" class="compact-select">
            <option value="curl">cURL</option>
            <option value="http">Raw HTTP</option>
          </select>
          <button class="ghost-button" @click="copyCodeDialog">复制</button>
        </div>
        <textarea
          class="code code-preview"
          readonly
          spellcheck="false"
          :value="codeDialog.format === 'curl' ? codeDialog.curl : codeDialog.http"
        ></textarea>
      </div>
    </div>

    <div v-if="environmentEditor" class="modal-backdrop" @click.self="environmentEditor = null">
      <div class="modal-card environment-editor-card">
        <form @submit.prevent="saveEnvironmentEditor">
          <div class="modal-header">
            <span>{{ environmentEditor.mode === "new" ? "新建环境" : "编辑环境" }}</span>
            <button type="button" class="modal-close" title="关闭" @click="environmentEditor = null">×</button>
          </div>
          <div class="environment-editor-body">
            <label class="form-row">
              <span>名称</span>
              <input v-model="environmentEditor.name" autofocus spellcheck="false" />
            </label>
            <ConfigEditor
              section="variables"
              :variables="environmentEditor.variables"
            />
          </div>
          <div class="modal-actions">
            <button type="button" class="ghost-button" @click="environmentEditor = null">取消</button>
            <button type="submit" class="send-button" :disabled="environmentSaving">
              {{ environmentSaving ? "保存中…" : "保存环境" }}
            </button>
          </div>
        </form>
      </div>
    </div>

    <div v-if="workspaceManagerOpen" class="modal-backdrop" @click.self="workspaceManagerOpen = false">
      <div class="modal-card workspace-manager-card">
        <div class="modal-header">
          <div>
            <span>管理 Workspaces</span>
            <div class="modal-subtitle">移除最近记录不会删除磁盘文件</div>
          </div>
          <button class="modal-close" title="关闭" @click="workspaceManagerOpen = false">×</button>
        </div>
        <div v-if="recentWorkspaces.length" class="workspace-manager-list">
          <div v-for="entry in recentWorkspaces" :key="entry.path" class="workspace-manager-row">
            <div class="workspace-manager-info">
              <strong>{{ entry.name || workspaceDisplayName(entry.path) }}</strong>
              <code>{{ entry.path }}</code>
              <span :class="entry.exists ? 'workspace-exists' : 'workspace-missing'">
                {{ entry.exists ? "可用" : "路径不存在" }}
              </span>
            </div>
            <div class="workspace-manager-actions">
              <button v-if="entry.exists" class="ghost-button" @click="openRecentWorkspace(entry)">打开</button>
              <button class="ghost-button danger-text" @click="removeRecentWorkspaceEntry(entry)">移除最近</button>
            </div>
          </div>
        </div>
        <div v-else class="panel-hint">还没有最近 Workspace。</div>
        <div class="modal-actions">
          <button class="ghost-button" @click="workspaceManagerOpen = false">关闭</button>
        </div>
      </div>
    </div>

    <div v-if="infoDialog" class="modal-backdrop" @click.self="infoDialog = null">
      <div class="modal-card info-card">
        <div class="modal-header">
          <span>{{ infoDialog.title }}</span>
          <button class="modal-close" title="关闭" @click="infoDialog = null">×</button>
        </div>
        <div v-for="row in infoDialog.rows" :key="row.label" class="info-row">
          <span class="info-label">{{ row.label }}</span>
          <code>{{ row.value }}</code>
        </div>
      </div>
    </div>
  </div>
</template>

<style>
:root {
  color-scheme: light;
  --font-sans: -apple-system, BlinkMacSystemFont, "Segoe UI", "Inter", sans-serif;
  --font-mono: "SFMono-Regular", "Cascadia Code", Consolas, "Liberation Mono", monospace;
  --bg: #ffffff;
  --bg-mantle: #f8f8f8;
  --bg-crust: #f6f6f6;
  --bg-surface0: #f1f1f1;
  --bg-surface1: #eaeaea;
  --bg-surface2: #e5e5e5;
  --text: #343434;
  --text-2: #666666;
  --text-1: #838383;
  --text-0: #9b9b9b;
  --border-2: #cccccc;
  --border-1: #e5e5e5;
  --border-0: #efefef;
  --primary: #d37f17;
  --primary-text: #c07a26;
  --primary-strong: #d5882a;
  --danger: #ce4f3b;
  --success: #2e8a54;
  --info: #346ab2;
  --warning: #c67a10;
  --sidebar-width: 268px;
  font-family: var(--font-sans);
  font-size: 13px;
  line-height: 1.4;
  color: var(--text);
  background: var(--bg);
  font-synthesis: none;
  text-rendering: optimizeLegibility;
}

* {
  box-sizing: border-box;
}

html,
body,
#app {
  height: 100%;
  margin: 0;
}

body {
  overflow: hidden;
}

button,
input,
select,
textarea {
  font: inherit;
  color: inherit;
}

button {
  cursor: pointer;
}

button:disabled {
  cursor: default;
  opacity: 0.5;
}

input,
select,
textarea {
  outline: none;
}

input[type="checkbox"] {
  width: 14px;
  height: 14px;
  accent-color: var(--primary);
}

::selection {
  background: rgba(211, 127, 23, 0.2);
}

svg {
  display: block;
}

.icon-button svg,
.workspace-switcher svg,
.tree-chevron svg,
.tree-icon,
.env-pill svg,
.sidebar-section svg,
.collection-button svg,
.alert-icon,
.diagnostics-bar svg {
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.app {
  height: 100%;
  display: flex;
  flex-direction: column;
  background: var(--bg);
}

.titlebar {
  position: relative;
  flex: none;
  height: 44px;
  display: flex;
  align-items: center;
  padding: 0 12px 0 88px;
  border-bottom: 1px solid var(--border-1);
  background: var(--bg);
  user-select: none;
}

.titlebar-drag {
  position: absolute;
  inset: 0;
}

.titlebar > :not(.titlebar-drag) {
  z-index: 1;
}

.titlebar-left {
  position: relative;
  width: 220px;
  display: flex;
  align-items: center;
  min-width: 0;
  pointer-events: none;
}

.titlebar-center {
  position: absolute;
  left: 50%;
  transform: translateX(-50%);
  display: flex;
  align-items: center;
  gap: 6px;
  font-weight: 600;
  font-size: 12px;
  color: var(--text-2);
  pointer-events: none;
}

.brand-mark {
  width: 15px;
  height: 15px;
  color: var(--primary);
}

.brand-mark path {
  fill: currentColor;
  stroke: none;
}

.titlebar-actions {
  position: relative;
  margin-left: auto;
  display: flex;
  align-items: center;
  gap: 2px;
  pointer-events: none;
}

.titlebar-left button,
.titlebar-actions button {
  pointer-events: auto;
}

.workspace-switcher {
  display: flex;
  align-items: center;
  gap: 6px;
  max-width: 210px;
  border: none;
  background: none;
  padding: 5px 8px;
  border-radius: 5px;
  font-size: 12px;
  font-weight: 500;
  color: var(--text);
}

.workspace-switcher-wrap {
  position: relative;
  pointer-events: auto;
}

.workspace-dropdown {
  top: 38px;
  width: 340px;
  max-width: min(420px, calc(100vw - 24px));
}

.workspace-menu-current {
  display: grid;
  gap: 2px;
  margin: 3px 4px 7px;
  padding: 8px 9px;
  border-radius: 6px;
  background: var(--bg-mantle);
}

.workspace-menu-current code,
.workspace-recent-path,
.workspace-manager-info code {
  overflow: hidden;
  color: var(--text-1);
  font-family: var(--font-mono);
  font-size: 10px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.dropdown-heading {
  padding: 6px 9px 4px;
  color: var(--text-1);
  font-size: 11px;
  font-weight: 600;
}

.workspace-recent-item {
  position: relative;
  display: grid;
  width: 100%;
  gap: 2px;
  padding: 7px 9px;
  border: none;
  border-radius: 5px;
  background: none;
  color: var(--text);
  text-align: left;
}

.workspace-recent-item:hover,
.workspace-recent-item.active {
  background: var(--bg-surface0);
}

.workspace-recent-item.missing {
  color: var(--text-1);
}

.workspace-recent-name {
  overflow: hidden;
  font-size: 12px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.workspace-recent-missing,
.workspace-missing {
  color: var(--danger);
  font-size: 10px;
}

.workspace-switcher:hover {
  background: var(--bg-surface0);
}

.workspace-switcher svg {
  width: 12px;
  height: 12px;
  color: var(--text-1);
  flex: none;
}

.workspace-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.icon-button {
  width: 28px;
  height: 28px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  padding: 0;
  border: none;
  border-radius: 5px;
  background: none;
  color: var(--text-1);
}

.icon-button:hover:not(:disabled) {
  background: var(--bg-surface0);
  color: var(--text);
}

.icon-button svg {
  width: 16px;
  height: 16px;
}

.icon-button.small {
  width: 24px;
  height: 24px;
}

.icon-button.small svg {
  width: 14px;
  height: 14px;
}

.save-icon {
  position: relative;
}

.save-icon.dirty {
  color: var(--primary-text);
}

.save-icon .save-dot {
  position: absolute;
  top: 4px;
  right: 4px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--primary);
}

.icon-button.framed {
  width: 30px;
  height: 30px;
  border: 1px solid var(--border-1);
  background: #fff;
}

.app-body {
  flex: 1;
  min-height: 0;
  display: flex;
}

.app-body.sidebar-hidden .sidebar {
  display: none;
}

.sidebar {
  width: var(--sidebar-width);
  flex: none;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: var(--bg-mantle);
  border-right: 1px solid var(--border-1);
}

.sidebar-header {
  flex: none;
  height: 40px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 8px 0 14px;
}

.sidebar-title {
  font-size: 12px;
  font-weight: 600;
  color: var(--text);
  letter-spacing: 0.01em;
}

.sidebar-header-actions {
  display: flex;
  align-items: center;
}

.sidebar-add {
  position: relative;
  display: flex;
  align-items: center;
}

.dropdown.add-dropdown {
  top: 28px;
  right: 0;
  left: auto;
  min-width: 210px;
}

.sidebar-search {
  flex: none;
  display: flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  margin: 0 10px 6px;
  padding: 0 8px;
  border: 1px solid var(--border-1);
  border-radius: 5px;
  background: #fff;
}

.sidebar-search:focus-within {
  border-color: var(--border-2);
}

.sidebar-search svg {
  width: 13px;
  height: 13px;
  color: var(--text-0);
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
  flex: none;
}

.sidebar-search input {
  flex: 1;
  min-width: 0;
  height: 100%;
  border: none;
  background: none;
  font-size: 12px;
}

.search-clear {
  flex: none;
  border: none;
  background: none;
  padding: 0 2px;
  color: var(--text-1);
  font-size: 14px;
  line-height: 1;
}

.tree {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 0 0 8px;
}

.tree-row {
  display: flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding-right: 10px;
  cursor: pointer;
  font-size: 12.5px;
  color: var(--text);
}

.tree-row:hover {
  background: var(--bg-surface0);
}

.tree-row.selected {
  background: var(--bg-surface1);
}

.tree-row.selected-folder {
  background: var(--bg-surface1);
}

.tree-row.collection {
  font-weight: 600;
}

.tree-row.unsupported {
  color: var(--text-1);
}

.tree-indent {
  flex: none;
}

.tree-chevron {
  width: 14px;
  height: 14px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 3px;
  color: var(--text-1);
}

.tree-chevron svg {
  width: 10px;
  height: 10px;
  transition: transform 0.12s ease;
}

.tree-chevron.collapsed svg {
  transform: rotate(-90deg);
}

.tree-chevron:hover {
  background: rgba(0, 0, 0, 0.05);
}

.tree-icon {
  width: 14px;
  height: 14px;
  flex: none;
  color: var(--text-1);
}

.tree-row.collection .tree-icon {
  color: var(--text-2);
}

.method-tag {
  width: 36px;
  flex: none;
  font-size: 9.5px;
  font-weight: 700;
  letter-spacing: 0.02em;
  text-align: left;
}

.tree-label {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tree-status {
  margin-left: auto;
  font-size: 10px;
  color: var(--danger);
  white-space: nowrap;
}

.sidebar-empty {
  padding: 18px 16px;
  color: var(--text-0);
  font-size: 12px;
  line-height: 1.6;
}

.sidebar-empty code {
  font-family: var(--font-mono);
  font-size: 11px;
}

.env-section {
  flex: none;
  border-top: 1px solid var(--border-1);
}

.env-header {
  width: 100%;
  height: 30px;
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 0 10px 0 8px;
  border: none;
  background: none;
  color: var(--text-1);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-align: left;
}

.env-header:hover {
  background: var(--bg-surface0);
}

.env-chevron {
  width: 12px;
  height: 12px;
  flex: none;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
  stroke-linejoin: round;
  transition: transform 0.12s ease;
}

.env-chevron.collapsed {
  transform: rotate(-90deg);
}

.env-list {
  max-height: 240px;
  overflow: auto;
  padding-bottom: 6px;
}

.env-row {
  width: 100%;
  height: 26px;
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 0 8px 0 26px;
  border: none;
  background: none;
  color: var(--text);
  font-size: 12.5px;
  text-align: left;
  cursor: pointer;
}

.env-actions {
  display: none;
  align-items: center;
  gap: 2px;
  flex: none;
}

.env-row:hover .env-actions {
  display: flex;
}

.env-action {
  width: 18px;
  height: 18px;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: none;
  border-radius: 4px;
  background: none;
  color: var(--text-1);
  font-size: 12px;
}

.env-action:hover {
  background: var(--bg-surface1);
  color: var(--text);
}

.env-add {
  width: calc(100% - 26px);
  margin: 2px 13px 4px 26px;
  padding: 4px 6px;
  border: 1px dashed var(--border-1);
  border-radius: 5px;
  background: none;
  color: var(--text-1);
  font-size: 11.5px;
  text-align: left;
}

.env-add:hover {
  border-color: var(--primary);
  color: var(--primary-text);
}

.env-row:hover {
  background: var(--bg-surface0);
}

.env-row.active {
  background: var(--bg-surface1);
}

.env-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.env-check {
  width: 14px;
  height: 14px;
  flex: none;
}

.env-check circle {
  fill: var(--text-1);
}

.env-check path {
  fill: none;
  stroke: #fff;
  stroke-width: 1.6;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.env-empty {
  padding: 4px 14px 6px 26px;
  font-size: 11.5px;
  color: var(--text-1);
}

.sidebar-footer {
  flex: none;
  padding: 5px 0;
  border-top: 1px solid var(--border-1);
}

.sidebar-section {
  width: 100%;
  height: 30px;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 14px;
  border: none;
  background: none;
  color: var(--text-2);
  font-size: 12px;
  text-align: left;
}

.sidebar-section:hover {
  background: var(--bg-surface0);
}

.sidebar-section svg {
  width: 14px;
  height: 14px;
  color: var(--text-1);
}

.section-plus {
  margin-left: auto;
  font-size: 14px;
  color: var(--text-1);
}

.content {
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: var(--bg);
}

.collection-header {
  position: relative;
  flex: none;
  height: 50px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 16px;
  border-bottom: 1px solid var(--border-0);
}

.collection-switcher {
  position: relative;
}

.collection-button {
  display: flex;
  align-items: center;
  gap: 7px;
  height: 32px;
  padding: 0 8px;
  border: none;
  border-radius: 5px;
  background: none;
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
}

.collection-button:hover:not(:disabled) {
  background: var(--bg-surface0);
}

.collection-button svg {
  width: 16px;
  height: 16px;
  color: var(--text-2);
}

.collection-button .chevron {
  width: 11px;
  height: 11px;
  color: var(--text-1);
}

.collection-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.running-pill {
  display: flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid #f3dcb8;
  border-radius: 999px;
  background: #fff6e8;
  color: var(--primary-text);
  font-size: 11px;
}

.spinner {
  width: 12px;
  height: 12px;
  flex: none;
  border: 1.5px solid currentColor;
  border-right-color: transparent;
  border-radius: 50%;
  animation: spin 0.8s linear infinite;
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}

.env-pill {
  display: flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 7px;
  border: 1px solid var(--border-1);
  border-radius: 5px;
  background: #fff;
  color: var(--text-2);
}

.env-pill:hover {
  border-color: var(--border-2);
}

.env-pill.disabled {
  opacity: 0.55;
}

.env-pill svg {
  width: 13px;
  height: 13px;
  color: var(--text-1);
  flex: none;
}

.env-pill select {
  height: 100%;
  max-width: 170px;
  padding: 0 2px;
  border: none;
  background: none;
  appearance: none;
  font-size: 12px;
  color: var(--text);
  cursor: pointer;
}

.env-pill .chevron {
  width: 10px;
  height: 10px;
  color: var(--text-1);
  pointer-events: none;
}

.menu-backdrop {
  position: fixed;
  inset: 0;
  z-index: 30;
}

.dropdown {
  position: absolute;
  top: 38px;
  left: 0;
  z-index: 31;
  min-width: 240px;
  max-width: 360px;
  padding: 5px;
  border: 1px solid var(--border-1);
  border-radius: 8px;
  background: #fff;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.12);
}

.dropdown-item {
  width: 100%;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 9px;
  border: none;
  border-radius: 5px;
  background: none;
  color: var(--text);
  font-size: 12px;
  text-align: left;
}

.dropdown-item:hover {
  background: var(--bg-surface0);
}

.dropdown-item:disabled {
  color: var(--text-1);
  opacity: 0.55;
  cursor: default;
}

.dropdown-item:disabled:hover {
  background: none;
}

.dropdown-item.active {
  color: var(--primary-text);
}

.dropdown-name {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.dropdown-check {
  color: var(--primary);
}

.dropdown-separator {
  height: 1px;
  margin: 5px 4px;
  background: var(--border-0);
}

.context-menu-backdrop {
  position: fixed;
  inset: 0;
  z-index: 45;
}

.context-menu {
  position: fixed;
  z-index: 46;
  width: 218px;
  padding: 5px;
  border: 1px solid var(--border-1);
  border-radius: 8px;
  background: #fff;
  box-shadow: 0 10px 28px rgba(0, 0, 0, 0.16);
}

.context-menu-item {
  width: 100%;
  display: block;
  padding: 7px 9px;
  border: none;
  border-radius: 5px;
  background: none;
  color: var(--text);
  font-size: 12px;
  text-align: left;
}

.context-menu-item:hover:not(:disabled) {
  background: var(--bg-surface0);
}

.context-menu-item.danger {
  color: var(--danger);
}

.context-menu-separator {
  height: 1px;
  margin: 5px 4px;
  background: var(--border-0);
}

.modal-backdrop {
  position: fixed;
  inset: 0;
  z-index: 50;
  display: grid;
  place-items: center;
  background: rgba(32, 32, 32, 0.16);
}

.modal-card {
  width: min(420px, calc(100vw - 32px));
  padding: 16px;
  border: 1px solid var(--border-1);
  border-radius: 10px;
  background: #fff;
  box-shadow: 0 18px 48px rgba(0, 0, 0, 0.2);
}

.curl-import-card {
  width: min(560px, calc(100vw - 32px));
}

.runner-card {
  width: min(460px, calc(100vw - 32px));
}

.runner-summary {
  margin: 8px 0 14px;
  padding: 10px 12px;
  border: 1px solid var(--border-1);
  border-radius: 7px;
  background: var(--bg-mantle);
  color: var(--text-2);
  font-size: 12px;
}

.runner-option {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--text-2);
  font-size: 12px;
}

.code-dialog-card {
  width: min(760px, calc(100vw - 32px));
}

.code-dialog-toolbar {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 10px;
}

.code-preview {
  width: 100%;
  min-height: 280px;
  resize: vertical;
  font-size: 11px;
}

.modal-subtitle {
  margin-top: 3px;
  color: var(--text-1);
  font-size: 11px;
  font-weight: 400;
}

.curl-import-summary {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-top: 16px;
  padding: 10px 12px;
  border: 1px solid var(--border-1);
  border-radius: 7px;
  background: var(--bg-mantle);
}

.curl-import-method {
  flex: none;
  font-weight: 700;
  letter-spacing: 0.04em;
}

.curl-import-url {
  min-width: 0;
  overflow: hidden;
  color: var(--text);
  font-size: 11px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.curl-import-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 12px;
  margin-top: 10px;
  color: var(--text-1);
  font-size: 11px;
}

.curl-import-warnings,
.curl-import-body {
  margin-top: 14px;
  padding: 10px 12px;
  border: 1px solid rgba(198, 122, 16, 0.25);
  border-radius: 7px;
  background: rgba(198, 122, 16, 0.06);
}

.curl-import-warning {
  margin-top: 5px;
  color: var(--warning);
  font-size: 11px;
}

.curl-import-body {
  border-color: var(--border-1);
  background: var(--bg-mantle);
}

.curl-import-body pre {
  max-height: 120px;
  margin: 8px 0 0;
  overflow: auto;
  color: var(--text-2);
  font-family: var(--font-mono);
  font-size: 11px;
  white-space: pre-wrap;
  word-break: break-word;
}

.modal-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 14px;
  font-weight: 600;
}

.modal-close {
  width: 24px;
  height: 24px;
  padding: 0;
  border: none;
  border-radius: 4px;
  background: none;
  color: var(--text-1);
  font-size: 17px;
}

.modal-close:hover {
  background: var(--bg-surface0);
  color: var(--text);
}

.modal-field {
  display: grid;
  gap: 5px;
  margin-top: 11px;
  color: var(--text-2);
  font-size: 11px;
}

.modal-field input,
.modal-field select {
  width: 100%;
  height: 32px;
  padding: 0 8px;
  border: 1px solid var(--border-1);
  border-radius: 5px;
  background: #fff;
}

.modal-field input:focus,
.modal-field select:focus {
  border-color: var(--border-2);
  box-shadow: 0 0 0 2px rgba(211, 127, 23, 0.08);
}

.modal-hint {
  margin-top: 12px;
  color: var(--text-1);
  font-size: 11px;
  overflow-wrap: anywhere;
}

.modal-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 18px;
}

.info-card {
  width: min(560px, calc(100vw - 32px));
}

.workspace-manager-card {
  width: min(760px, calc(100vw - 32px));
  max-height: min(720px, calc(100vh - 48px));
  overflow: auto;
}

.workspace-manager-list {
  display: grid;
  gap: 8px;
  margin-top: 14px;
}

.workspace-manager-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  padding: 10px 12px;
  border: 1px solid var(--border-1);
  border-radius: 7px;
}

.workspace-manager-info {
  min-width: 0;
  display: grid;
  gap: 3px;
}

.workspace-exists {
  color: var(--success);
  font-size: 10px;
}

.workspace-manager-actions {
  display: flex;
  flex: none;
  gap: 6px;
}

.danger-text {
  color: var(--danger);
}

.environment-editor-card {
  width: min(760px, calc(100vw - 32px));
  max-height: min(760px, calc(100vh - 48px));
  overflow: auto;
}

.create-card {
  width: min(520px, calc(100vw - 32px));
}

.create-card .form-row {
  display: grid;
  grid-template-columns: 90px minmax(0, 1fr);
  align-items: center;
  gap: 12px;
  margin: 12px 16px;
  color: var(--text-1);
  font-size: 12px;
}

.create-card .form-row input,
.create-card .form-row select {
  height: 32px;
  padding: 0 9px;
  border: 1px solid var(--border-0);
  border-radius: 5px;
  background: var(--bg-surface0);
  color: var(--text);
  font-size: 12px;
}

.new-collection-location {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.new-collection-hint {
  margin: 0 16px 12px;
}

.new-collection-location .new-collection-path {
  flex: 1;
}

.new-collection-path {
  overflow: hidden;
  color: var(--text-2);
  font-size: 11px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.environment-editor-body {
  padding: 4px 0;
}

.environment-editor-body .form-row {
  display: grid;
  grid-template-columns: 120px minmax(0, 1fr);
  align-items: center;
  gap: 12px;
  margin: 8px 16px 14px;
  color: var(--text-1);
  font-size: 12px;
}

.environment-editor-body .form-row input {
  height: 30px;
  padding: 0 9px;
  border: 1px solid var(--border-0);
  border-radius: 5px;
  background: var(--bg-surface0);
  color: var(--text);
  font-size: 12px;
}

.environment-editor-card .modal-actions {
  padding: 0 16px 14px;
}

.info-row {
  display: flex;
  gap: 16px;
  padding: 8px 0;
  border-top: 1px solid var(--border-0);
  font-size: 12px;
}

.info-label {
  width: 64px;
  flex: none;
  color: var(--text-1);
}

.info-row code {
  min-width: 0;
  overflow-wrap: anywhere;
  font-family: var(--font-mono);
  font-size: 11px;
}

.request-tabbar {
  flex: none;
  height: 38px;
  display: flex;
  align-items: flex-end;
  gap: 6px;
  padding: 0 12px;
  border-bottom: 1px solid var(--border-1);
  overflow-x: auto;
  scrollbar-width: none;
}

.request-tabbar::-webkit-scrollbar {
  display: none;
}

.request-tab {
  height: 32px;
  max-width: 240px;
  flex: 0 0 auto;
  display: flex;
  align-items: center;
  gap: 7px;
  margin-bottom: -1px;
  padding: 0 6px 0 10px;
  border: 1px solid transparent;
  border-bottom-color: transparent;
  border-radius: 6px 6px 0 0;
  background: none;
  font-size: 12px;
  color: var(--text-2);
  cursor: pointer;
  user-select: none;
}

.request-tab:hover {
  background: var(--bg-mantle);
  color: var(--text);
}

.request-tab.active {
  border-color: var(--border-1);
  border-bottom-color: #fff;
  background: #fff;
  color: var(--text);
}

.tab-method {
  flex: none;
  font-size: 10px;
  font-weight: 700;
}

.tab-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tab-spinner {
  width: 10px;
  height: 10px;
  border-width: 1.2px;
  color: var(--primary);
}

.tab-dirty {
  width: 6px;
  height: 6px;
  flex: none;
  border-radius: 50%;
  background: var(--primary);
}

.tab-close {
  width: 18px;
  height: 18px;
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: none;
  border-radius: 4px;
  background: none;
  color: var(--text-1);
  font-size: 14px;
  line-height: 1;
}

.tab-close:hover:not(:disabled) {
  background: var(--bg-surface1);
  color: var(--text);
}

.tab-add {
  margin-bottom: 4px;
  font-size: 16px;
}

.collection-tab-icon {
  width: 14px;
  height: 14px;
  flex: none;
  color: var(--text-2);
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.collection-view {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: #fff;
}

.collection-toolbar {
  flex: none;
  height: 40px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 0 16px;
  border-bottom: 1px solid var(--border-0);
}

.collection-tabs {
  height: 100%;
  display: flex;
  align-items: stretch;
}

.collection-tabs button {
  display: flex;
  align-items: center;
  padding: 0 10px;
  border: none;
  border-bottom: 2px solid transparent;
  background: none;
  color: var(--text-1);
  font-size: 12px;
  white-space: nowrap;
}

.collection-tabs button:hover {
  color: var(--text);
}

.collection-tabs button.active {
  border-bottom-color: var(--primary);
  color: var(--text);
  font-weight: 600;
}

.collection-save {
  min-width: 80px;
  height: 30px;
}

.collection-editor {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding-bottom: 18px;
}

.collection-script-editor {
  min-height: 230px;
}

.compact-hint {
  padding-top: 4px;
  padding-bottom: 4px;
  color: var(--text-0);
  font-size: 11px;
}

.collection-overview {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 16px;
}

.overview-row {
  display: flex;
  gap: 12px;
  padding: 8px 0;
  border-bottom: 1px solid var(--border-0);
  font-size: 12px;
}

.overview-label {
  width: 120px;
  flex: none;
  color: var(--text-1);
}

.overview-row code {
  font-family: var(--font-mono);
  font-size: 11.5px;
  word-break: break-all;
}

.collection-diagnostics {
  margin-top: 18px;
}

.collection-diagnostics .diagnostic {
  margin: 0;
}

.collection-alert {
  margin: 12px 16px 0;
}

.urlbar {
  flex: none;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 16px;
}

.url-shell {
  flex: 1;
  min-width: 0;
  height: 34px;
  display: flex;
  align-items: center;
  padding: 0 4px 0 2px;
  border: 1px solid var(--border-1);
  border-radius: 6px;
  background: #fff;
}

.url-shell:focus-within {
  border-color: var(--border-2);
  box-shadow: 0 0 0 2px rgba(211, 127, 23, 0.08);
}

.method-select {
  width: 70px;
  height: 32px;
  flex: none;
  padding: 0 2px 0 8px;
  border: none;
  background: none;
  appearance: none;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.02em;
  cursor: pointer;
}

.url-divider {
  width: 1px;
  height: 18px;
  flex: none;
  background: var(--border-1);
}

.url-input {
  flex: 1;
  min-width: 0;
  height: 32px;
  padding: 0 10px;
  border: none;
  background: none;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text);
}

.url-input::placeholder {
  color: var(--text-0);
}

.variable-tip {
  position: fixed;
  z-index: 40;
  width: max-content;
  max-width: min(440px, calc(100vw - 16px));
  min-width: 220px;
  padding: 10px 12px 11px;
  border: 1px solid var(--border-1);
  border-radius: 8px;
  background: #fff;
  box-shadow: 0 10px 28px rgba(0, 0, 0, 0.16);
}

.variable-tip-head {
  display: flex;
  align-items: center;
  gap: 12px;
}

.variable-tip-name {
  flex: 1;
  min-width: 0;
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: 600;
  color: var(--info);
  overflow-wrap: anywhere;
}

.variable-tip-source {
  flex: none;
  padding: 2px 7px;
  border-radius: 4px;
  font-size: 10px;
  font-weight: 600;
}

.variable-tip-source.source-environment {
  background: #fdf3e4;
  color: var(--primary-text);
}

.variable-tip-source.source-request {
  background: #eaf1fb;
  color: var(--info);
}

.variable-tip-source.source-collection {
  background: var(--bg-surface0);
  color: var(--text-2);
}

.variable-tip-value {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 8px;
  padding: 6px 8px;
  border: 1px solid var(--border-1);
  border-radius: 6px;
  background: var(--bg-mantle);
}

.variable-tip-value code {
  flex: 1;
  min-width: 0;
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-2);
  overflow-wrap: anywhere;
}

.variable-tip-copy {
  flex: none;
  width: 22px;
  height: 22px;
  display: grid;
  place-items: center;
  padding: 0;
  border: none;
  border-radius: 4px;
  background: none;
  color: var(--text-1);
}

.variable-tip-copy:hover {
  background: var(--bg-surface0);
  color: var(--text);
}

.variable-tip-copy svg {
  width: 13px;
  height: 13px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.3;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.variable-tip-note {
  margin-top: 7px;
  color: var(--text-1);
  font-size: 11px;
  line-height: 1.4;
}

.send-button {
  flex: none;
  min-width: 82px;
  height: 34px;
  padding: 0 18px;
  border: 1px solid var(--primary);
  border-radius: 6px;
  background: var(--primary);
  color: #fff;
  font-size: 12px;
  font-weight: 600;
}

.send-button:hover:not(:disabled) {
  border-color: var(--primary-strong);
  background: var(--primary-strong);
}

.send-button.cancel {
  border-color: var(--border-2);
  background: #fff;
  color: var(--danger);
}

.send-button.cancel:hover {
  border-color: var(--danger);
  background: #fff;
}

.subtabs {
  flex: none;
  display: flex;
  align-items: stretch;
  height: 38px;
  padding: 0 12px;
  border-bottom: 1px solid var(--border-1);
  overflow-x: auto;
  scrollbar-width: none;
}

.subtabs::-webkit-scrollbar {
  display: none;
}

.subtab {
  position: relative;
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 0 10px;
  border: none;
  border-bottom: 2px solid transparent;
  background: none;
  color: var(--text-1);
  font-size: 12px;
  white-space: nowrap;
}

.subtab:hover {
  color: var(--text);
}

.subtab.active {
  border-bottom-color: var(--primary);
  color: var(--text);
  font-weight: 600;
}

.tab-count {
  font-size: 10px;
  font-weight: 500;
  color: var(--text-0);
}

.subtab.active .tab-count {
  color: var(--primary-text);
}

.diagnostics-bar {
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 16px;
  border-bottom: 1px solid #f3ddb9;
  background: #fff8ec;
  color: #8a5a12;
  font-size: 11.5px;
}

.diagnostics-bar svg {
  width: 14px;
  height: 14px;
  flex: none;
}

.diagnostics-bar .link-button {
  margin-left: auto;
}

.request-editor {
  flex: 1 1 55%;
  min-height: 180px;
  overflow: auto;
  background: #fff;
}

.panel {
  min-height: 100%;
  display: flex;
  flex-direction: column;
}

.panel-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 12px 16px 8px;
}

.panel-heading {
  font-size: 12px;
  font-weight: 600;
  color: var(--text-2);
}

.panel-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}

.panel-hint {
  padding: 8px 16px 14px;
  color: var(--text-1);
  font-size: 12px;
  line-height: 1.6;
}

.panel-empty {
  padding: 28px 16px;
  color: var(--text-1);
  font-size: 12.5px;
}

.ghost-button,
.link-button {
  border: none;
  background: none;
  border-radius: 4px;
  color: var(--text-2);
  font-size: 11.5px;
  padding: 4px 7px;
}

.ghost-button {
  border: 1px solid var(--border-1);
  background: #fff;
}

.ghost-button:hover:not(:disabled) {
  border-color: var(--border-2);
  color: var(--text);
}

.link-button {
  padding: 2px 4px;
  color: var(--primary-text);
}

.link-button:hover {
  text-decoration: underline;
}

.primary-ghost {
  border-color: #edc797;
  color: var(--primary-text);
}

.compact-select {
  height: 26px;
  padding: 0 6px;
  border: 1px solid var(--border-1);
  border-radius: 4px;
  background: #fff;
  color: var(--text-2);
  font-size: 11.5px;
}

.kv-table {
  width: 100%;
  border-collapse: collapse;
  table-layout: fixed;
  font-size: 12px;
}

.kv-table th {
  padding: 7px 12px;
  border-top: 1px solid var(--border-0);
  border-bottom: 1px solid var(--border-0);
  background: var(--bg-crust);
  color: var(--text-1);
  font-size: 11px;
  font-weight: 500;
  text-align: left;
}

.kv-table td {
  padding: 0;
  border-bottom: 1px solid var(--border-0);
  vertical-align: middle;
}

.kv-table tbody tr:hover {
  background: #fcfcfc;
}

.kv-table td input:not([type="checkbox"]) {
  width: 100%;
  height: 32px;
  padding: 0 12px;
  border: none;
  background: transparent;
  font-family: var(--font-mono);
  font-size: 12px;
}

.kv-table td input:not([type="checkbox"]):focus {
  background: #fff;
  box-shadow: inset 0 0 0 1px var(--primary);
}

.kv-table td input::placeholder {
  color: var(--text-0);
  font-family: var(--font-sans);
}

.col-name {
  width: 30%;
}

.col-enabled {
  width: 76px;
}

.col-actions {
  width: 40px;
}

.cell-center {
  text-align: center;
}

.cell-actions {
  text-align: center;
}

.cell-text {
  padding: 8px 12px !important;
  color: var(--text-2);
}

.row-action {
  width: 22px;
  height: 22px;
  border: none;
  border-radius: 4px;
  background: none;
  color: var(--text-0);
  font-size: 14px;
}

.row-action:hover {
  background: var(--bg-surface1);
  color: var(--danger);
}

.kv-table tr.empty-row td {
  padding: 12px;
  color: var(--text-1);
  font-size: 12px;
}

.path-header {
  padding-top: 18px;
}

.code {
  width: calc(100% - 32px);
  margin: 0 16px;
  padding: 10px 12px;
  border: 1px solid var(--border-1);
  border-radius: 6px;
  background: #fff;
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.55;
  resize: vertical;
}

.bulk-editor {
  min-height: 180px;
}

.body-editor {
  flex: 1;
  min-height: 240px;
}

.script-editor {
  min-height: 150px;
}

.script-editor.readonly {
  background: var(--bg-crust);
  color: var(--text-2);
}

.inherited-badge {
  display: inline-block;
  margin-left: 4px;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--bg-surface1);
  color: var(--text-1);
  font-size: 9.5px;
  font-weight: 500;
  vertical-align: 1px;
}

.inherited-headers {
  margin-top: 16px;
  border-top: 1px solid var(--border-0);
  padding-top: 10px;
}

.inherited-table {
  margin: 0 16px 8px;
  opacity: 0.82;
}

.inherited-table td {
  font-size: 11.5px;
}

.yaml-editor {
  min-height: 360px;
}

.code-block {
  max-height: 360px;
  margin: 0 16px 14px;
  padding: 12px;
  overflow: auto;
  border: 1px solid var(--border-0);
  border-radius: 6px;
  background: var(--bg-crust);
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.55;
  white-space: pre-wrap;
  word-break: break-word;
}

.mono {
  font-family: var(--font-mono);
}

.file-path {
  margin: 0 16px;
  padding: 10px 12px;
  border: 1px solid var(--border-0);
  border-radius: 6px;
  background: var(--bg-crust);
  font-family: var(--font-mono);
  font-size: 12px;
  word-break: break-all;
}

.file-actions {
  justify-content: flex-start;
  padding: 12px 16px 0;
}

.muted-note {
  color: var(--text-0);
  font-family: var(--font-sans);
  font-size: 11px;
}

.vars-table .col-type {
  width: 100px;
}

.history-table th.col-execution {
  width: 100px;
}

.history-table th.col-status {
  width: 100px;
}

.history-table th.col-duration {
  width: 110px;
}

.history-table th.col-logs {
  width: 80px;
}

.history-status {
  font-size: 11px;
}

.history-status.finished {
  color: var(--success);
}

.history-status.failed {
  color: var(--danger);
}

.history-status.cancelled {
  color: var(--text-1);
}

.diagnostic {
  margin: 0 16px;
  padding: 8px 0;
  border-bottom: 1px solid var(--border-0);
  font-size: 12px;
}

.diagnostic-head {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 3px;
}

.badge {
  display: inline-block;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--bg-surface1);
  color: var(--text-2);
  font-size: 10px;
}

.badge.warn {
  background: #fbe9e6;
  color: var(--danger);
}

.path {
  color: var(--text-1);
  font-size: 11px;
  word-break: break-all;
}

.response-pane {
  flex: 1 1 45%;
  min-height: 180px;
  display: flex;
  flex-direction: column;
  border-top: 1px solid var(--border-1);
  background: #fff;
}

.response-tabs {
  flex: none;
  height: 40px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 0 12px;
  border-bottom: 1px solid var(--border-0);
}

.response-tab-list {
  height: 100%;
  display: flex;
  align-items: stretch;
  overflow-x: auto;
  scrollbar-width: none;
}

.response-tab-list::-webkit-scrollbar {
  display: none;
}

.response-tab {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 0 10px;
  border: none;
  border-bottom: 2px solid transparent;
  background: none;
  color: var(--text-1);
  font-size: 12px;
  white-space: nowrap;
}

.response-tab:hover {
  color: var(--text);
}

.response-tab.active {
  border-bottom-color: var(--primary);
  color: var(--text);
  font-weight: 600;
}

.response-meta {
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--text-1);
  font-size: 11px;
}

.format-select {
  height: 24px;
  font-size: 11px;
}

.response-status {
  font-size: 11.5px;
  font-weight: 600;
  white-space: nowrap;
}

.status-ok {
  color: var(--success);
}

.status-info {
  color: var(--info);
}

.status-error {
  color: var(--danger);
}

.response-meta-text {
  color: var(--text-1);
  white-space: nowrap;
}

.response-content {
  flex: 1;
  min-height: 0;
  padding: 12px 16px 18px;
  overflow: auto;
}

.response-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 120px;
  height: 100%;
  color: var(--text-0);
  font-size: 12.5px;
}

.response-loading {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 0 10px;
  color: var(--text-1);
  font-size: 12px;
}

.response-body {
  margin: 0;
  padding: 14px;
  border: 1px solid var(--border-0);
  border-radius: 6px;
  background: var(--bg-crust);
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.55;
  white-space: pre-wrap;
  word-break: break-word;
}

.html-frame {
  width: 100%;
  height: 420px;
  border: 1px solid var(--border-0);
  border-radius: 6px;
  background: #fff;
}

.response-headers-table .header-name {
  width: 32%;
  padding: 8px 12px !important;
  color: var(--text-2);
  word-break: break-all;
}

.response-headers-table .header-value {
  padding: 8px 12px !important;
  color: var(--text);
  word-break: break-all;
}

.alert {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin: 0 0 10px;
  padding: 9px 12px;
  border-radius: 6px;
  font-size: 12px;
  line-height: 1.5;
}

.alert.error {
  border: 1px solid #f2d2cc;
  background: #fdf1ef;
  color: #a33a2b;
}

.alert.warning {
  border: 1px solid #f3ddb9;
  background: #fff8ec;
  color: #8a5a12;
}

.alert-icon {
  width: 14px;
  height: 14px;
  flex: none;
  margin-top: 1px;
}

.alert-close {
  margin-left: auto;
  padding: 0;
  border: none;
  background: none;
  color: inherit;
  font-size: 14px;
  line-height: 1;
  opacity: 0.7;
}

.timeline {
  overflow: hidden;
  border: 1px solid var(--border-0);
  border-radius: 6px;
}

.timeline-row {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 7px 12px;
  border-bottom: 1px solid var(--border-0);
  font-family: var(--font-mono);
  font-size: 11.5px;
}

.timeline-row:last-child {
  border-bottom: none;
}

.timeline-time {
  flex: none;
  color: var(--text-0);
}

.timeline-level {
  width: 42px;
  flex: none;
  color: var(--text-1);
  font-size: 10px;
  text-transform: uppercase;
}

.timeline-row.warn .timeline-level {
  color: var(--warning);
}

.timeline-row.error .timeline-level {
  color: var(--danger);
}

.timeline-message {
  white-space: pre-wrap;
  word-break: break-word;
}

.content-empty {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  padding: 24px;
  color: var(--text-1);
  font-size: 13px;
}

.empty-mark {
  width: 48px;
  height: 48px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 12px;
  background: var(--bg-surface0);
  color: var(--text-1);
  font-size: 22px;
}

.open-button {
  height: 32px;
  padding: 0 14px;
  border: 1px solid var(--border-1);
  border-radius: 6px;
  background: #fff;
  font-size: 12px;
}

.open-button:hover:not(:disabled) {
  border-color: var(--border-2);
}

.content-alert {
  max-width: 640px;
  margin-top: 8px;
}

.statusbar {
  flex: none;
  height: 28px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 10px;
  border-top: 1px solid var(--border-1);
  background: var(--bg-mantle);
  color: var(--text-1);
  font-size: 11px;
  user-select: none;
}

.status-left,
.status-right {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.status-dot {
  width: 7px;
  height: 7px;
  flex: none;
  border-radius: 50%;
  background: var(--success);
}

.status-dot.off {
  background: var(--text-0);
}

.status-path {
  max-width: 420px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.status-warning {
  color: var(--warning);
}

.status-button {
  display: flex;
  align-items: center;
  gap: 5px;
  padding: 2px 5px;
  border: none;
  border-radius: 4px;
  background: none;
  color: var(--text-1);
  font-size: 11px;
}

.status-button:hover {
  background: var(--bg-surface1);
  color: var(--text);
}

.status-key {
  padding: 0 4px;
  border: 1px solid var(--border-1);
  border-radius: 3px;
  background: #fff;
  color: var(--text-0);
  font-size: 9.5px;
}

.status-env,
.status-version {
  color: var(--text-0);
  white-space: nowrap;
}

.toast {
  position: fixed;
  right: 16px;
  bottom: 40px;
  z-index: 50;
  max-width: 420px;
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--border-1);
  border-radius: 8px;
  background: #fff;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.12);
  color: var(--text);
  font-size: 12px;
}

.toast button {
  padding: 0;
  border: none;
  background: none;
  color: var(--text-1);
  font-size: 14px;
  line-height: 1;
}

@media (max-width: 980px) {
  :root {
    --sidebar-width: 220px;
  }

  .titlebar-left {
    width: 160px;
  }

  .status-path {
    max-width: 220px;
  }
}
</style>
