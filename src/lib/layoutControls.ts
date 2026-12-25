export type ResponseLayout = "vertical" | "horizontal";
export type PanelLayoutControl = "request" | "layout" | "response";

export const DEFAULT_RESPONSE_PANE_RATIO = 50;
export const MIN_RESPONSE_PANE_RATIO = 25;
export const MAX_RESPONSE_PANE_RATIO = 75;

export function clampResponsePaneRatio(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_RESPONSE_PANE_RATIO;
  return Math.min(MAX_RESPONSE_PANE_RATIO, Math.max(MIN_RESPONSE_PANE_RATIO, value));
}

export function responsePaneRatioStorageKey(layout: ResponseLayout): string {
  return `trove.responsePaneRatio.${layout}`;
}

export function panelLayoutControlTitle(
  control: PanelLayoutControl,
  collapsed: boolean,
  layout: ResponseLayout,
) {
  if (control === "request") return collapsed ? "展开请求区" : "折叠请求区";
  if (control === "response") return collapsed ? "展开响应区" : "折叠响应区";
  return layout === "vertical" ? "切换布局：上下 → 左右" : "切换布局：左右 → 上下";
}
