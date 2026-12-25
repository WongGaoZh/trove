export interface CollectionTreeItemLike {
  kind: string;
  id?: string | null;
  path: string;
  children: readonly CollectionTreeItemLike[];
}

export function collectionHasRequestId(
  items: readonly CollectionTreeItemLike[],
  requestId: string,
): boolean {
  return items.some(
    (item) =>
      (item.kind === "request" && item.id === requestId) ||
      collectionHasRequestId(item.children, requestId),
  );
}

export function collectionHasFolderPath(
  items: readonly CollectionTreeItemLike[],
  path: string,
): boolean {
  return items.some(
    (item) =>
      (item.kind === "folder" && item.path === path) ||
      collectionHasFolderPath(item.children, path),
  );
}

export function replaceCollectionEntry<T extends { root: string }>(
  collections: readonly T[],
  refreshed: T,
): T[] {
  return collections.map((collection) =>
    collection.root === refreshed.root ? refreshed : collection,
  );
}
