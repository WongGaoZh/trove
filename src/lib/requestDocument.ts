import { parseDocument, type Document, type YAMLError } from "yaml";

export class RequestDocumentError extends Error {
  readonly line: number;
  readonly column: number;

  constructor(message: string, line: number, column: number) {
    super(message);
    this.name = "RequestDocumentError";
    this.line = line;
    this.column = column;
  }
}

function parse(source: string): Document {
  try {
    const document = parseDocument(source, { keepSourceTokens: true });
    if (document.errors.length > 0) {
      throw toRequestDocumentError(document.errors[0]);
    }
    return document;
  } catch (error) {
    if (error instanceof RequestDocumentError) {
      throw error;
    }
    throw new RequestDocumentError(
      error instanceof Error ? error.message : String(error),
      1,
      1,
    );
  }
}

function toRequestDocumentError(error: YAMLError): RequestDocumentError {
  const position = error.linePos?.[0];
  return new RequestDocumentError(
    error.message,
    position?.line ?? 1,
    position?.col ?? 1,
  );
}

/**
 * Update a request name through the YAML Document API.
 *
 * The returned text is only produced after the source and the result both
 * parse cleanly. Callers must not write the original source when this throws.
 */
export function updateRequestName(source: string, name: string): string {
  const document = parse(source);
  document.setIn(["info", "name"], name);
  const output = document.toString({ lineWidth: 0, minContentWidth: 0 });

  // Never return text that the same parser cannot read back.
  parse(output);
  return output;
}
