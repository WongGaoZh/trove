export interface CollectionLabelInput {
  name?: string | null;
  root: string;
}

function directoryName(root: string): string {
  const normalized = root.replace(/\\/g, "/").replace(/\/+$/, "");
  return normalized.slice(normalized.lastIndexOf("/") + 1);
}

export function collectionDisplayName(
  collection: CollectionLabelInput,
  collections: readonly CollectionLabelInput[],
): string {
  const baseName = collection.name?.trim() || directoryName(collection.root) || collection.root;
  const sameNameCount = collections.filter(
    (candidate) => (candidate.name?.trim() || directoryName(candidate.root)) === baseName,
  ).length;
  if (sameNameCount < 2) return baseName;

  const suffix = directoryName(collection.root) || collection.root;
  return `${baseName} · ${suffix}`;
}
