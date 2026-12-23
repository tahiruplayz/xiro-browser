// Typed wrapper around the commands exposed in src-tauri/src/commands.rs.
// Only the trusted chrome WebView can call these; web content has no IPC.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type TabStatus =
  | { kind: "ok" }
  | { kind: "error"; code: string }
  | { kind: "crashed"; reason: string };

export interface Tab {
  id: number;
  url: string;
  title: string;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  status: TabStatus;
  private: boolean;
  opener: number | null;
  blockedPopups: number;
}

export type EngineStatus =
  | { state: "starting" }
  | { state: "ready"; runtimeVersion: string }
  | { state: "failed"; message: string };

export interface Snapshot {
  engine: EngineStatus;
  tabs: Tab[];
  active: number | null;
}

export const api = {
  getState: () => invoke<Snapshot>("get_state"),
  newTab: (url?: string) => invoke<number>("new_tab", { url: url ?? null }),
  closeTab: (id: number) => invoke<void>("close_tab", { id }),
  activateTab: (id: number) => invoke<void>("activate_tab", { id }),
  cycleTab: (forward: boolean) => invoke<void>("cycle_tab", { forward }),
  navigate: (id: number, input: string) => invoke<void>("navigate", { id, input }),
  goBack: (id: number) => invoke<void>("go_back", { id }),
  goForward: (id: number) => invoke<void>("go_forward", { id }),
  reload: (id: number) => invoke<void>("reload", { id }),
  stop: (id: number) => invoke<void>("stop", { id }),
  focusContent: () => invoke<void>("focus_content"),
  setChromeHeight: (height: number) => invoke<void>("set_chrome_height", { height }),
  onState: (cb: (s: Snapshot) => void): Promise<UnlistenFn> =>
    listen<Snapshot>("browser://state", (e) => cb(e.payload)),
  onFocusAddress: (cb: () => void): Promise<UnlistenFn> =>
    listen("browser://focus-address", () => cb()),
};
