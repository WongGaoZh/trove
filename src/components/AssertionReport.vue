<script setup lang="ts">
import type { AssertionResult } from "../lib/assertions";
defineProps<{ results: AssertionResult[]; received: boolean }>();
</script>

<template>
  <div v-if="results.length" class="assertion-results">
    <strong>通过 {{ results.filter(row => row.passed).length }} / {{ results.length }}</strong>
    <div v-for="(row, index) in results" :key="index" class="assertion-result" :class="row.passed ? 'passed' : 'failed'">
      <span>{{ row.passed ? '✓' : '×' }}</span>
      <code>{{ row.expression }}</code>
      <span>{{ row.message }}</span>
    </div>
  </div>
  <div v-else class="panel-empty">{{ received ? "本次响应没有断言结果。可在 Assert 中添加断言后发送。" : "发送请求后，这里会显示断言结果。" }}</div>
</template>
