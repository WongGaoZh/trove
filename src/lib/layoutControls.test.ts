import { describe, expect, it } from "vitest";
import {
  DEFAULT_RESPONSE_PANE_RATIO,
  MAX_RESPONSE_PANE_RATIO,
  MIN_RESPONSE_PANE_RATIO,
  panelLayoutControlTitle,
  responsePaneRatioStorageKey,
  clampResponsePaneRatio,
} from "./layoutControls";

describe("panel layout control titles", () => {
  it("describes request and response collapse actions", () => {
    expect(panelLayoutControlTitle("request", false, "vertical")).toBe("折叠请求区");
    expect(panelLayoutControlTitle("request", true, "vertical")).toBe("展开请求区");
    expect(panelLayoutControlTitle("response", false, "vertical")).toBe("折叠响应区");
    expect(panelLayoutControlTitle("response", true, "vertical")).toBe("展开响应区");
  });

  it("explains the layout direction that the control will switch to", () => {
    expect(panelLayoutControlTitle("layout", false, "vertical")).toBe("切换布局：上下 → 左右");
    expect(panelLayoutControlTitle("layout", false, "horizontal")).toBe("切换布局：左右 → 上下");
  });

  it("keeps response pane ratios within a readable range", () => {
    expect(DEFAULT_RESPONSE_PANE_RATIO).toBe(50);
    expect(clampResponsePaneRatio(10)).toBe(MIN_RESPONSE_PANE_RATIO);
    expect(clampResponsePaneRatio(90)).toBe(MAX_RESPONSE_PANE_RATIO);
    expect(clampResponsePaneRatio(Number.NaN)).toBe(DEFAULT_RESPONSE_PANE_RATIO);
  });

  it("stores vertical and horizontal pane ratios independently", () => {
    expect(responsePaneRatioStorageKey("vertical")).toBe("trove.responsePaneRatio.vertical");
    expect(responsePaneRatioStorageKey("horizontal")).toBe("trove.responsePaneRatio.horizontal");
  });
});
