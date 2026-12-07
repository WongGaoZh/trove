export interface OpenCollectionHeader {
  name: string;
  value: string;
  disabled?: boolean;
}

export interface OpenCollectionParam {
  name: string;
  value: string;
  type: "query" | "path";
  disabled?: boolean;
}

export type OpenCollectionAuth =
  | { type: "basic"; username?: string; password?: string }
  | { type: "bearer"; token?: string }
  | "inherit";

export interface OpenCollectionVariable {
  name: string;
  value?: string;
  description?: string;
  disabled?: boolean;
  secret?: boolean;
}

export interface OpenCollectionScript {
  type: "before-request" | "after-response";
  code: string;
}

export interface OpenCollectionRequestDefaults {
  auth?: OpenCollectionAuth;
  variables?: OpenCollectionVariable[];
  scripts?: OpenCollectionScript[];
}

export interface OpenCollectionRequest {
  info: { name: string; type: "http"; description?: string };
  http: {
    method: string;
    url: string;
    headers?: OpenCollectionHeader[];
    params?: OpenCollectionParam[];
    body?: { type: "json" | "text" | "xml" | "sparql"; data: string };
    auth?: OpenCollectionAuth;
  };
  runtime?: { scripts?: OpenCollectionScript[] };
}

export interface OpenCollectionFolder {
  info: { name: string; type: "folder"; description?: string };
  request?: OpenCollectionRequestDefaults;
  items: OpenCollectionItem[];
}

export type OpenCollectionItem = OpenCollectionFolder | OpenCollectionRequest;

export interface OpenCollectionDocument {
  opencollection: "1.0.0";
  info: { name: string; summary?: string };
  bundled: true;
  items: OpenCollectionItem[];
  config?: {
    environments?: Array<{
      name: string;
      description?: string;
      variables?: OpenCollectionVariable[];
    }>;
  };
  request?: OpenCollectionRequestDefaults;
}
