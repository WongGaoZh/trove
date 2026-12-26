<script setup lang="ts">
import { computed } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { formatJsonPreservingNumbers } from "../lib/jsonFormat";
import CodeEditor from "./CodeEditor.vue";

defineProps<{ variableSuggestions: string[] }>();
const bodyType = defineModel<string>("bodyType", { required: true });
const bodyData = defineModel<string>("bodyData", { required: true });
const emit = defineEmits<{ flash: [message: string]; error: [message: string] }>();

interface MultipartEditorRow {
  name: string;
  type: "text" | "file";
  value: string | string[];
  disabled: boolean;
  contentType?: string;
}

const multipartRows = computed<MultipartEditorRow[]>(() => {
  if (bodyType.value !== "multipart-form") return [];
  try {
    const parsed = JSON.parse(bodyData.value || "[]") as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed.map((item) => {
      const row = item && typeof item === "object" ? item as Record<string, unknown> : {};
      const type = row.type === "file" ? "file" : "text";
      const value = Array.isArray(row.value)
        ? row.value.filter((entry): entry is string => typeof entry === "string")
        : typeof row.value === "string" ? row.value : "";
      return {
        name: typeof row.name === "string" ? row.name : "",
        type,
        value,
        disabled: row.disabled === true,
        contentType: typeof row.contentType === "string" ? row.contentType : undefined,
      };
    });
  } catch {
    return [];
  }
});

function eventValue(event: Event) {
  return (event.target as HTMLInputElement).value;
}

function eventSelectValue(event: Event): "text" | "file" {
  return (event.target as HTMLSelectElement).value === "file" ? "file" : "text";
}

function eventChecked(event: Event) {
  return (event.target as HTMLInputElement).checked;
}

function formatBodyJson() {
  try {
    bodyData.value = formatJsonPreservingNumbers(bodyData.value);
    emit("flash", "JSON 已格式化");
  } catch {
    emit("flash", "请求体不是有效 JSON");
  }
}

function updateMultipartRow(index: number, patch: Partial<MultipartEditorRow>) {
  const rows = multipartRows.value.map((row) => ({ ...row }));
  const row = rows[index];
  if (!row) return;
  Object.assign(row, patch);
  bodyData.value = JSON.stringify(rows, null, 2);
}

function addMultipartRow() {
  const rows = multipartRows.value;
  bodyData.value = JSON.stringify(
    [...rows, { name: "", type: "text", value: "", disabled: false }],
    null,
    2,
  );
}

function removeMultipartRow(index: number) {
  bodyData.value = JSON.stringify(
    multipartRows.value.filter((_row, rowIndex) => rowIndex !== index),
    null,
    2,
  );
}

async function chooseMultipartFiles(index: number) {
  try {
    const selected = await open({
      multiple: true,
      directory: false,
      title: "选择上传文件",
    });
    if (!selected) return;
    const paths = Array.isArray(selected) ? selected : [selected];
    updateMultipartRow(index, {
      type: "file",
      value: paths,
    });
  } catch (caught) {
    emit("error", String(caught));
  }
}
</script>

<template>
  <div class="panel">
    <div class="panel-header">
      <span class="panel-heading">Body</span>
      <div class="panel-actions">
        <button
          v-if="bodyType === 'json'"
          class="ghost-button"
          @click="formatBodyJson"
        >
          Format JSON
        </button>
        <select v-model="bodyType" class="compact-select">
          <option value="none">None</option>
          <option value="json">JSON / JSONC</option>
          <option value="text">Text</option>
          <option value="form-urlencoded">Form URL Encoded</option>
          <option value="multipart-form">Multipart Form</option>
          <option value="file">File</option>
        </select>
      </div>
    </div>
    <div v-if="bodyType === 'multipart-form'" class="multipart-editor">
      <div class="multipart-toolbar">
        <span class="panel-hint compact-hint">每一行代表一个 multipart 字段，可直接选择文件。</span>
        <button class="ghost-button" @click="addMultipartRow">+ Add</button>
      </div>
      <table class="kv-table multipart-table">
        <thead>
          <tr><th>Name</th><th>Type</th><th>Value</th><th class="col-enabled">Enabled</th><th class="col-actions"></th></tr>
        </thead>
        <tbody>
          <tr v-for="(row, index) in multipartRows" :key="index">
            <td><input :value="row.name" placeholder="Name" @input="updateMultipartRow(index, { name: eventValue($event) })" /></td>
            <td>
              <select :value="row.type" @change="updateMultipartRow(index, { type: eventSelectValue($event), value: eventSelectValue($event) === 'file' ? (Array.isArray(row.value) ? row.value : []) : (Array.isArray(row.value) ? row.value[0] ?? '' : row.value) })">
                <option value="text">Text</option><option value="file">File</option>
              </select>
            </td>
            <td>
              <div v-if="row.type === 'file'" class="file-value-cell">
                <span class="file-value">{{ Array.isArray(row.value) ? row.value.join(', ') : row.value || '未选择文件' }}</span>
                <button class="ghost-button" @click="chooseMultipartFiles(index)">选择文件</button>
              </div>
              <input v-else :value="Array.isArray(row.value) ? row.value.join(',') : row.value" placeholder="Value" @input="updateMultipartRow(index, { value: eventValue($event) })" />
            </td>
            <td class="cell-center"><input type="checkbox" :checked="!row.disabled" @change="updateMultipartRow(index, { disabled: !eventChecked($event) })" /></td>
            <td class="cell-actions"><button class="row-action" title="删除字段" @click="removeMultipartRow(index)">×</button></td>
          </tr>
          <tr v-if="!multipartRows.length"><td colspan="5" class="empty-row">还没有 Multipart 字段。</td></tr>
        </tbody>
      </table>
    </div>
    <CodeEditor
      v-else-if="bodyType !== 'none'"
      v-model="bodyData"
      class="body-code-editor"
      :language="bodyType === 'json' ? 'json' : 'text'"
      :suggestions="variableSuggestions"
      :placeholder="bodyType === 'json' ? '请求体 JSON' : '请求体'"
    />
    <div v-else class="panel-hint">这个请求没有请求体。</div>
    <div
      v-if="['form-urlencoded', 'multipart-form', 'file'].includes(bodyType)"
      class="panel-hint"
    >
      Form、Multipart 与文件正文使用 JSON 结构编辑；文件字段值可填路径或路径数组。
    </div>
  </div>
</template>
