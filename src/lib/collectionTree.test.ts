import { describe, expect, it } from "vitest";
import {
  collectionHasFolderPath,
  collectionHasRequestId,
  replaceCollectionEntry,
  type CollectionTreeItemLike,
} from "./collectionTree";

const items: CollectionTreeItemLike[] = [
  {
    kind: "request",
    id: "root-request",
    path: "root.yml",
    children: [],
  },
  {
    kind: "folder",
    path: "CDM",
    children: [
      {
        kind: "request",
        id: "CDM/查询表单模板",
        path: "CDM/查询表单模板.yml",
        children: [],
      },
      {
        kind: "folder",
        path: "CDM/nested",
        children: [],
      },
    ],
  },
];

describe("Collection tree lookups", () => {
  it("finds requests at the top level and inside folders", () => {
    expect(collectionHasRequestId(items, "root-request")).toBe(true);
    expect(collectionHasRequestId(items, "CDM/查询表单模板")).toBe(true);
    expect(collectionHasRequestId(items, "missing")).toBe(false);
  });

  it("finds folders by relative path", () => {
    expect(collectionHasFolderPath(items, "CDM")).toBe(true);
    expect(collectionHasFolderPath(items, "CDM/nested")).toBe(true);
    expect(collectionHasFolderPath(items, "missing")).toBe(false);
  });
});

describe("replaceCollectionEntry", () => {
  it("replaces only the matching collection and preserves order", () => {
    const collections = [
      { root: "/workspace/a", name: "A" },
      { root: "/workspace/b", name: "B" },
    ];
    const refreshed = { root: "/workspace/b", name: "B refreshed" };

    const next = replaceCollectionEntry(collections, refreshed);

    expect(next).toEqual([collections[0], refreshed]);
    expect(next[0]).toBe(collections[0]);
    expect(collections[1].name).toBe("B");
  });
});
