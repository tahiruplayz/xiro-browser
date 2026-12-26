// The UI protocol. Mirrors `xiro_core::protocol` and the engine's `Snapshot`.

export type TabId = number;
export type GroupId = number;
export type WindowTheme = "system" | "light" | "dark";

export type GroupColor = "red" | "orange" | "yellow" | "green" | "cyan" | "blue" | "purple" | "grey";

export const GROUP_COLORS: Record<GroupColor, string> = {
  red: "#e52e3b",
  orange: "#f97316",
  yellow: "#eab308",
  green: "#22c55e",
  cyan: "#06b6d4",
  blue: "#3b82f6",
  purple: "#a855f7",
  grey: "#94a3b8",
};

export type PermissionKind =
  | "microphone"
  | "camera"
  | "location"
  | "notifications"
  | "sensors"
  | "clipboard"
  | "automaticDownloads"
  | "fileAccess"
  | "autoplay"
  | "localFonts"
  | "midi"
  | "windowManagement"
  | "other";

export type TabStatus =
  | { kind: "ok" }
  | { kind: "error"; code: string }
  | { kind: "insecure"; url: string }
  | { kind: "crashed"; reason: string };

export interface Tab {
  id: TabId;
  url: string;
  title: string;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  status: TabStatus;
  private: boolean;
  opener: TabId | null;
  blockedPopups: number;
  pinned: boolean;
  group: GroupId | null;
  favicon: string | null;
  audible: boolean;
  muted: boolean;
  zoom: number;
  asleep: boolean;
  untrusted: boolean;
}

export interface Group {
  id: GroupId;
  name: string;
  color: GroupColor;
  collapsed: boolean;
}

export interface Profile {
  id: string;
  name: string;
  color: string;
}

// ------------------------------------------------------- new tab page

export type Wallpaper =
  | { kind: "none" }
  | { kind: "gradient"; from: string; to: string; angle: number }
  | { kind: "builtin"; id: string }
  | { kind: "image"; path: string }
  | { kind: "video"; path: string }
  | { kind: "animated"; id: string };

export type WidgetKind =
  | "clock"
  | "date"
  | "worldClock"
  | "weather"
  | "notes"
  | "todos"
  | "calendar"
  | "bookmarks"
  | "quickLinks"
  | "recentSites"
  | "systemStats"
  | "battery";

/** Where a widget was dropped on the page, in pixels. */
export interface WidgetPlace {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Widget {
  id: number;
  kind: WidgetKind;
  x: number;
  y: number;
  w: number;
  h: number;
  /** Set once the widget has been dragged; null while it still follows the grid. */
  place: WidgetPlace | null;
  options: Record<string, string>;
}

export type WindowDragMode =
  | "move"
  | "left"
  | "right"
  | "top"
  | "bottom"
  | "topLeft"
  | "topRight"
  | "bottomLeft"
  | "bottomRight";

export type ToolbarButtonName = "back" | "forward" | "reload" | "home" | "downloads" | "profile" | "menu";

export type NewTabAlign = "left" | "center" | "right";
export type NewTabLayout = "stacked" | "grid";

export interface NewTabConfig {
  wallpaper: Wallpaper;
  blur: number;
  brightness: number;
  overlay: number;
  showLogo: boolean;
  showClock: boolean;
  showDate: boolean;
  showSearch: boolean;
  showQuickLinks: boolean;
  align: NewTabAlign;
  layout: NewTabLayout;
  spacing: number;
  fontScale: number;
  accent: string;
  greeting: string;
  /** "free" lets a widget sit anywhere on the page; "grid" snaps it to columns. */
  widgetLayout: "grid" | "free";
  widgets: Widget[];
}

export interface UiSettings {
  showHomeButton: boolean;
  showBookmarksBar: boolean;
  windowButtonsLeft: boolean;
  verticalTabs: boolean;
  toolbarButtons: ToolbarButtonName[];
  searchEngineName: string;
  searchEngineIsXiro: boolean;
  xiroSearchUrl: string;
  /** local = index on this computer, cloud = XIRO Cloud Search, auto = cloud then local. */
  xiroBackend: "local" | "cloud" | "auto";
  xiroCloudUrl: string;
  xiroCloudKey: string;
  xiroCloudFallback: boolean;
  performanceMode: "performance" | "balanced" | "quality";
  reduceMotion: boolean;
  homepage: string;
  colorScheme: WindowTheme;
}

export interface WindowInfo {
  id: number;
  private: boolean;
  profile: Profile;
  profileCount: number;
  maximized: boolean;
  fullscreen: boolean;
  settings: UiSettings;
}

export interface FindInfo {
  tab: TabId;
  text: string;
  matchCase: boolean;
  matches: number;
  active: number;
}

export interface PromptInfo {
  request: number;
  origin: string;
  kind: PermissionKind;
  phrase: string;
}

export interface DownloadSummary {
  active: number;
  progress: number | null;
  attention: boolean;
}

export interface Versions {
  bookmarks: number;
  history: number;
  downloads: number;
  settings: number;
  profiles: number;
  permissions: number;
  closed: number;
}

export type EngineStatus =
  | { state: "starting" }
  | { state: "ready"; runtimeVersion: string }
  | { state: "failed"; message: string };

export interface Snapshot {
  engine: EngineStatus;
  window: WindowInfo;
  tabs: Tab[];
  groups: Group[];
  active: TabId | null;
  bookmarked: boolean;
  find: FindInfo | null;
  prompt: PromptInfo | null;
  downloads: DownloadSummary;
  versions: Versions;
}

// ------------------------------------------------------------- commands

export type Disposition = "current" | "newTab" | "backgroundTab" | "newWindow" | "privateWindow";
export type TimeRange = "hour" | "day" | "week" | "month" | "all";
export type DownloadActionName =
  | "pause"
  | "resume"
  | "cancel"
  | "open"
  | "openAnyway"
  | "showInFolder"
  | "remove"
  | "retry";

export interface ClearWhat {
  history: boolean;
  downloads: boolean;
  cookies: boolean;
  cache: boolean;
  passwords: boolean;
  autofill: boolean;
  permissions: boolean;
}

export interface Anchor {
  x: number;
  y: number;
  width: number;
  height: number;
}

export type Command =
  | { type: "newTab"; url?: string; background?: boolean }
  | { type: "closeTab"; id: TabId }
  | { type: "closeOtherTabs"; id: TabId }
  | { type: "closeTabsToRight"; id: TabId }
  | { type: "activateTab"; id: TabId }
  | { type: "cycleTab"; forward: boolean }
  | { type: "duplicateTab"; id: TabId }
  | { type: "reopenClosed"; index?: number }
  | { type: "moveTab"; id: TabId; index: number }
  | { type: "pinTab"; id: TabId; pinned: boolean }
  | { type: "muteTab"; id: TabId; muted: boolean }
  | { type: "moveTabToNewWindow"; id: TabId }
  | { type: "groupTab"; id: TabId; group?: GroupId }
  | { type: "ungroupTab"; id: TabId }
  | { type: "updateGroup"; group: GroupId; name?: string; color?: GroupColor; collapsed?: boolean }
  | { type: "ungroup"; group: GroupId }
  | { type: "closeGroup"; group: GroupId }
  | { type: "navigate"; id: TabId; input: string }
  | { type: "open"; url: string; disposition?: Disposition }
  | { type: "goBack"; id: TabId }
  | { type: "goForward"; id: TabId }
  | { type: "reload"; id: TabId; ignoreCache?: boolean }
  | { type: "stop"; id: TabId }
  | { type: "goHome" }
  | { type: "zoomIn"; id: TabId }
  | { type: "zoomOut"; id: TabId }
  | { type: "zoomReset"; id: TabId }
  | { type: "find"; id: TabId; text: string; matchCase?: boolean }
  | { type: "findNext"; id: TabId; forward: boolean }
  | { type: "findClose"; id: TabId }
  | { type: "print"; id: TabId }
  | { type: "devTools"; id: TabId }
  | { type: "focusContent" }
  | { type: "toggleFullscreen" }
  | { type: "newWindow"; private?: boolean }
  | { type: "closeWindow" }
  | { type: "minimize" }
  | { type: "toggleMaximize" }
  | { type: "bookmarkPage"; id: TabId }
  | { type: "saveBookmark"; id: number; title: string; url?: string; parent: number }
  | { type: "addBookmark"; parent: number; title: string; url: string }
  | { type: "addFolder"; parent: number; title: string }
  | { type: "moveBookmark"; id: number; parent: number; index?: number }
  | { type: "deleteBookmark"; id: number }
  | { type: "openBookmarkFolder"; id: number; newWindow?: boolean }
  | { type: "bookmarkAllTabs" }
  | { type: "importBookmarks" }
  | { type: "exportBookmarks" }
  | { type: "deleteVisits"; ids: number[] }
  | { type: "deleteHistoryUrl"; url: string }
  | { type: "clearData"; what: Partial<ClearWhat>; range: TimeRange }
  | { type: "download"; id: number; action: DownloadActionName }
  | { type: "clearDownloads" }
  | { type: "openDownloadsFolder" }
  | { type: "answerPermission"; request: number; allow: boolean; remember?: boolean }
  | { type: "setPermission"; origin: string; kind: PermissionKind; allow: boolean | null }
  | { type: "clearSiteData"; id: TabId }
  | { type: "proceedInsecure"; id: TabId }
  | { type: "updateSettings"; patch: Partial<Settings> }
  | { type: "runImport"; family: ImportFamily; profile: string; bookmarks: boolean; history: boolean; cookies: boolean }
  | { type: "chooseDownloadFolder" }
  | { type: "createProfile"; name: string; color: string }
  | { type: "updateProfile"; id: string; name: string; color: string }
  | { type: "deleteProfile"; id: string }
  | { type: "openProfile"; id: string }
  | { type: "showOverlay"; anchor: Anchor; content: OverlayContent; focus?: boolean; align?: "left" | "right" }
  | { type: "hideOverlay" }
  | { type: "overlaySize"; width: number; height: number }
  | { type: "toChrome"; event: OverlayEvent }
  | { type: "setChromeHeight"; height: number }
  | { type: "setChromeInset"; width: number }
  | { type: "windowDrag"; mode: WindowDragMode };

// -------------------------------------------------------------- queries

export interface Settings {
  startup: "restoreSession" | "newTab" | "pages";
  startupPages: string[];
  homepage: string;
  showHomeButton: boolean;
  showBookmarksBar: boolean;
  windowButtonsLeft: boolean;
  searchEngine:
    | "xiro"
    | "brave"
    | "google"
    | "bing"
    | "duckDuckGo"
    | "startpage"
    | "ecosia"
    | "custom";
  customSearchName: string;
  customSearchUrl: string;
  xiroSearchUrl: string;
  /** local = index on this computer, cloud = XIRO Cloud Search, auto = cloud then local. */
  xiroBackend: "local" | "cloud" | "auto";
  xiroCloudUrl: string;
  xiroCloudKey: string;
  xiroCloudFallback: boolean;
  performanceMode: "performance" | "balanced" | "quality";
  xiroSearchAutostart: boolean;
  /** Send a query the local index cannot answer to a public engine. */
  searchWebFallback: boolean;
  searchWebFallbackEngine: Exclude<Settings["searchEngine"], "xiro" | "custom">;
  /** Pinned New Tab shortcuts, in the order the user added them. */
  shortcuts: Shortcut[];
  verticalTabs: boolean;
  toolbarButtons: ToolbarButtonName[];
  newTab: NewTabConfig;
  downloadDir: string;
  askDownloadLocation: boolean;
  memorySaver: "off" | "balanced" | "maximum";
  trackingPrevention: "off" | "basic" | "balanced" | "strict";
  httpsOnly: boolean;
  smartscreen: boolean;
  savePasswords: boolean;
  autofill: boolean;
  blockPopups: boolean;
  colorScheme: WindowTheme;
  permissionDefaults: Partial<Record<PermissionKind, "ask" | "block">>;
  reduceMotion: boolean;
}

// ------------------------------------------------------------- importing

export type ImportFamily = "chromium" | "firefox";

export interface ImportProfile {
  id: string;
  name: string;
  dir: string;
  isDefault: boolean;
}

export interface ImportInstall {
  id: string;
  name: string;
  family: ImportFamily;
  root: string;
  profiles: ImportProfile[];
}

export interface ImportPreview {
  bookmarks: number;
  bookmarkFolders: number;
  history: number;
  passwords: number;
  cookiesImportable: number;
  cookiesAppBound: number;
  autofill: number;
  addresses: number;
  openTabs: number;
  searchEngine: string | null;
  notes: string[];
}

export interface ImportCategories {
  bookmarks: boolean;
  history: boolean;
  cookies: boolean;
}

export interface ImportReport {
  bookmarks: number;
  bookmarkFolders: number;
  history: number;
  passwordsStored: number;
  passwordsRefused: number;
  cookiesStored: number;
  cookiesAppBound: number;
  autofill: number;
  lines: string[];
}

export interface SystemReading {
  cpuPercent: number | null;
  memoryUsed: number;
  memoryTotal: number;
  processMemory: number | null;
  uptime: number;
}

export interface SettingsInfo {
  settings: Settings;
  defaultDownloadDir: string | null;
}

export interface HistoryEntry {
  id: number;
  url: string;
  title: string;
  time: number;
}

export interface BookmarkNode {
  id: number;
  parent: number | null;
  title: string;
  url: string | null;
  folder: boolean;
  children: BookmarkNode[];
}

export type DownloadState = "inProgress" | "paused" | "completed" | "cancelled" | "failed";

export interface DownloadEntry {
  id: number;
  url: string;
  path: string;
  name: string;
  total: number;
  received: number;
  state: DownloadState;
  reason: string | null;
  started: number;
  finished: number | null;
  dangerous: boolean;
  exists: boolean;
  controllable: boolean;
}

export interface Suggestion {
  kind: "history" | "bookmark" | "tab" | "search" | "address";
  title: string;
  url: string;
  score: number;
  tab?: TabId;
}

/** A site the user pinned to the New Tab page. */
export interface Shortcut {
  name: string;
  url: string;
}

export interface TopSite {
  url: string;
  title: string;
  favicon: string | null;
}

export interface ProfilesInfo {
  profiles: Profile[];
  current: string;
  defaultId: string;
  colors: string[];
}

export interface PermissionsInfo {
  sites: { origin: string; kind: PermissionKind; allow: boolean }[];
  defaults: Partial<Record<PermissionKind, "ask" | "block">>;
}

export type ClosedItem =
  | { index: number; title: string; url: string; favicon: string | null }
  | { index: number; tabs: number };

export interface SiteInfo {
  url: string;
  origin: string | null;
  host: string | null;
  secure: boolean;
  failed: boolean;
  untrusted: boolean;
  private: boolean;
  permissions: { kind: PermissionKind; allow: boolean }[];
}

export interface About {
  version: string;
  engine: EngineStatus;
  dataDir: string;
}

export type Query =
  | { type: "state" }
  | { type: "settings" }
  | { type: "systemStats" }
  | { type: "importSources" }
  | { type: "importPreview"; profile: string }
  | { type: "history"; search?: string; before?: number; limit: number }
  | { type: "bookmarks" }
  | { type: "downloads" }
  | { type: "suggest"; input: string }
  | { type: "topSites"; limit: number }
  | { type: "profiles" }
  | { type: "permissions" }
  | { type: "closedTabs" }
  | { type: "siteInfo"; id: TabId }
  | { type: "about" }
  | { type: "overlayContent" };

export interface QueryResults {
  state: Snapshot;
  settings: SettingsInfo;
  systemStats: SystemReading;
  importSources: { installs: ImportInstall[] };
  importPreview: { preview: ImportPreview };
  history: HistoryEntry[];
  bookmarks: BookmarkNode[];
  downloads: DownloadEntry[];
  suggest: Suggestion[];
  topSites: TopSite[];
  profiles: ProfilesInfo;
  permissions: PermissionsInfo;
  closedTabs: ClosedItem[];
  siteInfo: SiteInfo;
  about: About;
  overlayContent: { seq: number; content: OverlayContent | null } | null;
}

// ------------------------------------------------------- events, popups

export type UiEvent =
  | { type: "focusAddress"; search: boolean }
  | { type: "toast"; text: string }
  | { type: "zoom"; tab: TabId; factor: number }
  | { type: "downloadStarted"; id: number }
  | { type: "bookmarkPage"; tab: TabId }
  | { type: "find"; tab: TabId }
  | { type: "fromPopup"; event: OverlayEvent }
  | { type: "overlayClosed"; reason: "dismiss" | "blur" };

export type IconName = import("./icons").IconName;

export type MenuItem =
  | {
      type?: "item";
      label: string;
      shortcut?: string;
      icon?: IconName;
      /** A coloured dot (profiles, tab groups). */
      swatch?: string;
      command?: Command;
      /** Sent to the window UI after the command; `editGroup` gets the command's result. */
      event?: OverlayEvent | { kind: "editGroup" };
      disabled?: boolean;
      checked?: boolean;
      danger?: boolean;
    }
  | { type: "separator" }
  | { type: "header"; label: string; detail?: string }
  | { type: "zoom"; tab: TabId; zoom: number; disabled: boolean };

export interface FolderOption {
  id: number;
  label: string;
}

export type OverlayContent = { private: boolean; theme: WindowTheme } & (
  | { kind: "menu"; items: MenuItem[]; width?: number }
  | { kind: "suggestions"; items: Suggestion[]; selected: number; width: number; tab: TabId }
  | {
      kind: "bookmarkEditor";
      id: number;
      title: string;
      url: string;
      parent: number;
      created: boolean;
      folders: FolderOption[];
    }
  | { kind: "downloads"; version: number; more: Command }
  | { kind: "siteInfo"; tab: TabId; version: number; more: Command }
  | { kind: "group"; group: Group }
  | { kind: "toast"; text: string }
);

export type OverlayEvent =
  | { kind: "find" }
  | { kind: "editBookmark"; id: number }
  | { kind: "openFolder"; id: number }
  | { kind: "addFolder"; parent: number }
  | { kind: "bookmarkPage" }
  | { kind: "editGroup"; group: GroupId }
  | { kind: "error"; message: string };
