export interface NamedEnvironment {
  name: string;
}

export function selectWorkspaceEnvironment(
  available: NamedEnvironment[],
  preferred: string,
  legacyByCollection: Record<string, string>,
  activeCollectionRoot: string,
): string {
  const names = new Set(available.map((environment) => environment.name));
  const candidate =
    preferred ||
    (activeCollectionRoot ? legacyByCollection[activeCollectionRoot] : "") ||
    Object.values(legacyByCollection).find((name) => names.has(name)) ||
    "";
  return names.has(candidate) ? candidate : available[0]?.name ?? "";
}
