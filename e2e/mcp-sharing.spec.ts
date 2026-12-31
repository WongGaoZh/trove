import { expect, test } from "@playwright/test";

test("workspace sharing starts read-only and persists independent permissions", async ({ page }) => {
  await page.addInitScript(() => {
    const settings = {
      installed: true, version: "test", installed_version: "test",
      bundled_build: "abc123", installed_build: "def456", clients: [], shared: {}, workspaces: { legacy: "/legacy" },
      discovered: [{ name: "Example", path: "/example", active: true, available: true }],
    };
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        invoke: async (name: string, args: Record<string, unknown>) => {
          if (name === "save_mcp_workspaces") Object.assign(settings, args);
          if (name === "get_mcp_settings" || name === "save_mcp_workspaces") return settings;
          if (name === "get_recent_workspaces") return { workspaces: [] };
          return null;
        },
      },
    });
  });
  await page.goto("/");
  const open = async () => {
    await page.getByRole("button", { name: "设置", exact: true }).click();
  };
  await open();
  await expect(page.getByText(/已安装的 MCP 与当前应用内置构建不同/)).toBeVisible();
  const share = page.getByRole("checkbox", { name: /Example/ });
  await share.check();
  const edit = page.getByRole("checkbox", { name: "编辑" });
  const run = page.getByRole("checkbox", { name: "执行" });
  await expect(edit).not.toBeChecked();
  await expect(run).not.toBeChecked();
  await run.check();
  await page.getByRole("button", { name: "保存工作区访问设置" }).click();
  await expect(page.getByText("Workspace 访问设置已保存")).toBeVisible();
  await page.locator(".settings-card .modal-close").click();
  await open();
  await expect(share).toBeChecked();
  await expect(edit).not.toBeChecked();
  await expect(run).toBeChecked();
  await page.getByText(/高级设置 · 手动别名/).click();
  await expect(page.locator(".mcp-alias-input.alias")).toHaveValue("legacy");
});

test("MCP settings keeps a scrollable pane on short windows", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 500 });
  await page.addInitScript(() => {
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        invoke: async (name: string) => {
          if (name === "get_mcp_settings") {
            return {
              installed: true,
              version: "test",
              clients: Array.from({ length: 6 }, (_, index) => ({
                id: `client-${index}`,
                name: `Client ${index}`,
                detected: true,
                configured: false,
                needs_update: false,
                config_path: `/tmp/client-${index}.json`,
              })),
              shared: {},
              workspaces: {},
              discovered: Array.from({ length: 6 }, (_, index) => ({
                name: `Example ${index}`,
                path: `/example-${index}`,
                active: index === 0,
                available: true,
              })),
            };
          }
          return null;
        },
      },
    });
  });
  await page.goto("/");
  await page.getByRole("button", { name: "设置", exact: true }).click();

  const metrics = await page.locator(".settings-pane").evaluate((element) => ({
    clientHeight: element.clientHeight,
    scrollHeight: element.scrollHeight,
    overflowY: getComputedStyle(element).overflowY,
    cardHeight: document.querySelector<HTMLElement>(".settings-card")?.getBoundingClientRect().height,
    cardMaxHeight: getComputedStyle(document.querySelector<HTMLElement>(".settings-card")!).maxHeight,
    windowHeight: window.innerHeight,
  }));
  expect(metrics.overflowY).toBe("auto");
  expect(metrics.scrollHeight).toBeGreaterThan(metrics.clientHeight);
  await expect(page.getByText("保存工作区访问设置")).toBeInViewport();
  const scrollTop = await page.locator(".settings-pane").evaluate((element) => {
    element.scrollTop = element.scrollHeight;
    return element.scrollTop;
  });
  expect(scrollTop).toBeGreaterThan(0);
  await expect(page.locator(".settings-card .modal-close")).toBeInViewport();
  await page.getByRole("checkbox", { name: /Example 5/ }).check();
  page.once("dialog", dialog => dialog.dismiss());
  await page.keyboard.press("Escape");
  await expect(page.locator(".settings-card")).toBeVisible();
  await page.getByRole("button", { name: "快捷键", exact: true }).click();
  const modifier = await page.evaluate(() => /Windows/i.test(navigator.userAgent) ? "Control" : "Meta");
  await page.locator(".shortcut-key").first().press(modifier + "+f");
  await expect(page.getByText(/快捷键冲突/)).toBeVisible();
  await expect(page.getByRole("button", { name: "保存快捷键" })).toBeDisabled();
});
