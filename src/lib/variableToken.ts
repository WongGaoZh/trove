export interface VariableToken {
  name: string;
  start: number;
  end: number;
}

const TOKEN_PATTERN = /\{\{([^{}]*)\}\}/g;

/**
 * Return the `{{variable}}` token that contains the given character offset.
 *
 * The end offset is exclusive, so pointers just after the closing braces do not
 * match. Empty spacing such as `{{ }}` is not a variable.
 */
export function variableTokenAt(text: string, offset: number): VariableToken | null {
  if (offset < 0 || offset >= text.length) return null;
  TOKEN_PATTERN.lastIndex = 0;
  for (let match = TOKEN_PATTERN.exec(text); match; match = TOKEN_PATTERN.exec(text)) {
    const start = match.index;
    const end = start + match[0].length;
    if (offset < start || offset >= end) continue;
    const name = match[1].trim();
    return name ? { name, start, end } : null;
  }
  return null;
}
