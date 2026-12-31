<script setup lang="ts">
import { nextTick, ref } from "vue";
import type { FlatRow } from "../lib/uiModels";

interface EnvironmentItem {
  name: string;
}

interface WorkspaceSummary {
  environments: EnvironmentItem[];
}

defineProps<{
  workspace: WorkspaceSummary | null;
  flatRows: FlatRow[];
  activeCollectionRoot: string;
  activeRequestFolderPath: string;
  requestId: string | null | undefined;
  collectionViewActive: boolean;
  hasActiveCollection: boolean;
  treeFilter: string;
  addMenuOpen: boolean;
  environmentsCollapsed: boolean;
  environment: string;
  methodColor: (method?: string | null) => string;
  statusLabel: (row: FlatRow) => string;
}>();

const emit = defineEmits<{
  "close-search": [];
  "update:treeFilter": [value: string];
  "update:addMenuOpen": [value: boolean];
  "update:environmentsCollapsed": [value: boolean];
  "new-collection": [];
  "add-existing-collection": [];
  "choose-collection": [];
  "import-postman": [];
  "import-postman-native": [];
  rename: [row: FlatRow, name: string];
  "select-row": [row: FlatRow];
  "toggle-node": [row: FlatRow];
  contextmenu: [payload: { event: MouseEvent; row: FlatRow }];
  dragstart: [payload: { event: DragEvent; row: FlatRow }];
  drop: [payload: { event: DragEvent; row: FlatRow }];
  "select-environment": [name: string];
  "edit-environment": [name?: string];
  "delete-environment": [name: string];
  flash: [message: string];
}>();

const searchInput = ref<HTMLInputElement | null>(null);

function focusSearch() {
  void nextTick(() => searchInput.value?.focus());
}

function inputValue(event: Event): string {
  return (event.target as HTMLInputElement).value;
}

function handleContextMenu(event: MouseEvent, row: FlatRow) {
  emit("contextmenu", { event, row });
}

function handleDragStart(event: DragEvent, row: FlatRow) {
  emit("dragstart", { event, row });
}

function handleDrop(event: DragEvent, row: FlatRow) {
  emit("drop", { event, row });
}

const editing = ref<FlatRow | null>(null);
const newName = ref("");

function beginRename(row: FlatRow) {
  editing.value = row;
  newName.value = row.name;
}

function isEditing(row: FlatRow) {
  return editing.value?.collectionRoot === row.collectionRoot &&
    editing.value.kind === row.kind && editing.value.path === row.path;
}

const vSelectName = {
  mounted(input: HTMLInputElement) {
    input.scrollIntoView({ block: "nearest" });
    input.focus();
    input.select();
  },
};

function finishRename(row: FlatRow) {
  if (!isEditing(row)) return;
  editing.value = null;
  const name = newName.value.trim();
  if (name && name !== row.name) emit("rename", row, name);
}

defineExpose({ focusSearch, beginRename });
</script>

<template>
  <aside class="sidebar">
    <div class="sidebar-header">
      <span class="sidebar-title">Collections</span>
      <div class="sidebar-header-actions">
        <div class="sidebar-add">
          <button
            class="icon-button small"
            :title="addMenuOpen ? '收起添加菜单' : '添加'"
            @click.stop="emit('update:addMenuOpen', !addMenuOpen)"
          >
            <svg viewBox="0 0 16 16"><path d="M8 3v10M3 8h10" /></svg>
          </button>
          <div v-if="addMenuOpen" class="menu-backdrop" @click="emit('update:addMenuOpen', false)"></div>
          <div v-if="addMenuOpen" class="dropdown add-dropdown">
            <button class="dropdown-item" @click="emit('new-collection')">新建集合…</button>
            <button
              class="dropdown-item"
              :disabled="!workspace"
              :title="workspace ? '' : '请先打开 Workspace'"
              @click="emit('add-existing-collection')"
            >
              添加已有集合…
            </button>
            <button class="dropdown-item" @click="emit('choose-collection')">打开工作区…</button>
            <div class="dropdown-separator"></div>
            <button
              class="dropdown-item"
              :disabled="!workspace"
              :title="workspace ? '' : '请先打开或新建集合'"
              @click="emit('import-postman')"
            >
              导入 Postman JSON…
            </button>
            <button
              class="dropdown-item"
              :disabled="!workspace"
              :title="workspace ? '' : '请先打开或新建集合'"
              @click="emit('import-postman-native')"
            >
              导入 Postman Git v3…
            </button>
          </div>
        </div>
      </div>
    </div>

    <div class="sidebar-search">
      <svg viewBox="0 0 16 16"><circle cx="7" cy="7" r="4.5" /><path d="m10.5 10.5 3 3" /></svg>
      <input
        ref="searchInput"
        class="sidebar-filter"
        :value="treeFilter"
        placeholder="搜索请求、文件夹或方法"
        spellcheck="false"
        @input="emit('update:treeFilter', inputValue($event))"
        @keydown.esc="emit('close-search')"
      />
      <button
        v-if="treeFilter"
        class="search-clear"
        title="清除筛选"
        @click="emit('update:treeFilter', '')"
      >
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
        :draggable="!isEditing(row) && (row.kind === 'request' || row.kind === 'folder')"
        :class="{
          collection: row.kind === 'collection',
          selected:
            (row.kind === 'collection' && collectionViewActive && row.collectionRoot === activeCollectionRoot) ||
            (row.kind === 'request' && !collectionViewActive && row.collectionRoot === activeCollectionRoot && row.id === requestId),
          'selected-folder': row.kind === 'folder' && row.collectionRoot === activeCollectionRoot && row.path === activeRequestFolderPath,
          unsupported: row.kind === 'unsupported',
        }"
        :title="row.name"
        @click="emit('select-row', row)"
        @contextmenu="handleContextMenu($event, row)"
        @dragstart="handleDragStart($event, row)"
        @dragover.prevent="row.kind === 'folder' || row.kind === 'collection'"
        @drop="handleDrop($event, row)"
      >
        <span class="tree-indent" :style="{ width: `${8 + row.depth * 14}px` }"></span>
        <span
          v-if="row.hasChildren"
          class="tree-chevron"
          :class="{ collapsed: row.collapsed }"
          @click.stop="emit('toggle-node', row)"
        >
          <svg viewBox="0 0 12 12"><path d="m3 4.5 3 3 3-3" /></svg>
        </span>
        <span v-else class="tree-chevron"></span>
        <template v-if="row.kind === 'collection'">
          <svg class="tree-icon" viewBox="0 0 16 16"><path d="M2.5 5 8 2l5.5 3v6L8 14l-5.5-3z" /><path d="M2.5 5 8 8l5.5-3M8 8v6" /></svg>
        </template>
        <template v-else-if="row.kind === 'folder'">
          <svg class="tree-icon" viewBox="0 0 16 16"><path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 2h4.5A1.5 1.5 0 0 1 14 6.5v5A1.5 1.5 0 0 1 12.5 13h-9A1.5 1.5 0 0 1 2 11.5z" /></svg>
        </template>
        <template v-else>
          <span class="method-tag" :style="{ color: methodColor(row.method) }">
            {{ row.method || (row.kind === "request" ? "REQ" : "—") }}
          </span>
        </template>
        <input
          v-if="isEditing(row)"
          v-model="newName"
          v-select-name
          class="tree-rename"
          :aria-label="row.kind === 'folder' ? '重命名文件夹' : '重命名请求'"
          @click.stop
          @contextmenu.stop
          @keydown.stop
          @keydown.enter="!$event.isComposing && finishRename(row)"
          @keydown.esc="!$event.isComposing && (editing = null)"
          @blur="finishRename(row)"
        />
        <span v-else class="tree-label">{{ row.name }}</span>
        <span v-if="statusLabel(row)" class="tree-status">{{ statusLabel(row) }}</span>
      </div>
    </div>

    <div v-if="hasActiveCollection" class="env-section">
      <button
        class="env-header"
        :title="environmentsCollapsed ? '展开环境' : '收起环境'"
        @click="emit('update:environmentsCollapsed', !environmentsCollapsed)"
      >
        <svg class="env-chevron" :class="{ collapsed: environmentsCollapsed }" viewBox="0 0 12 12"><path d="m3 4.5 3 3 3-3" /></svg>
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
          @click="emit('select-environment', item.name)"
          @keydown.enter="emit('select-environment', item.name)"
        >
          <span class="env-name">{{ item.name }}</span>
          <span class="env-actions">
            <button class="env-action" title="编辑环境" @click.stop="emit('edit-environment', item.name)">✎</button>
            <button class="env-action" title="删除环境" @click.stop="emit('delete-environment', item.name)">×</button>
          </span>
          <svg v-if="item.name === environment" class="env-check" viewBox="0 0 16 16"><circle cx="8" cy="8" r="6.5" /><path d="m5.2 8.2 1.9 1.9 3.9-4.2" /></svg>
        </div>
        <button class="env-add" @click="emit('edit-environment')">+ New Environment</button>
        <div v-if="!(workspace?.environments.length ?? 0)" class="env-empty">这个 Workspace 没有环境。</div>
      </div>
    </div>

    <div class="sidebar-footer">
      <button class="sidebar-section" @click="emit('flash', 'API Specs 将在后续版本提供')">
        <svg viewBox="0 0 16 16"><path d="M4 2.5h6L13 5.5v8H4z" /><path d="M6.5 2.5v3h4v-3M6.5 10h3" /></svg>
        <span>API Specs</span><span class="section-plus">+</span>
      </button>
      <button class="sidebar-section" @click="emit('flash', 'Mock Servers 将在后续版本提供')">
        <svg viewBox="0 0 16 16"><rect x="2.5" y="3" width="11" height="4" rx="1" /><rect x="2.5" y="9" width="11" height="4" rx="1" /><path d="M5 5h.1M5 11h.1" /></svg>
        <span>Mock Servers</span><span class="section-plus">+</span>
      </button>
    </div>
  </aside>
</template>
