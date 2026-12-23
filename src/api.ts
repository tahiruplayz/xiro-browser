// IPC with the engine. Only XIRO's own UI can use it; web pages have none.

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { Command, Query, QueryResults } from "./types";

export function command<T = null>(command: Command): Promise<T> {
  return invoke<T>("browser_command", { command });
}

export function query<Q extends Query>(query: Q): Promise<QueryResults[Q["type"]]> {
  return invoke<QueryResults[Q["type"]]>("browser_query", { query });
}

/** Events sent to this WebView only (the engine addresses them by label). */
export function listen<T>(event: string, handler: (payload: T) => void): Promise<() => void> {
  return getCurrentWebview().listen<T>(event, (e) => handler(e.payload));
}

export const webviewLabel: string = getCurrentWebview().label;

/** Runs a command and ignores a failure after logging it. */
export function run(c: Command): void {
  command(c).catch((e) => console.error(c.type, e));
}
