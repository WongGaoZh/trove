<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";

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
  status?: string | null;
  reason?: string | null;
  children: ItemView[];
}

interface EnvironmentView {
  name: string;
  path: string;
}

interface CollectionView {
  name?: string | null;
  version?: string | null;
  root: string;
  environments: EnvironmentView[];
  items: ItemView[];
  diagnostics: DiagnosticView[];
}

interface OpenFailureView {
  path: string;
  error: string;
}

interface WorkspaceView {
  collections: CollectionView[];
  failures: OpenFailureView[];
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
  params: ParamView[];
  body?: { type?: string; data?: unknown } | null;
  auth?: unknown;
  settings?: unknown;
  variables: unknown[];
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

interface FlatRow {
  kind: string;
  collectionRoot: string;
  id?: string | null;
  name: string;
  path: string;
  status?: string | null;
  reason?: string | null;
  depth: number;
  hasChildren: boolean;
  collapsed: boolean;
}

const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const SUPPORTED_BODY_TYPES = ["json", "text", "form-urlencoded", "multipart-form", "file"];
const workspace = ref<WorkspaceView | null>(null);
const activeCollectionRoot = ref("");
const environmentByCollection = ref<Record<string, string>>({});
const request = ref<RequestView | null>(null);
const draft = ref<RequestDraftInput | null>(null);
const activeCollection = computed(
  () =>
    workspace.value?.collections.find(
      (candidate) => candidate.root === activeCollectionRoot.value,
    ) ?? null,
);
const environment = computed({
  get: () => environmentByCollection.value[activeCollectionRoot.value] ?? "",
  set: (value: string) => {
    environmentByCollection.value = {
      ...environmentByCollection.value,
      [activeCollectionRoot.value]: value,
    };
  },
});
const executionRoot = ref("");
const activeTab = ref<"headers" | "body" | "scripts" | "yaml" | "diagnostics">("headers");
const yamlSource = ref("");
const requestHash = ref("");
const response = ref<ResponseView | null>(null);
const logs = ref<LogView[]>([]);
const error = ref<string | null>(null);
const running = ref(false);
const currentExecutionId = ref<number | null>(null);
const pendingEvents = new Map<number, ExecutionEventView>();
const loading = ref(false);
const notice = ref("");
const bodyUnsupported = ref(false);
const collapsedNodes = ref<Set<string>>(new Set());
let unlisten: UnlistenFn | null = null;

function nodeKey(row: FlatRow) {
  return `${row.collectionRoot}::${row.kind}::${row.path}`;
}

const flatRows = computed<FlatRow[]>(() => {
  const collections = workspace.value?.collections ?? [];
  const multiple = collections.length > 1;
  const rows: FlatRow[] = [];
  const walk = (items: ItemView[], depth: number, collectionRoot: string) => {
    for (const item of items) {
      const key = `${collectionRoot}::${item.kind}::${item.path}`;
      const hasChildren = item.children.length > 0;
      const collapsed = collapsedNodes.value.has(key);
      rows.push({
        kind: item.kind,
        collectionRoot,
        id: item.id,
        name: item.name,
        path: item.path,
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
    if (multiple) {
      const key = `${candidate.root}::collection::${candidate.root}`;
      const collapsed = collapsedNodes.value.has(key);
      rows.push({
        kind: "collection",
        collectionRoot: candidate.root,
        name: candidate.name ?? candidate.root,
        path: candidate.root,
        depth: 0,
        hasChildren: candidate.items.length > 0,
        collapsed,
      });
      if (collapsed) continue;
    }
    walk(candidate.items, multiple ? 1 : 0, candidate.root);
  }
  return rows;
});

const diagnostics = computed<DiagnosticView[]>(() => [
  ...(activeCollection.value?.diagnostics ?? []),
  ...(request.value?.diagnostics ?? []),
]);

async function chooseCollection() {
  try {
    const path = await open({
      directory: true,
      multiple: false,
      title: "选择集合目录或包含多个集合的上级目录",
    });
    if (typeof path !== "string") return;
    loading.value = true;
    error.value = null;
    const view = await invoke<WorkspaceView>("open_collection", { path });
    workspace.value = view;
    collapsedNodes.value = new Set();
    const environments: Record<string, string> = {};
    for (const candidate of view.collections) {
      environments[candidate.root] = candidate.environments[0]?.name ?? "";
    }
    environmentByCollection.value = environments;
    request.value = null;
    draft.value = null;
    response.value = null;
    logs.value = [];
    const firstCollection = view.collections[0];
    activeCollectionRoot.value = firstCollection?.root ?? "";
    const firstRequest = firstCollection ? firstRequestId(firstCollection.items) : null;
    if (firstCollection && firstRequest) {
      await selectRequest(firstCollection.root, firstRequest);
    }
    if (view.failures.length > 0) {
      error.value = `以下集合打开失败：${view.failures
        .map((failure) => `${failure.path}: ${failure.error}`)
        .join("；")}`;
    }
  } catch (caught) {
    error.value = String(caught);
  } finally {
    loading.value = false;
  }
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
  if (!row.hasChildren) return;
  const key = nodeKey(row);
  const next = new Set(collapsedNodes.value);
  if (next.has(key)) {
    next.delete(key);
  } else {
    next.add(key);
  }
  collapsedNodes.value = next;
}

function selectRow(row: FlatRow) {
  if (row.kind === "collection" || row.kind === "folder") {
    toggleNode(row);
    return;
  }
  if (row.id) void selectRequest(row.collectionRoot, row.id);
}

function rowArrow(row: FlatRow) {
  if (!row.hasChildren) return "·";
  return row.collapsed ? "▸" : "▾";
}

async function selectRequest(collectionRoot: string, id: string) {
  try {
    loading.value = true;
    error.value = null;
    const view = await invoke<RequestView>("get_request", {
      collectionRoot,
      requestId: id,
    });
    activeCollectionRoot.value = collectionRoot;
    applyRequestView(view);
  } catch (caught) {
    error.value = String(caught);
  } finally {
    loading.value = false;
  }
}

function applyRequestView(view: RequestView) {
  request.value = view;
  yamlSource.value = view.source;
  requestHash.value = view.hash;
  if (view.status === "blocked") {
    error.value = "该请求存在诊断，当前仍可查看，但执行会被阻止。";
  }
  const bodyType = view.body?.type ?? "";
  bodyUnsupported.value = bodyType !== "" && !SUPPORTED_BODY_TYPES.includes(bodyType);
  const before = view.scripts
    .filter((script) => script.stage === "before-request")
    .map((script) => script.code)
    .join("\n");
  const after = view.scripts
    .filter((script) => script.stage === "after-response")
    .map((script) => script.code)
    .join("\n");
  draft.value = {
    id: view.id,
    name: view.name,
    method: view.method ?? "GET",
    url: view.url ?? "",
    headers: view.headers.map((header) => ({
      name: header.name,
      value: header.value,
      disabled: header.disabled,
    })),
    params: view.params.map((param) => ({
      name: param.name,
      value: param.value,
      disabled: param.disabled,
    })),
    body_type: bodyUnsupported.value ? "none" : bodyType || "none",
    body_data:
      typeof view.body?.data === "string"
        ? view.body.data
        : view.body?.data === undefined
          ? ""
          : JSON.stringify(view.body.data, null, 2),
    before_script: before,
    after_script: after,
  };
  if (bodyUnsupported.value) {
    error.value = `当前界面暂不支持编辑 ${bodyType} 请求体。`;
  }
  response.value = null;
  logs.value = [];
}

async function saveYaml() {
  if (!request.value) return;
  try {
    loading.value = true;
    error.value = null;
    const result = await invoke<{ hash: string }>("save_request", {
      collectionRoot: activeCollectionRoot.value,
      requestId: request.value.id,
      source: yamlSource.value,
      expectedHash: requestHash.value || null,
    });
    requestHash.value = result.hash;
    const view = await invoke<RequestView>("refresh_request", {
      collectionRoot: activeCollectionRoot.value,
      requestId: request.value.id,
    });
    applyRequestView(view);
    requestHash.value = view.hash;
  } catch (caught) {
    error.value = String(caught);
  } finally {
    loading.value = false;
  }
}

async function saveEnvironment() {
  if (!environment.value || !activeCollectionRoot.value) return;
  try {
    await invoke("save_environment", {
      collectionRoot: activeCollectionRoot.value,
      environment: environment.value,
    });
    notice.value = "环境已保存；秘密变量写入 macOS Keychain，其他私有值写入应用数据目录。";
  } catch (caught) {
    error.value = String(caught);
  }
}

function applyEvent(payload: ExecutionEventView) {
  running.value = false;
  const matches =
    request.value?.id === payload.request_id &&
    activeCollectionRoot.value === executionRoot.value;
  if (!matches) return;
  response.value = payload.response ?? null;
  logs.value = payload.logs ?? [];
  error.value = payload.error ?? null;
}

async function send() {
  if (!draft.value || !activeCollectionRoot.value) return;
  if (request.value?.status === "blocked") {
    error.value = "该请求被诊断阻止，请先修复 YAML 或诊断中的配置。";
    return;
  }
  if (bodyUnsupported.value) {
    error.value = "该请求体类型尚未支持，请先在 YAML 中修改。";
    return;
  }
  running.value = true;
  error.value = null;
  response.value = null;
  logs.value = [];
  currentExecutionId.value = null;
  executionRoot.value = activeCollectionRoot.value;
  pendingEvents.clear();
  try {
    const result = await invoke<{ execution_id: number }>("send_request", {
      collectionRoot: activeCollectionRoot.value,
      draft: draft.value,
      environment: environment.value,
    });
    currentExecutionId.value = result.execution_id;
    const pending = pendingEvents.get(result.execution_id);
    if (pending) {
      pendingEvents.delete(result.execution_id);
      applyEvent(pending);
    }
  } catch (caught) {
    running.value = false;
    error.value = String(caught);
  }
}

async function cancel() {
  if (currentExecutionId.value === null) {
    running.value = false;
    return;
  }
  try {
    const cancelled = await invoke<boolean>("cancel_execution", {
      executionId: currentExecutionId.value,
    });
    if (!cancelled) {
      running.value = false;
      error.value = "该执行已经结束。";
    }
  } catch (caught) {
    error.value = String(caught);
  }
}

function addHeader() {
  draft.value?.headers.push({ name: "", value: "", disabled: false });
}

function removeHeader(index: number) {
  draft.value?.headers.splice(index, 1);
}

function addParam() {
  draft.value?.params.push({ name: "", value: "", disabled: false });
}

function removeParam(index: number) {
  draft.value?.params.splice(index, 1);
}

function statusLabel(row: FlatRow) {
  if (row.kind === "unsupported") return "未支持";
  if (row.status === "blocked") return "不可执行";
  return "";
}

onMounted(async () => {
  unlisten = await listen<ExecutionEventView>("execution-event", (event) => {
    const payload = event.payload;
    if (currentExecutionId.value === null && running.value) {
      currentExecutionId.value = payload.execution_id;
    }
    if (payload.execution_id !== currentExecutionId.value) {
      pendingEvents.set(payload.execution_id, payload);
      return;
    }
    applyEvent(payload);
  });
});

onUnmounted(() => {
  unlisten?.();
});

watch(
  () => draft.value?.body_type,
  (type) => {
    if (type && SUPPORTED_BODY_TYPES.includes(type)) {
      bodyUnsupported.value = false;
    }
  },
);
</script>

<template>
  <div class="app">
    <header class="topbar">
      <button class="primary" :disabled="loading || running" @click="chooseCollection">打开集合</button>
      <div class="title">
        {{ activeCollection?.name || "Trove" }}
        <span v-if="workspace && workspace.collections.length > 1" class="badge">
          {{ workspace.collections.length }} 个集合
        </span>
      </div>
      <label class="env">
        环境
        <select v-model="environment" :disabled="!activeCollection">
          <option value="">（无环境）</option>
          <option v-for="item in activeCollection?.environments ?? []" :key="item.name" :value="item.name">
            {{ item.name }}
          </option>
        </select>
      </label>
      <button :disabled="!environment || running || !activeCollection" @click="saveEnvironment">保存环境</button>
      <span v-if="notice" class="badge">{{ notice }}</span>
      <span v-if="running" class="badge running">执行中</span>
    </header>

    <main class="workspace">
      <aside class="sidebar">
        <div v-if="!workspace" class="empty">
          打开一个包含 <code>opencollection.yml</code> 的目录，或包含多个集合的上级目录。
        </div>
        <div
          v-for="row in flatRows"
          :key="`${row.kind}-${row.collectionRoot}-${row.path}-${row.name}`"
          class="tree-row"
          :class="{
            folder: row.kind === 'folder',
            collection: row.kind === 'collection',
            expandable: row.hasChildren,
            selected:
              row.kind === 'request' &&
              row.collectionRoot === activeCollectionRoot &&
              row.id === request?.id,
          }"
          :style="{ paddingLeft: `${12 + row.depth * 16}px` }"
          :title="row.kind === 'collection' ? row.path : undefined"
          @click="selectRow(row)"
        >
          <span class="tree-name">
            <span v-if="row.kind === 'collection'" class="tree-collection-icon">▤</span>
            <span class="tree-arrow">{{ rowArrow(row) }}</span>
            {{ row.name }}
          </span>
          <span v-if="statusLabel(row)" class="tree-status">{{ statusLabel(row) }}</span>
        </div>
      </aside>

      <section class="request-pane">
        <div v-if="!draft" class="empty">从左侧选择一个请求。</div>
        <template v-else>
          <div class="request-line">
            <select v-model="draft.method" class="method">
              <option v-for="method in METHODS" :key="method" :value="method">{{ method }}</option>
            </select>
            <input v-model="draft.url" class="url" placeholder="请求 URL" spellcheck="false" />
            <button
              class="primary"
              :disabled="running || request?.status === 'blocked'"
              @click="send"
            >
              发送
            </button>
            <button :disabled="!running || currentExecutionId === null" @click="cancel">取消</button>
          </div>

          <div class="tabs">
            <button :class="{ active: activeTab === 'headers' }" @click="activeTab = 'headers'">Headers</button>
            <button :class="{ active: activeTab === 'body' }" @click="activeTab = 'body'">Body</button>
            <button :class="{ active: activeTab === 'scripts' }" @click="activeTab = 'scripts'">Scripts</button>
            <button :class="{ active: activeTab === 'yaml' }" @click="activeTab = 'yaml'">YAML</button>
            <button :class="{ active: activeTab === 'diagnostics' }" @click="activeTab = 'diagnostics'">
              诊断
            </button>
          </div>

          <div class="editor">
            <div v-if="activeTab === 'headers'" class="tab-panel">
              <div class="panel-title">
                Headers
                <button class="small" @click="addHeader">添加</button>
              </div>
              <div class="table">
                <div class="table-head"><span>名称</span><span>值</span><span>禁用</span><span></span></div>
                <div v-for="(header, index) in draft.headers" :key="index" class="table-row">
                  <input v-model="header.name" spellcheck="false" />
                  <input v-model="header.value" spellcheck="false" />
                  <input v-model="header.disabled" type="checkbox" />
                  <button class="small danger" @click="removeHeader(index)">删除</button>
                </div>
              </div>

              <div class="panel-title">
                Query
                <button class="small" @click="addParam">添加</button>
              </div>
              <div class="table">
                <div class="table-head"><span>名称</span><span>值</span><span>禁用</span><span></span></div>
                <div v-for="(param, index) in draft.params" :key="index" class="table-row">
                  <input v-model="param.name" spellcheck="false" />
                  <input v-model="param.value" spellcheck="false" />
                  <input v-model="param.disabled" type="checkbox" />
                  <button class="small danger" @click="removeParam(index)">删除</button>
                </div>
              </div>
            </div>

            <div v-if="activeTab === 'body'" class="tab-panel">
              <div class="panel-title">请求体</div>
              <select v-model="draft.body_type" class="body-type">
                <option value="none">无</option>
                <option value="json">JSON / JSONC</option>
                <option value="text">文本</option>
                <option value="form-urlencoded">Form URL Encoded</option>
                <option value="multipart-form">Multipart Form</option>
                <option value="file">文件</option>
              </select>
              <textarea
                v-if="draft.body_type !== 'none'"
                v-model="draft.body_data"
                class="code"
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
              <div
                v-if="['form-urlencoded', 'multipart-form', 'file'].includes(draft.body_type)"
                class="empty"
              >
                Form、Multipart 与文件正文使用 JSON 结构编辑；文件字段值可填路径或路径数组。
              </div>
            </div>

            <div v-if="activeTab === 'scripts'" class="tab-panel">
              <div class="panel-title">前置脚本（集合前置之后执行）</div>
              <textarea v-model="draft.before_script" class="code" spellcheck="false"></textarea>
              <div class="panel-title">响应脚本（集合响应之前执行）</div>
              <textarea v-model="draft.after_script" class="code" spellcheck="false"></textarea>
            </div>

            <div v-if="activeTab === 'yaml'" class="tab-panel">
              <div class="panel-title">
                请求 YAML 源码
                <button class="small primary" :disabled="loading || running" @click="saveYaml">保存</button>
              </div>
              <textarea v-model="yamlSource" class="code yaml-editor" spellcheck="false"></textarea>
              <div class="empty">
                保存会校验 YAML、检测外部修改并原子替换文件；表单未保存的改动不会自动写入源码。
              </div>
            </div>

            <div v-if="activeTab === 'diagnostics'" class="tab-panel">
              <div v-if="!diagnostics.length" class="empty">没有诊断。</div>
              <div v-for="(item, index) in diagnostics" :key="index" class="diagnostic">
                <div class="diagnostic-head">
                  <span class="badge" :class="item.blocks_execution ? 'warn' : ''">{{ item.kind }}</span>
                  <span class="path">{{ item.path }}{{ item.field ? ` ${item.field}` : "" }}</span>
                </div>
                <div>{{ item.message }}</div>
              </div>
            </div>
          </div>
        </template>
      </section>

      <section class="response-pane">
        <div class="panel-title">响应</div>
        <div v-if="error" class="error">{{ error }}</div>
        <div v-if="response" class="response-meta">
          <span class="status" :class="{ ok: response.status < 400 }">{{ response.status }}</span>
          <span>{{ response.duration_ms }} ms</span>
        </div>
        <pre v-if="response" class="response-body">{{ response.body }}</pre>
        <div v-if="response?.truncated" class="empty">
          正文超过预览上限，仅显示前 2 MiB（原始 {{ response.original_bytes }} 字节）。大文件另存由 17 继续实现。
        </div>
        <div v-if="response" class="panel-title">响应 Headers</div>
        <div v-if="response" class="response-headers">
          <div v-for="([name, value], index) in response.headers" :key="index">
            <strong>{{ name }}</strong>: {{ value }}
          </div>
        </div>

        <div class="panel-title">脚本日志</div>
        <div v-if="!logs.length" class="empty">暂无日志。</div>
        <div v-for="(log, index) in logs" :key="index" class="log" :class="log.level">
          <span class="log-level">{{ log.level }}</span>
          <span>{{ log.message }}</span>
        </div>
      </section>
    </main>
  </div>
</template>

<style>
:root {
  font-family: Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
  font-size: 13px;
  color: #1f2328;
  background: #f4f5f7;
  font-synthesis: none;
  text-rendering: optimizeLegibility;
}

* {
  box-sizing: border-box;
}

body {
  margin: 0;
}

button,
input,
select,
textarea {
  font: inherit;
  color: inherit;
}

button {
  border: 1px solid #d0d5dd;
  background: #fff;
  border-radius: 6px;
  padding: 5px 10px;
  cursor: pointer;
}

button:hover:not(:disabled) {
  border-color: #8b95a5;
}

button:disabled {
  opacity: 0.45;
  cursor: default;
}

button.primary {
  background: #b12a34;
  border-color: #b12a34;
  color: #fff;
}

input,
select,
textarea {
  border: 1px solid #d0d5dd;
  border-radius: 6px;
  padding: 5px 8px;
  background: #fff;
}

.app {
  height: 100vh;
  display: flex;
  flex-direction: column;
}

.topbar {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 14px;
  background: #fff;
  border-bottom: 1px solid #e2e5ea;
}

.title {
  font-weight: 600;
  flex: 1;
}

.env {
  display: flex;
  align-items: center;
  gap: 6px;
  color: #5b6472;
}

.badge {
  display: inline-block;
  padding: 2px 7px;
  border-radius: 999px;
  background: #eceff3;
  color: #4b5563;
  font-size: 11px;
}

.badge.warn {
  background: #fde8e8;
  color: #a51c30;
}

.badge.running {
  background: #e8f1fd;
  color: #1d4ed8;
}

.workspace {
  flex: 1;
  min-height: 0;
  display: grid;
  grid-template-columns: 260px minmax(0, 1fr) minmax(320px, 0.8fr);
}

.sidebar {
  background: #fbfbfc;
  border-right: 1px solid #e2e5ea;
  overflow: auto;
  padding: 8px 0;
}

.tree-row {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  padding: 5px 12px;
  cursor: pointer;
  border-left: 2px solid transparent;
}

.tree-row:hover {
  background: #f0f2f5;
}

.tree-row.selected {
  background: #f7e9eb;
  border-left-color: #b12a34;
}

.tree-row.folder {
  font-weight: 600;
  color: #4b5563;
}

.tree-row.folder:not(.expandable) {
  cursor: default;
}

.tree-row.collection {
  margin-top: 6px;
  border-top: 1px solid #e2e5ea;
  font-weight: 700;
  color: #1f2328;
}

.tree-row.collection .tree-name {
  padding-top: 2px;
}

.tree-arrow {
  display: inline-block;
  width: 13px;
  text-align: center;
  color: #8b95a5;
  font-size: 11px;
}

.tree-collection-icon {
  margin-right: 3px;
}

.tree-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tree-status {
  color: #a51c30;
  font-size: 11px;
  white-space: nowrap;
}

.request-pane,
.response-pane {
  min-width: 0;
  overflow: auto;
  padding: 12px 14px;
  background: #fff;
}

.response-pane {
  border-left: 1px solid #e2e5ea;
  background: #fbfbfc;
}

.request-line {
  display: flex;
  gap: 8px;
  align-items: center;
}

.method {
  width: 100px;
}

.url {
  flex: 1;
  min-width: 120px;
}

.tabs {
  display: flex;
  gap: 4px;
  margin: 12px 0 8px;
  border-bottom: 1px solid #e2e5ea;
}

.tabs button {
  border: none;
  background: transparent;
  border-radius: 0;
  border-bottom: 2px solid transparent;
  color: #5b6472;
}

.tabs button.active {
  color: #b12a34;
  border-bottom-color: #b12a34;
  font-weight: 600;
}

.editor {
  min-height: 200px;
}

.tab-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.panel-title {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-weight: 600;
  margin-top: 8px;
  color: #3b4351;
}

.table {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.table-head,
.table-row {
  display: grid;
  grid-template-columns: minmax(100px, 1fr) minmax(120px, 1.5fr) 48px 52px;
  gap: 6px;
  align-items: center;
}

.table-head {
  color: #6b7280;
  font-size: 11px;
  text-transform: uppercase;
  letter-spacing: 0.04em;
}

.table-row input[type="checkbox"] {
  justify-self: center;
}

.small {
  padding: 2px 7px;
  font-size: 11px;
}

.danger {
  color: #a51c30;
}

.code {
  width: 100%;
  min-height: 150px;
  font-family: "SFMono-Regular", Consolas, monospace;
  font-size: 12px;
  line-height: 1.45;
  resize: vertical;
}

.yaml-editor {
  min-height: 45vh;
}

.response-pane .code {
  min-height: 100px;
}

.response-meta {
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 6px 0;
}

.status {
  font-weight: 700;
  color: #a51c30;
}

.status.ok {
  color: #1a7f37;
}

.response-body {
  margin: 0;
  padding: 10px;
  background: #f6f8fa;
  border: 1px solid #e2e5ea;
  border-radius: 6px;
  max-height: 45vh;
  overflow: auto;
  white-space: pre-wrap;
  word-break: break-word;
  font-family: "SFMono-Regular", Consolas, monospace;
  font-size: 12px;
}

.response-headers {
  font-size: 12px;
  color: #4b5563;
  word-break: break-all;
}

.log {
  display: flex;
  gap: 8px;
  padding: 3px 0;
  border-bottom: 1px dashed #eaedf1;
  font-family: "SFMono-Regular", Consolas, monospace;
  font-size: 12px;
}

.log-level {
  color: #6b7280;
  width: 42px;
  flex: none;
}

.log.warn .log-level {
  color: #b45309;
}

.log.error .log-level {
  color: #a51c30;
}

.error {
  padding: 8px 10px;
  border: 1px solid #f3c1c7;
  background: #fdf2f3;
  color: #a51c30;
  border-radius: 6px;
  margin: 6px 0;
}

.diagnostic {
  border-bottom: 1px solid #eaedf1;
  padding: 6px 0;
}

.diagnostic-head {
  display: flex;
  gap: 8px;
  align-items: center;
  margin-bottom: 2px;
}

.path {
  color: #6b7280;
  font-size: 11px;
  word-break: break-all;
}

.empty {
  color: #8b95a5;
  padding: 12px 0;
}

.body-type {
  width: 180px;
}

@media (max-width: 1000px) {
  .workspace {
    grid-template-columns: 220px minmax(0, 1fr);
  }

  .response-pane {
    grid-column: 1 / -1;
    border-left: none;
    border-top: 1px solid #e2e5ea;
  }
}
</style>
