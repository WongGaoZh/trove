import { expect, test } from "@playwright/test";

test.beforeEach(async ({ page }) => {
  page.on("pageerror", error => { throw error; });
  await page.addInitScript(() => {
    const root = "/demo";
    const items = ["one", "two"].map(id => ({
      id, kind: "request", name: id, path: root + "/" + id + ".yml", method: "GET",
      url: "{{base}}/items", status: "ready", children: [],
    }));
    const collection = { root, name: "Demo", items, scripts: [], headers: [], variables: [], diagnostics: [], environments: [], source: "", hash: "" };
    const recent = { workspaces: [{ path: root, environments: {}, tabs: items.map(item => ({ collection_root: root, request_id: item.id })), active_tab: 0 }] };
    const callbacks: Array<(event: unknown) => void> = [];
    let execution = 0;
    Object.assign(window, { __TAURI_INTERNALS__: {
      transformCallback: (handler: (event: unknown) => void) => callbacks.push(handler) - 1,
      invoke: async (name: string, args: Record<string, unknown>) => {
        if (name === "plugin:event|listen" && args.event === "execution-event") execution = Number(args.handler);
        if (name.includes("recent_workspace")) return recent;
        if (name === "open_collection") return { root, name: "Demo", collections: [collection], failures: [], environments: [], environment_conflicts: [] };
        if (name === "get_request") return { ...items.find(item => item.id === args.requestId), source: "", hash: "", headers: [], own_headers: [], variables: [], own_variables: [], scripts: [], params: [], raw: { runtime: { assertions: ["status >= 200"] } } };
        if (name === "get_variables") return [];
        if (name === "plugin:dialog|save") return "/mock/response.json";
        if (name === "write_response_file" || name === "write_text_file") {
          document.body.dataset.download = JSON.stringify({ name, ...args });
        }
        if (name === "send_request") {
          const body = JSON.stringify(Array.from({ length: 130 }, (_, i) => ({ name: i % 100 ? "value" : "needle" })))
            .replace('{"name"', '{"orderId":9007199254740993,"name"');
          callbacks[execution]({ payload: { execution_id: 1, status: "finished", logs: [], response: { status: 200, headers: [["content-type", "application/json"]], body, original_bytes: body.length, duration_ms: 2, download_id: "download-fixture" } } });
          return { execution_id: 1 };
        }
        return null;
      },
    } });
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Send", exact: true }).click({ timeout: 15000 });
});

test("response Tests shows the actual assertion report", async ({ page }) => {
  await page.locator(".response-tab").filter({ hasText: "Tests" }).click();
  await expect(page.locator(".response-pane .assertion-result.passed")).toContainText("status >= 200");
});

test("JSON tree retains the exact order ID and field name", async ({ page }) => {
  await page.getByTitle("显示 JSON 树").click();
  await expect(page.locator(".json-tree-leaf").filter({ hasText: "orderId" })).toContainText("9007199254740993");
});

test("downloads the captured response by ID instead of saving the preview", async ({ page }) => {
  await page.getByTitle("下载响应").click();
  await expect(page.locator("body")).toHaveAttribute("data-download", /"downloadId":"download-fixture"/);
});

test("narrow split retains tabs, toolbar actions and the collapse toggle", async ({ page }) => {
  await page.setViewportSize({ width: 940, height: 660 });
  await page.getByRole("button", { name: /切换布局/ }).click();
  await expect(page.locator(".response-tab").first()).toBeInViewport();
  await page.getByRole("button", { name: "更多响应操作" }).click({ timeout: 2000 });
  await expect(page.getByTitle("下载响应")).toBeInViewport();
  await page.getByTitle("显示 JSON 树").click();
  await page.getByText("全部折叠", { exact: true }).filter({ visible: true }).first().click();
  await expect(page.locator(".json-tree-view details[open]")).toHaveCount(0);
  await page.getByRole("button", { name: "折叠响应区" }).click();
  await page.getByRole("button", { name: "展开响应区" }).click({ timeout: 2000 });
});

test("close right and reopen the saved request", async ({ page }) => {
  const tabs = page.locator(".request-tab[data-tab-key]");
  await tabs.first().click({ button: "right" });
  await page.getByText("关闭右侧", { exact: true }).click();
  await expect(tabs).toHaveCount(1);
  await tabs.first().click({ button: "right" });
  await page.getByText("重新打开已关闭的请求", { exact: true }).click();
  await expect(tabs).toHaveCount(2);
});

test("drag, search and restore the response editor", async ({ page }) => {
  const editor = page.locator(".response-code-editor textarea");
  const handle = page.locator('[role="separator"][title*="请求区"]');
  const start = await handle.boundingBox();
  if (!start) throw Error("missing separator");
  const height = await editor.evaluate(el => el.clientHeight);
  await page.mouse.move(start.x + 30, start.y + 2);
  await page.mouse.down();
  await page.mouse.move(start.x + 30, start.y - 60, { steps: 4 });
  await page.mouse.up();
  await expect.poll(() => editor.evaluate(el => el.clientHeight)).toBeGreaterThan(height + 25);
  await editor.focus();
  await editor.evaluate(el => { el.scrollTop = 320; });
  await expect.poll(() => editor.evaluate(el => el.scrollTop)).toBe(320);
  await page.keyboard.press("Meta+f");
  const find = page.locator(".response-find-bar input");
  await find.fill("needle", { timeout: 3000 });
  await expect(page.locator(".response-code-editor mark")).toHaveCount(2);
  await expect(page.locator(".response-code-editor .code-editor-line-numbers")).toBeVisible();
  await find.press("Enter");
  await expect.poll(() => editor.evaluate(el => el.scrollTop)).toBeGreaterThan(500);
  await find.press("Escape");
  await expect.poll(() => editor.evaluate(el => el.scrollTop)).toBe(320);
  await expect(page.locator(".url-variable")).toHaveText("{{base}}");
});
