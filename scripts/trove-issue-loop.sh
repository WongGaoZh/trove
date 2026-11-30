#!/bin/zsh
# Trove issue 循环：从 docs/loops.md 提取提示词，按间隔调用 codex exec。
# 用法：scripts/trove-issue-loop.sh [间隔秒数，默认 1800] [单轮超时秒数，默认 900]
set -u
set -o pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO" || exit 1
LOG="$REPO/.git/trove-loop/issue.log"
INTERVAL="${1:-1800}"
ROUND_TIMEOUT="${2:-900}"
mkdir -p "$(dirname "$LOG")"

for bin in codex gh timeout tee; do
  command -v "$bin" >/dev/null || { echo "[$(date '+%F %T')] 找不到 $bin" >> "$LOG"; exit 1; }
done

PROMPT="$(awk '
  /^## 一、issue 循环/ {in_section=1; next}
  in_section && /^````text$/ {in_block=1; next}
  in_block && /^````$/ {exit}
  in_block {print}
' docs/loops.md)"

if [[ -z "$PROMPT" ]]; then
  echo "[$(date '+%F %T')] 无法从 docs/loops.md 提取 issue 提示词" >> "$LOG"
  exit 1
fi

echo "[$(date '+%F %T')] issue 循环启动，间隔 ${INTERVAL}s，单轮超时 ${ROUND_TIMEOUT}s" | tee -a "$LOG"

while true; do
  ts="$(date '+%F %T')"
  if ! n1=$(gh issue list -R WongGaoZh/trove --state open --label needs-triage --limit 100 --json number --jq 'length' 2>>"$LOG"); then
    echo "[$ts] gh 读取 needs-triage 失败，跳过本轮" | tee -a "$LOG"
    sleep "$INTERVAL"; continue
  fi
  if ! n2=$(gh issue list -R WongGaoZh/trove --state open --label ready-for-agent --limit 100 --json number --jq 'length' 2>>"$LOG"); then
    echo "[$ts] gh 读取 ready-for-agent 失败，跳过本轮" | tee -a "$LOG"
    sleep "$INTERVAL"; continue
  fi

  if [[ "$n1" == "0" && "$n2" == "0" ]]; then
    echo "[$ts] 无候选 issue，跳过本轮" >> "$LOG"
  else
    echo "[$ts] 开始本轮（needs-triage=$n1 ready-for-agent=$n2）" | tee -a "$LOG"
    timeout "$ROUND_TIMEOUT" codex exec \
      --ignore-user-config \
      --disable multi_agent \
      --disable multi_agent_v2 \
      -m gpt-6-luna \
      -c model_reasoning_effort="medium" \
      --sandbox workspace-write \
      -c sandbox_workspace_write.network_access=true \
      "$PROMPT" 2>&1 | tee -a "$LOG"
    rc=$?
    echo "[$ts] 本轮结束，退出码 $rc" | tee -a "$LOG"
  fi
  sleep "$INTERVAL"
done
