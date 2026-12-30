<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";

const props = withDefaults(
  defineProps<{
    modelValue: string;
    language?: "json" | "javascript" | "yaml" | "text";
    readonly?: boolean;
    matches?: readonly number[];
    matchLength?: number;
    currentMatch?: number;
    placeholder?: string;
    suggestions?: string[];
  }>(),
  {
    language: "text",
    readonly: false,
    placeholder: "",
    suggestions: () => [],
  },
);

const emit = defineEmits<{
  "update:modelValue": [value: string];
  focus: [event: FocusEvent];
  blur: [event: FocusEvent];
}>();

const editor = ref<HTMLTextAreaElement | null>(null);
const highlightLayer = ref<HTMLDivElement | null>(null);
const lineNumbers = ref<HTMLDivElement | null>(null);
const suggestionIndex = ref(0);
const suggestionOpen = ref(false);
const lineCount = computed(() => Math.max(1, props.modelValue.split("\n").length));

function escapeHtml(value: string) {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function highlight(value: string) {
  const starts = props.matches ?? [];
  const length = props.matchLength ?? 0;
  let index = 0;
  function paint(start: number, end: number) {
    let html = "";
    while (index < starts.length && starts[index] < end && length > 0) {
      const from = Math.max(start, starts[index]);
      const to = Math.min(end, starts[index] + length);
      html += escapeHtml(value.slice(start, from));
      html += '<mark data-find-index="' + index + '">' + escapeHtml(value.slice(from, to)) + '</mark>';
      start = to;
      if (to < starts[index] + length) break;
      index++;
    }
    return html + escapeHtml(value.slice(start, end));
  }
  if (props.language === "text") return paint(0, value.length);
  const tokens = /("(?:\\.|[^"\\])*")|\b(true|false|null)\b|(-?\b\d+(?:\.\d+)?)|(\/\/.*$|#.*$)/gm;
  let html = "";
  let offset = 0;
  for (const token of value.matchAll(tokens)) {
    const start = token.index!;
    html += paint(offset, start);
    offset = start + token[0].length;
    const key = props.language === "json" && token[1] && /^\s*:/.test(value.slice(offset));
    const kind = key ? "key" : token[1] ? "string" : token[2] ? "boolean" : token[3] ? "number" : "comment";
    html += '<span class="code-token-' + kind + '">' + paint(start, offset) + '</span>';
  }
  return html + paint(offset, value.length);
}

const highlighted = computed(() => highlight(props.modelValue || "\n"));

watch([highlighted, () => props.currentMatch], () => {
  const layer = highlightLayer.value;
  const input = editor.value;
  if (!layer || !input) return;
  layer.querySelectorAll(".current-find").forEach(node => node.classList.remove("current-find"));
  if (!props.matches?.length) return;
  const active = layer.querySelectorAll('[data-find-index="' + props.currentMatch + '"]');
  active.forEach(node => node.classList.add("current-find"));
  const mark = active[0];
  if (!mark) return;
  const rect = mark.getBoundingClientRect();
  const view = layer.getBoundingClientRect();
  if (rect.top < view.top || rect.bottom > view.bottom) {
    input.scrollTop = layer.scrollTop + rect.top - view.top - view.height / 2;
  }
  if (rect.left < view.left || rect.right > view.right) {
    input.scrollLeft = layer.scrollLeft + rect.left - view.left - 20;
  }
}, { flush: "post" });

const currentSuggestionToken = computed(() => {
  const value = props.modelValue;
  const cursor = editor.value?.selectionStart ?? value.length;
  const before = value.slice(0, cursor);
  const match = before.match(/\{\{\s*([\w.-]*)$/);
  return match?.[1] ?? null;
});

const filteredSuggestions = computed(() => {
  const token = currentSuggestionToken.value;
  if (token === null) return [];
  const query = token.toLowerCase();
  return props.suggestions.filter((item) => item.toLowerCase().includes(query)).slice(0, 8);
});

function syncScroll(event: Event) {
  const target = event.currentTarget as HTMLTextAreaElement;
  if (highlightLayer.value) {
    highlightLayer.value.scrollTop = target.scrollTop;
    highlightLayer.value.scrollLeft = target.scrollLeft;
  }
  if (lineNumbers.value) lineNumbers.value.scrollTop = target.scrollTop;
}

function update(event: Event) {
  emit("update:modelValue", (event.target as HTMLTextAreaElement).value);
  void nextTick(() => {
    suggestionIndex.value = 0;
    suggestionOpen.value = filteredSuggestions.value.length > 0;
  });
}

function insertText(text: string, start: number, end: number) {
  const target = editor.value;
  if (!target) return;
  const value = target.value;
  target.value = `${value.slice(0, start)}${text}${value.slice(end)}`;
  target.setSelectionRange(start + text.length, start + text.length);
  emit("update:modelValue", target.value);
  suggestionOpen.value = false;
}

function chooseSuggestion(value: string) {
  const target = editor.value;
  if (!target) return;
  const cursor = target.selectionStart;
  const prefix = target.value.slice(0, cursor);
  const match = prefix.match(/\{\{\s*[\w.-]*$/);
  if (!match || match.index === undefined) return;
  insertText(`{{${value}}}`, match.index, cursor);
}

function onKeydown(event: KeyboardEvent) {
  if (props.readonly || event.ctrlKey || event.metaKey || event.altKey || event.isComposing) return;
  const target = editor.value;
  if (!target) return;
  if (suggestionOpen.value && event.key === "ArrowDown") {
    event.preventDefault();
    suggestionIndex.value = Math.min(suggestionIndex.value + 1, filteredSuggestions.value.length - 1);
    return;
  }
  if (suggestionOpen.value && event.key === "ArrowUp") {
    event.preventDefault();
    suggestionIndex.value = Math.max(suggestionIndex.value - 1, 0);
    return;
  }
  if (suggestionOpen.value && (event.key === "Enter" || event.key === "Tab")) {
    const suggestion = filteredSuggestions.value[suggestionIndex.value];
    if (suggestion) {
      event.preventDefault();
      chooseSuggestion(suggestion);
      return;
    }
  }
  if (event.key === "Tab") {
    event.preventDefault();
    insertText("  ", target.selectionStart, target.selectionEnd);
    return;
  }
  if (event.key !== "Enter") return;
  const before = target.value.slice(0, target.selectionStart);
  const indent = before.match(/(^|\n)([ \t]*)[^\n]*$/)?.[2] ?? "";
  const previous = before.trimEnd().slice(-1);
  const nextIndent = previous === "{" || previous === "[" ? `${indent}  ` : indent;
  event.preventDefault();
  insertText(`\n${nextIndent}`, target.selectionStart, target.selectionEnd);
}

watch(filteredSuggestions, (items) => {
  suggestionIndex.value = Math.min(suggestionIndex.value, Math.max(0, items.length - 1));
});

function focusEditor() {
  void nextTick(() => editor.value?.focus());
}

defineExpose({ editor, focusEditor });
</script>

<template>
  <div class="code-editor" :class="{ readonly }">
    <div
      ref="highlightLayer"
      class="code-editor-highlight"
      aria-hidden="true"
    >
      <pre v-html="highlighted"></pre>
    </div>
    <div ref="lineNumbers" class="code-editor-line-numbers" aria-hidden="true">
      <span v-for="line in lineCount" :key="line">{{ line }}</span>
    </div>
    <textarea
      ref="editor"
      class="code-editor-input"
      :value="modelValue"
      :readonly="readonly"
      :placeholder="placeholder"
      spellcheck="false"
      @input="update"
      @keydown="onKeydown"
      @scroll="syncScroll"
      @focus="emit('focus', $event)"
      @blur="emit('blur', $event)"
    ></textarea>
    <div v-if="suggestionOpen && filteredSuggestions.length" class="code-editor-suggestions">
      <button
        v-for="(suggestion, index) in filteredSuggestions"
        :key="suggestion"
        type="button"
        :class="{ active: index === suggestionIndex }"
        @mousedown.prevent="chooseSuggestion(suggestion)"
      >
        {{ suggestion }}
      </button>
    </div>
  </div>
</template>
