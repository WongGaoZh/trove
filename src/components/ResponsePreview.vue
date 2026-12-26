<script setup lang="ts">
import JsonTree from "./JsonTree.vue";
import CodeEditor from "./CodeEditor.vue";

import type { ResponseView } from "../lib/contract";

defineProps<{
  response: ResponseView;
  format: string;
  htmlPreview: boolean;
  tree: boolean;
  json: unknown;
  treeDepth: number;
  treeRevision: number;
  matches: number[];
  matchLength: number;
  currentMatch: number;
  text: string;
}>();
const emit = defineEmits<{ expand: [depth: number]; copyPath: [path: string] }>();
</script>

<template>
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
    v-if="format === 'html' && htmlPreview"
    class="html-frame"
    :srcdoc="response.body"
    sandbox=""
    title="HTML 响应预览"
  ></iframe>
  <div v-else-if="tree && json !== null" class="json-tree-view">
    <div class="tree-controls">
      <button class="ghost-button" @click="emit('expand', Infinity)">全部展开</button>
      <button class="ghost-button" @click="emit('expand', 0)">全部折叠</button>
      <select class="compact-select" aria-label="展开层级" :value="treeDepth" @change="emit('expand', Number(($event.target as HTMLSelectElement).value))">
        <option disabled value="Infinity">全部展开</option>
        <option disabled value="0">全部折叠</option>
        <option v-for="level in 6" :key="level" :value="level">展开到第 {{ level }} 层</option>
      </select>
    </div>
    <JsonTree :value="json" :expand-depth="treeDepth" :tree-revision="treeRevision" @copy-path="emit('copyPath', $event)" />
  </div>
  <CodeEditor
    v-else
    :matches="matches"
    :match-length="matchLength"
    :current-match="currentMatch"
    :model-value="text"
    class="response-code-editor"
    :language="format === 'json' ? 'json' : 'text'"
    readonly
  />
</template>
