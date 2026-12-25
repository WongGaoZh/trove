import { expect, test } from "@playwright/test";

test("renders the empty workspace shell and its primary entry points", async ({ page }) => {
  await page.goto("/");

  await expect(page.getByText("Trove", { exact: true })).toBeVisible();
  await expect(page.getByText("Collections", { exact: true })).toBeVisible();
  await expect(page.getByTitle("打开工作区").first()).toBeVisible();
  await expect(page.getByTitle(/搜索/).first()).toBeVisible();
  await expect(page.getByText("打开一个包含")).toBeVisible();
});
