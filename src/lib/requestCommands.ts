import { invoke } from "@tauri-apps/api/core";
import type { RequestDraftInput, SaveResponse, SendResponse } from "./contract";

export function saveRequest(args: {
  collectionRoot: string;
  requestId: string;
  source: string;
  expectedHash: string | null;
}) {
  return invoke<SaveResponse>("save_request", args);
}

export function sendRequest(args: {
  collectionRoot: string;
  draft: RequestDraftInput;
  environment: string;
}) {
  return invoke<SendResponse>("send_request", args);
}
