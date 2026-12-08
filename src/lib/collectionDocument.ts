import { parseDocument, type Document, type YAMLError } from "yaml";

export class CollectionDocumentError extends Error {
  readonly line: number;
  readonly column: number;

  constructor(message: string, line: number, column: number) {
    super(message);
    this.name = "CollectionDocumentError";
    this.line = line;
    this.column = column;
  }
}

export interface CollectionScriptInput {
  type: string;
  code: string;
}

function parse(source: string): Document {
  try {
    const document = parseDocument(source, { keepSourceTokens: true });
    if (document.errors.length > 0) {
      throw toCollectionDocumentError(document.errors[0]);
    }
    return document;
  } catch (error) {
    if (error instanceof CollectionDocumentError) {
      throw error;
    }
    throw new CollectionDocumentError(
      error instanceof Error ? error.message : String(error),
      1,
      1,
    );
  }
}

function toCollectionDocumentError(error: YAMLError): CollectionDocumentError {
  const position = error.linePos?.[0];
  return new CollectionDocumentError(
    error.message,
    position?.line ?? 1,
    position?.col ?? 1,
  );
}

/**
 * Rewrite only the collection-level `request.scripts` block.
 *
 * The document API keeps unrelated collection fields and comments in place.
 * The returned text is only produced after the source and result both parse
 * cleanly; callers must not write the original source when this throws.
 */
export function updateCollectionScripts(
  source: string,
  scripts: CollectionScriptInput[],
): string {
  const document = parse(source);
  if (scripts.length === 0) {
    document.deleteIn(["request", "scripts"]);
  } else {
    document.setIn(["request", "scripts"], scripts);
  }
  const output = document.toString({ lineWidth: 0, minContentWidth: 0 });
  parse(output);
  return output;
}
