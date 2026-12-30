<script setup lang="ts">
import { computed } from "vue";
import { isJsonNumber } from "../lib/jsonFormat";
import { isWindowsDesktop } from "../lib/desktopShortcuts";

const copySymbol = isWindowsDesktop(navigator.userAgent) ? "⧉" : "⌘";

const props = withDefaults(
  defineProps<{
    value: unknown;
    path?: string;
    depth?: number;
    label?: string;
    expandDepth?: number;
    treeRevision?: number;
  }>(),
  { path: "$", depth: 0, expandDepth: 2, treeRevision: 0 },
);

const emit = defineEmits<{
  copyPath: [path: string];
}>();

const isObject = computed(() =>
  props.value !== null && typeof props.value === "object" && !isJsonNumber(props.value),
);

const entries = computed(() => {
  if (Array.isArray(props.value)) {
    return props.value.map((value, index) => ({
      key: `[${index}]`,
      value,
      path: `${props.path}[${index}]`,
    }));
  }
  if (isObject.value) {
    return Object.entries(props.value as Record<string, unknown>).map(([key, value]) => ({
      key,
      value,
      path: /^[A-Za-z_$][\w$]*$/.test(key)
        ? `${props.path}.${key}` : `${props.path}[${JSON.stringify(key)}]`,
    }));
  }
  return [];
});

const typeLabel = computed(() =>
  Array.isArray(props.value) ? `[${entries.value.length}]` : `{${entries.value.length}}`,
);

function valueClass(value: unknown) {
  if (value === null) return "json-null";
  if (isJsonNumber(value)) return "json-number";
  if (Array.isArray(value) || typeof value === "object") return "json-object";
  if (typeof value === "number") return "json-number";
  if (typeof value === "boolean") return "json-boolean";
  return "json-string";
}

function displayValue(value: unknown) {
  if (isJsonNumber(value)) return value.raw;
  return typeof value === "string" ? JSON.stringify(value) : String(value);
}
</script>

<template>
  <details v-if="isObject" :key="treeRevision" class="json-tree-node" :open="depth < expandDepth">
    <summary>
      <span class="json-key">{{ label ?? path }}</span>
      <span class="json-type">{{ typeLabel }}</span>
      <button class="json-path-button" title="复制字段路径" @click.prevent.stop="emit('copyPath', path)">{{ copySymbol }}</button>
    </summary>
    <div class="json-tree-children">
      <div v-for="entry in entries" :key="entry.path" class="json-tree-entry">
        <JsonTree
          v-if="entry.value !== null && typeof entry.value === 'object' && !isJsonNumber(entry.value)"
          :value="entry.value"
          :path="entry.path"
          :depth="depth + 1"
          :label="entry.key"
          :expand-depth="expandDepth"
          :tree-revision="treeRevision"
          @copy-path="emit('copyPath', $event)"
        />
        <div v-else class="json-tree-leaf">
          <span class="json-key">{{ entry.key }}</span>
          <span :class="valueClass(entry.value)">{{ displayValue(entry.value) }}</span>
          <button class="json-path-button" title="复制字段路径" @click="emit('copyPath', entry.path)">{{ copySymbol }}</button>
        </div>
      </div>
    </div>
  </details>
  <span v-else :class="valueClass(value)">{{ displayValue(value) }}</span>
</template>
