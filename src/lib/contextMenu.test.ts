import { describe, expect, it } from "vitest";
import {
  buildContextMenu,
  itemParentPath,
  itemAbsolutePath,
  pathIsWithin,
  parentDirectory,
  toNativeDesktopPath,

} from "./contextMenu";

describe("context menu model", () => {
  it("supports closing tabs to the right and reopening closed requests", () => {
    expect(buildContextMenu("tab").map(item => item.id)).toEqual(expect.arrayContaining(["close-right", "reopen"]));
  });
  it("offers request actions without intercepting creation actions for folders", () => {
    expect(buildContextMenu("request").map((item) => item.id)).toEqual([
      "send",
      "reveal",
      "copy-path",
      "copy-curl",
      "copy",
      "generate-code",
      "open-terminal",
      "info",
      "settings",
      "reload",
      "separator",
      "clone",
      "rename",
      "delete",
      "separator-2",
      "close-tab",
    ]);
    expect(buildContextMenu("folder").map((item) => item.id)).toEqual([
      "new-request",
      "new-folder",
      "run",
      "copy",
      "paste",
      "toggle",
      "folder-settings",
      "reveal",
      "open-terminal",
      "reload-collection",
      "separator",
      "rename",
      "delete",
    ]);
    expect(buildContextMenu("collection").map((item) => item.id)).toEqual([
      "new-request",
      "new-folder",
      "run",
      "paste",
      "import-postman",
      "import-postman-native-git-v3",
      "export-postman",
      "reveal",
      "open-terminal",
      "reload-collection",
    ]);
  });

  it("derives parent and absolute paths from collection-relative tree entries", () => {
    expect(itemParentPath("folder", "dealers/north")).toBe("dealers/north");
    expect(itemParentPath("request", "dealers/list.yml")).toBe("dealers");
    expect(itemAbsolutePath("/tmp/demo", "folder", "dealers")).toBe(
      "/tmp/demo/dealers",
    );
    expect(itemAbsolutePath("/tmp/demo", "request", "/tmp/demo/dealers/list.yml")).toBe(
      "/tmp/demo/dealers/list.yml",
    );
  });

  it("accepts a path only when it stays inside the collection root", () => {
    expect(pathIsWithin("/tmp/demo", "/tmp/demo/dealers/list.yml")).toBe(true);
    expect(pathIsWithin("/tmp/demo", "/tmp/demo-other/list.yml")).toBe(false);
    expect(pathIsWithin("/tmp/demo", "/tmp/demo/../outside.yml")).toBe(false);
  });
});

describe("Windows paths", () => {
  it("keeps absolute request paths and drive roots intact", () => {
    expect(itemAbsolutePath("C:\\work", "request", "C:\\work\\中文 & spaces\\request.yml"))
      .toBe("C:/work/中文 & spaces/request.yml");
    expect(parentDirectory("C:\\request.yml")).toBe("C:/");
    expect(parentDirectory("C:\\work\\中文 & spaces\\request.yml")).toBe("C:/work/中文 & spaces");
  });
});

it("offers terminal access for a selected collection or folder on Windows", () => {
  for (const target of ["collection", "folder"] as const) {
    expect(buildContextMenu(target, true).map(item => item.id)).toContain("open-terminal");
    expect(buildContextMenu(target, true).find(item => item.id === "reveal")?.label).toContain("资源管理器");
  }
});

describe("native desktop paths", () => {
  it("converts Windows paths with exactly one separator per segment", () => {
    expect(toNativeDesktopPath("//?/C:/中文 & spaces", true)).toBe("\\\\?\\C:\\中文 & spaces");
    expect(toNativeDesktopPath("//?/UNC/server/share/file.yml", true)).toBe("\\\\?\\UNC\\server\\share\\file.yml");
    expect(toNativeDesktopPath("C:/work/file.yml", true)).toBe("C:\\work\\file.yml");
    expect(toNativeDesktopPath("//server/share/file.yml", true)).toBe("\\\\server\\share\\file.yml");
    expect(toNativeDesktopPath("/tmp/file.yml", false)).toBe("/tmp/file.yml");
  });
});
