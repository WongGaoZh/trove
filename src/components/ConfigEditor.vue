<script setup lang="ts">
import { isWindowsDesktop } from "../lib/desktopShortcuts";
import {
  emptyHeaderRow,
  emptyVariableRow,
  type AuthModel,
  type HeaderRow,
  type SettingsModel,
  type VariableRow,
} from "../lib/configModels";

const secretStore = isWindowsDesktop(navigator.userAgent) ? "凭据管理器" : "macOS Keychain";

const props = withDefaults(
  defineProps<{
    section: "headers" | "variables" | "auth" | "settings" | "docs";
    headers?: HeaderRow[];
    variables?: VariableRow[];
    auth?: AuthModel;
    settings?: SettingsModel;
    docs?: string;
    inheritedHeaders?: HeaderRow[];
    inheritedVariables?: VariableRow[];
  }>(),
  {
    headers: () => [],
    variables: () => [],
    auth: undefined,
    settings: undefined,
    docs: "",
    inheritedHeaders: () => [],
    inheritedVariables: () => [],
  },
);

const emit = defineEmits<{
  "update:docs": [value: string];
}>();

function addHeader() {
  props.headers.push(emptyHeaderRow());
}

function removeHeader(index: number) {
  props.headers.splice(index, 1);
}

function addVariable() {
  props.variables.push(emptyVariableRow());
}

function removeVariable(index: number) {
  props.variables.splice(index, 1);
}

function changeAuthType(type: AuthModel["type"]) {
  if (!props.auth) return;
  props.auth.type = type;
  if (type !== "custom") props.auth.raw = "";
}

function onAuthTypeChange(event: Event) {
  changeAuthType((event.target as HTMLSelectElement).value as AuthModel["type"]);
}

function updateDocs(event: Event) {
  emit("update:docs", (event.target as HTMLTextAreaElement).value);
}
</script>

<template>
  <div v-if="section === 'headers'" class="config-panel">
    <div class="panel-header">
      <span class="panel-heading">Headers</span>
      <button type="button" class="ghost-button" @click="addHeader">+ Add</button>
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
        <tr v-for="(header, index) in headers" :key="index">
          <td>
            <input v-model="header.name" placeholder="Name" spellcheck="false" />
          </td>
          <td>
            <input v-model="header.value" placeholder="Value" spellcheck="false" />
          </td>
          <td class="cell-center">
            <input
              type="checkbox"
              :checked="!header.disabled"
              title="启用请求头"
              @change="header.disabled = !header.disabled"
            />
          </td>
          <td class="cell-actions">
            <button type="button" class="row-action" title="删除请求头" @click="removeHeader(index)">
              ×
            </button>
          </td>
        </tr>
        <tr v-if="!headers.length" class="empty-row">
          <td colspan="4">没有自己的 Header；继承 Header 见下方。</td>
        </tr>
      </tbody>
    </table>
    <div v-if="inheritedHeaders.length" class="inherited-block">
      <div class="panel-header path-header">
        <span class="panel-heading">
          Inherited Headers
          <span class="inherited-badge">继承</span>
        </span>
      </div>
      <table class="kv-table inherited-table">
        <tbody>
          <tr v-for="(header, index) in inheritedHeaders" :key="index">
            <td class="mono cell-text">{{ header.name }}</td>
            <td class="mono cell-text">{{ header.value }}</td>
            <td class="cell-center muted-note">
              {{ header.disabled ? "disabled" : "" }}
            </td>
          </tr>
        </tbody>
      </table>
      <div class="panel-hint">来自上层配置，只读；保存只写当前文件。</div>
    </div>
  </div>

  <div v-else-if="section === 'variables'" class="config-panel">
    <div class="panel-header">
      <span class="panel-heading">Variables</span>
      <button type="button" class="ghost-button" @click="addVariable">+ Add</button>
    </div>
    <table class="kv-table variables-table">
      <thead>
        <tr>
          <th class="col-name">Name</th>
          <th>Value</th>
          <th class="col-type">Type</th>
          <th class="col-enabled">Secret</th>
          <th class="col-enabled">Enabled</th>
          <th class="col-actions"></th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="(variable, index) in variables" :key="index">
          <td>
            <input v-model="variable.name" placeholder="Name" spellcheck="false" />
          </td>
          <td>
            <input
              v-model="variable.value"
              :type="variable.secret ? 'password' : 'text'"
              :placeholder="variable.secret ? '保存在' + secretStore + '，留空表示不修改' : 'Value'"
              spellcheck="false"
            />
          </td>
          <td>
            <select v-model="variable.type" class="compact-select">
              <option value="string">string</option>
              <option value="number">number</option>
              <option value="boolean">boolean</option>
            </select>
          </td>
          <td class="cell-center">
            <input
              type="checkbox"
              :checked="variable.secret"
              title="秘密变量"
              @change="variable.secret = !variable.secret"
            />
          </td>
          <td class="cell-center">
            <input
              type="checkbox"
              :checked="!variable.disabled"
              title="启用变量"
              @change="variable.disabled = !variable.disabled"
            />
          </td>
          <td class="cell-actions">
            <button type="button" class="row-action" title="删除变量" @click="removeVariable(index)">
              ×
            </button>
          </td>
        </tr>
        <tr v-if="!variables.length" class="empty-row">
          <td colspan="6">没有自己的变量；继承变量见下方。</td>
        </tr>
      </tbody>
    </table>
    <div v-if="inheritedVariables.length" class="inherited-block">
      <div class="panel-header path-header">
        <span class="panel-heading">
          Inherited Variables
          <span class="inherited-badge">继承</span>
        </span>
      </div>
      <table class="kv-table inherited-table">
        <thead>
          <tr>
            <th class="col-name">Name</th>
            <th>Value</th>
            <th class="col-type">Type</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="variable in inheritedVariables" :key="variable.name">
            <td class="mono cell-text">{{ variable.name }}</td>
            <td class="mono cell-text">{{ variable.secret ? "••••••" : variable.value }}</td>
            <td class="cell-text">{{ variable.type }}</td>
          </tr>
        </tbody>
      </table>
      <div class="panel-hint">来自上层配置，只读；同名变量按优先级覆盖。</div>
    </div>
    <div v-if="section === 'variables'" class="panel-hint">
      Secret 值不会写入 YAML；环境编辑中的 Secret 值写入{{ secretStore }}，留空表示保留已有值。
    </div>
  </div>

  <div v-else-if="section === 'auth'" class="config-panel">
    <div class="panel-header"><span class="panel-heading">Auth</span></div>
    <div v-if="auth" class="auth-form">
      <label class="form-row">
        <span>Type</span>
        <select
          class="compact-select"
          :value="auth.type"
          @change="onAuthTypeChange"
        >
          <option value="none">No Auth</option>
          <option value="inherit">Inherit</option>
          <option value="basic">Basic</option>
          <option value="bearer">Bearer</option>
          <option value="apikey">API Key</option>
          <option value="oauth2">OAuth2 Token</option>
          <option value="custom">Custom JSON</option>
        </select>
      </label>
      <template v-if="auth.type === 'basic'">
        <label class="form-row">
          <span>Username</span>
          <input v-model="auth.username" spellcheck="false" />
        </label>
        <label class="form-row">
          <span>Password</span>
          <input v-model="auth.password" type="password" spellcheck="false" />
        </label>
      </template>
      <template v-else-if="auth.type === 'bearer'">
        <label class="form-row">
          <span>Token</span>
          <input v-model="auth.token" type="password" spellcheck="false" />
        </label>
      </template>
      <template v-else-if="auth.type === 'apikey'">
        <label class="form-row">
          <span>Key Name</span>
          <input v-model="auth.key" spellcheck="false" placeholder="X-API-Key" />
        </label>
        <label class="form-row">
          <span>Key Value</span>
          <input v-model="auth.value" type="password" spellcheck="false" />
        </label>
        <label class="form-row">
          <span>Placement</span>
          <select v-model="auth.placement" class="compact-select">
            <option value="header">Header</option>
            <option value="query">Query</option>
          </select>
        </label>
      </template>
      <template v-else-if="auth.type === 'oauth2'">
        <label class="form-row">
          <span>Token Variable</span>
          <input v-model="auth.tokenConfigId" spellcheck="false" placeholder="accessToken" />
        </label>
        <label class="form-row">
          <span>Token Source</span>
          <select v-model="auth.tokenSource" class="compact-select">
            <option value="access_token">access_token</option>
            <option value="id_token">id_token</option>
          </select>
        </label>
        <label class="form-row">
          <span>Placement</span>
          <select v-model="auth.tokenPlacement" class="compact-select">
            <option value="header">Header</option>
            <option value="query">Query</option>
          </select>
        </label>
        <label v-if="auth.tokenPlacement === 'header'" class="form-row">
          <span>Header Name</span>
          <input v-model="auth.tokenHeader" spellcheck="false" placeholder="Authorization" />
        </label>
        <label v-else class="form-row">
          <span>Query Name</span>
          <input v-model="auth.tokenQuery" spellcheck="false" placeholder="access_token" />
        </label>
        <div class="panel-hint">填写环境变量名；当前版本使用已缓存 Token，不会自动打开授权页面或刷新 Token。</div>
      </template>
      <template v-else-if="auth.type === 'custom'">
        <textarea
          v-model="auth.raw"
          class="code auth-json"
          spellcheck="false"
          placeholder='{"type": "oauth2", ...}'
        ></textarea>
      </template>
      <div v-else class="panel-hint">
        {{ auth.type === "inherit" ? "使用上层或集合默认认证。" : "不生成认证 Header。" }}
      </div>
      <div class="panel-hint">
        当前执行器支持 none / inherit / Basic / Bearer / API Key / OAuth2 Token；Digest、NTLM 等握手认证会明确阻止执行。
      </div>
    </div>
    <div v-else class="panel-empty">没有认证配置。</div>
  </div>

  <div v-else-if="section === 'settings'" class="config-panel">
    <div class="panel-header"><span class="panel-heading">Settings</span></div>
    <div v-if="settings" class="settings-form">
      <label class="form-row">
        <span>Timeout (ms)</span>
        <input v-model="settings.timeout" placeholder="inherit" spellcheck="false" />
      </label>
      <label class="form-row">
        <span>Follow Redirects</span>
        <select v-model="settings.followRedirects" class="compact-select">
          <option value="inherit">inherit</option>
          <option value="true">true</option>
          <option value="false">false</option>
        </select>
      </label>
      <label class="form-row">
        <span>Max Redirects</span>
        <input v-model="settings.maxRedirects" placeholder="inherit" spellcheck="false" />
      </label>
      <label class="form-row">
        <span>Forward Authorization</span>
        <select v-model="settings.forwardAuthorizationHeader" class="compact-select">
          <option value="inherit">inherit</option>
          <option value="true">true</option>
          <option value="false">false</option>
        </select>
      </label>
      <div class="panel-hint">空值或 inherit 表示沿用上层/应用默认值。</div>
    </div>
    <div v-else class="panel-empty">没有请求级设置。</div>
  </div>

  <div v-else class="config-panel">
    <div class="panel-header"><span class="panel-heading">Docs</span></div>
    <textarea
      class="code docs-editor"
      spellcheck="false"
      :value="docs"
      placeholder="Markdown 文档"
      @input="updateDocs"
    ></textarea>
    <div class="panel-hint">保存后写入请求 YAML 的 docs 字段。</div>
  </div>
</template>

<style scoped>
.config-panel {
  min-height: 0;
}

.auth-form,
.settings-form {
  padding: 4px 16px 16px;
}

.form-row {
  display: grid;
  grid-template-columns: 180px minmax(0, 1fr);
  align-items: center;
  gap: 12px;
  margin-bottom: 10px;
  color: var(--text-1);
  font-size: 12px;
}

.form-row input,
.form-row select {
  min-width: 0;
  height: 30px;
  padding: 0 9px;
  border: 1px solid var(--border-0);
  border-radius: 5px;
  background: var(--bg-surface0);
  color: var(--text);
  font-size: 12px;
}

.form-row input:focus,
.form-row select:focus {
  outline: none;
  border-color: var(--primary);
}

.auth-json,
.docs-editor {
  min-height: 220px;
  margin: 0 16px 12px;
  padding: 10px;
  border: 1px solid var(--border-0);
  border-radius: 6px;
  background: var(--bg-crust);
  color: var(--text);
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.55;
  resize: vertical;
}

.docs-editor {
  min-height: 360px;
}

.inherited-block {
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

.variables-table select {
  height: 26px;
}
</style>
