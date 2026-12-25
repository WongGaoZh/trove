import { expect, test } from "@playwright/test";

test("response viewer fills the available response height", async ({ page }) => {
  await page.goto("/");

  const metrics = await page.evaluate(() => {
    const fixture = document.createElement("div");
    fixture.id = "response-layout-fixture";
    fixture.style.cssText =
      "position:fixed;inset:0 auto auto 0;width:420px;height:420px;display:flex;flex-direction:column;";
    fixture.innerHTML = `
      <div class="response-content" style="height:100%">
        <div class="response-tab-content">
          <div class="code-editor response-code-editor">
            <div class="code-editor-highlight"><pre>{}</pre></div>
            <div class="code-editor-line-numbers"><span>1</span></div>
            <textarea class="code-editor-input" readonly>{}</textarea>
          </div>
        </div>
      </div>
    `;
    document.body.append(fixture);

    const responseContent = fixture.querySelector<HTMLElement>(".response-content");
    const tabContent = fixture.querySelector<HTMLElement>(".response-tab-content");
    const editor = fixture.querySelector<HTMLElement>(".response-code-editor");
    if (!responseContent || !tabContent || !editor) {
      throw new Error("response layout fixture did not mount");
    }

    const responseContentStyle = getComputedStyle(responseContent);
    const tabContentStyle = getComputedStyle(tabContent);
    const editorStyle = getComputedStyle(editor);

    return {
      responseContentDisplay: responseContentStyle.display,
      responseContentDirection: responseContentStyle.flexDirection,
      tabContentFlexGrow: tabContentStyle.flexGrow,
      tabContentMinHeight: tabContentStyle.minHeight,
      editorFlexGrow: editorStyle.flexGrow,
      editorMinHeight: editorStyle.minHeight,
      editorHeight: editor.getBoundingClientRect().height,
    };
  });

  expect(metrics.responseContentDisplay).toBe("flex");
  expect(metrics.responseContentDirection).toBe("column");
  expect(metrics.tabContentFlexGrow).toBe("1");
  expect(metrics.tabContentMinHeight).toBe("0px");
  expect(metrics.editorFlexGrow).toBe("1");
  expect(metrics.editorMinHeight).toBe("0px");
  expect(metrics.editorHeight).toBeGreaterThan(380);
});
