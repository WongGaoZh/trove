export function moveWorkspaceMember<T>(
  members: T[],
  index: number,
  delta: -1 | 1,
): T[] {
  const next = index + delta;
  if (index < 0 || index >= members.length || next < 0 || next >= members.length) {
    return [...members];
  }
  const result = [...members];
  [result[index], result[next]] = [result[next], result[index]];
  return result;
}
