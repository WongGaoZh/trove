import { expect, test } from "@playwright/test";

const desktopPlatforms = [
  { name: "Windows", modifier: "Control", userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0.0.0 Safari/537.36" },
  { name: "macOS", modifier: "Meta", userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/130.0.0.0 Safari/537.36" },
];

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
    items.push({ id: "", name: "Folder", kind: "folder", path: "Folder", method: "", status: "", url: "", children: [] });
    const callbacks: Array<(event: unknown) => void> = [];
    let execution = 0;
    let savedSource = "";
    Object.assign(window, { __TAURI_INTERNALS__: {
      transformCallback: (handler: (event: unknown) => void) => callbacks.push(handler) - 1,
      invoke: async (name: string, args: Record<string, unknown>) => {
        if (name === "plugin:event|listen" && args.event === "execution-event") execution = Number(args.handler);
        if (name === "save_recent_workspace") {
          sessionStorage.setItem("recent", JSON.stringify({ workspaces: [{ ...args, active_tab: args.activeTab }] }));
          return null;
        }
        if (name === "get_recent_workspaces") return JSON.parse(sessionStorage.getItem("recent") ?? "null") ?? recent;
        if (name === "open_collection") return { root, name: "Demo", collections: [collection], failures: [], environments: [], environment_conflicts: [] };
        if (name === "get_request") return { ...items.find(item => item.id === args.requestId), source: "info:\n  name: demo\nhttp:\n  method: GET\n  url: https://example.test\n", hash: "initial", headers: [], own_headers: [], variables: [], own_variables: [], scripts: [], params: [], raw: { runtime: { assertions: ["status >= 200"] } } };
        if (name === "get_item_source") return { source: null };
        if (name === "rename_item") {
          const folder = items.find(item => item.path === args.sourcePath)!;
          folder.path = folder.name = String(args.name);
          return {};
        }
        if (name === "rename_request") {
          const item = items.find(entry => entry.id === args.requestId)!;
          document.body.dataset.renames = String(Number(document.body.dataset.renames ?? 0) + 1);
          item.name = item.id = String(args.name);
          item.path = root + "/" + item.id + ".yml";
          return { requestId: item.id };
        }
        if (name === "reload_collection") return collection;
        if (name === "get_variables") return [];
        if (name === "plugin:dialog|save") return "/mock/response.json";
        if (name === "write_response_file" || name === "write_text_file") {
          document.body.dataset.download = JSON.stringify({ name, ...args });
        }
        if (name === "save_request") {
          if (!String(args.source).includes("example.test/submitted")) {
            throw { code: "conflict", message: "opaque" };
          }
          savedSource = String(args.source);
          await new Promise(resolve => window.addEventListener("finish-save", resolve, { once: true }));
          return { hash: "saved" };
        }
        if (name === "refresh_request") {
          return { ...items.find(item => item.id === args.requestId), url: "https://example.test/submitted",
            source: savedSource, hash: "saved", headers: [], own_headers: [], variables: [],
            own_variables: [], scripts: [], params: [], raw: {} };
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

test("secondary request panels stay accessible in a narrow workbench", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 700 });
  const panels = page.getByRole("combobox", { name: "更多请求面板" });
  await expect(panels).toBeInViewport();
  await panels.selectOption("yaml");
  await expect(panels).toHaveValue("yaml");
  await page.locator(".subtabs").getByText("Params", { exact: true }).click();
  await expect(panels).toHaveValue("");
  await expect(page.getByRole("button", { name: "更多响应操作" })).toContainText("200");
  await page.getByTitle("切换深色主题").click();
  await expect(page.locator(".url-input")).toHaveCSS("color", "rgba(0, 0, 0, 0)");
  await page.locator(".url-input").focus();
  await expect(page.locator(".url-highlight")).toBeHidden();
  await expect(page.locator(".url-input")).not.toHaveCSS("color", "rgba(0, 0, 0, 0)");
});

test("editing a request body keeps the response and draft when switching panels", async ({ page }) => {
  const body = page.locator(".subtabs .subtab").filter({ hasText: "Body" });
  await body.click();
  await page.locator(".request-editor .panel-header select").selectOption("json");
  const editor = page.locator(".body-code-editor textarea");
  await editor.fill('{"id":9007199254740993}');
  await page.getByRole("button", { name: "Format JSON" }).click();
  await page.locator(".subtabs .subtab").filter({ hasText: "Headers" }).click();
  await body.click();
  await expect(editor).toHaveValue(/"id": 9007199254740993/);
  await expect(page.locator(".response-code-editor textarea")).toHaveValue(/9007199254740993/);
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

for (const platform of desktopPlatforms) {
  test.describe(platform.name, () => {
    test.use({ userAgent: platform.userAgent });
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
      await page.keyboard.press(platform.modifier + "+f");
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
  });
}

test("a save conflict preserves the draft and last response", async ({ page }) => {
  const url = page.locator(".url-input");
  await url.fill("https://example.test/unsaved");
  await page.locator(".save-icon").click();
  await expect(page.getByText(/磁盘文件已变化/)).toBeVisible();
  await expect(url).toHaveValue("https://example.test/unsaved");
  await expect(page.locator(".save-icon")).toBeEnabled();
  await expect(page.locator(".response-code-editor textarea")).toHaveValue(/9007199254740993/);
});

test("typing during a save keeps later edits dirty", async ({ page }) => {
  const url = page.locator(".url-input");
  const save = page.locator(".save-icon");
  await url.fill("https://example.test/submitted");
  await save.click();
  await expect(save).toBeDisabled();
  await url.fill("https://example.test/later");
  await page.evaluate(() => window.dispatchEvent(new Event("finish-save")));
  await expect(save).toBeEnabled();
  await expect(url).toHaveValue("https://example.test/later");
  await expect(page.locator(".response-code-editor textarea")).toHaveValue(/9007199254740993/);
});

for (const platform of desktopPlatforms) {
  test.describe(platform.name, () => {
    test.use({ userAgent: platform.userAgent });
    test("Overview opens on demand, restores and closes independently", async ({ page }) => {
      const overview = page.locator(".collection-tab");
      await expect(overview).toHaveCount(0);
      await page.locator(".tree-row").filter({ hasText: "Demo" }).first().click();
      await expect(overview).toHaveAttribute("aria-selected", "true");
      await page.reload();
      await expect(overview).toHaveAttribute("aria-selected", "true");
      await page.keyboard.press(platform.modifier + "+w");
      await expect(overview).toHaveCount(0);
      await expect(page.locator("[data-tab-key]")).toHaveCount(2);
      await page.getByTitle("关闭请求").first().click();
      await page.getByTitle("关闭请求").click();
      const welcome = page.getByText("从左侧选择一个请求开始。");
      await expect(welcome).toBeVisible();
      await expect.poll(() => page.evaluate(() =>
        JSON.parse(sessionStorage.getItem("recent") ?? "{}").workspaces?.[0].tabs
      )).toEqual([]);
      await page.reload();
      await expect(welcome).toBeVisible();
      await page.locator(".tree-row.collection").click();
      await page.getByTitle("关闭集合概览").click();
      await expect(welcome).toBeVisible();
    });
  });
}

test("inline rename selects the name, cancels and submits once", async ({ page }) => {
  const row = page.locator('.tree-row[title="one"]');
  const input = page.getByRole("textbox", { name: "重命名请求" });
  const start = async () => {
    await row.click({ button: "right" });
    await page.getByText("重命名…", { exact: true }).click();
    await expect(input).toBeFocused({ timeout: 2000 });
  };
  await start();
  expect(await input.evaluate((el: HTMLInputElement) => el.value.slice(el.selectionStart!, el.selectionEnd!))).toBe("one");
  await input.fill("取消");
  await input.press("Escape");
  await expect(row).toBeVisible();
  await start();
  await input.fill("优惠券列表");
  await input.dispatchEvent("keydown", { key: "Enter", isComposing: true });
  await expect(input).toBeFocused();
  await input.press("Enter");
  await expect(page.locator('.tree-row[title="优惠券列表"]')).toBeVisible();
  await expect(page.locator("body")).toHaveAttribute("data-renames", "1");
});

test("inline folder rename ignores whitespace and saves on blur", async ({ page }) => {
  const row = page.locator('.tree-row[title="Folder"]');
  const input = page.getByRole("textbox", { name: "重命名文件夹" });
  for (const name of ["   ", "新目录"]) {
    await row.click({ button: "right" });
    await page.getByText("重命名…", { exact: true }).click();
    await expect(input).toHaveValue("Folder");
    await input.fill(name);
    await input.blur();
    await expect(input).toHaveCount(0);
  }
  await expect(page.locator('.tree-row[title="新目录"]')).toBeVisible();
});
