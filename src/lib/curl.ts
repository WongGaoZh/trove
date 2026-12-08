export interface CurlHeader {
  name: string;
  value: string;
  disabled: boolean;
}

export interface CurlRequestDraft {
  method: string;
  url: string;
  headers: readonly CurlHeader[];
  body: string;
}

/** Quote one argument for a POSIX shell without allowing its value to escape. */
function shellQuote(value: string): string {
  return `'${value.replace(/'/g, "'\"'\"'")}'`;
}

/** Build a single-line cURL command from the current request draft. */
export function buildCurlCommand(draft: CurlRequestDraft): string {
  const command = [
    "curl",
    "--request",
    draft.method.trim().toUpperCase(),
    "--url",
    shellQuote(draft.url),
  ];

  for (const header of draft.headers) {
    const name = header.name.trim();
    if (header.disabled || !name) continue;
    command.push("--header", shellQuote(`${name}: ${header.value}`));
  }

  if (draft.body) {
    command.push("--data", shellQuote(draft.body));
  }

  return command.join(" ");
}
