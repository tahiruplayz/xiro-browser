import type { Anchor, PermissionKind, Tab, WindowTheme } from "./types";

export type InternalName = "newtab" | "history" | "bookmarks" | "downloads" | "settings" | "search";

export function parseInternal(
  url: string,
): { page: InternalName; section: string | null; query: string } | null {
  const match = /^xiro:\/\/([a-z]*)(?:\/([a-z]+))?/i.exec(url);
  if (!match) return null;
  const page = (match[1] || "newtab").toLowerCase() as InternalName;
  if (!["newtab", "history", "bookmarks", "downloads", "settings", "search"].includes(page)) {
    return null;
  }
  // The search page keeps its query in the URL so a reload or a bookmark works.
  let query = "";
  const qs = url.split("?")[1];
  if (qs) query = new URLSearchParams(qs.split("#")[0]).get("q") ?? "";
  return { page, section: match[2] ?? null, query };
}

export function tabLabel(tab: Tab): string {
  return tab.title || tab.url;
}

export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
}

export function isWeb(url: string): boolean {
  return /^https?:\/\//i.test(url);
}

export function isLocal(host: string): boolean {
  const name = host.replace(/:\d+$/, "");
  return name === "localhost" || name.endsWith(".localhost") || name === "127.0.0.1" || name === "[::1]";
}

/** How an address is drawn while the address bar is not being edited. */
export function prettyUrl(url: string): { prefix: string; host: string; rest: string } | null {
  if (!isWeb(url)) return null;
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return null;
  }
  const insecure = parsed.protocol === "http:" && !isLocal(parsed.host);
  const rest = `${parsed.pathname}${parsed.search}${parsed.hash}`;
  return { prefix: insecure ? "http://" : "", host: parsed.host, rest: rest === "/" ? "" : rest };
}

export function securityOf(
  url: string,
  status: Tab["status"],
  untrusted: boolean,
): "secure" | "local" | "insecure" | "internal" | "none" {
  if (parseInternal(url)) return "internal";
  if (status.kind === "insecure" || untrusted) return "insecure";
  // No padlock for a page that never loaded.
  if (status.kind === "error") return "none";
  if (url.startsWith("https://")) return "secure";
  if (url.startsWith("http://")) return isLocal(hostOf(url)) ? "local" : "insecure";
  return "none";
}

export function setTheme(theme: WindowTheme) {
  const root = document.documentElement;
  if (theme === "system") delete root.dataset.theme;
  else root.dataset.theme = theme;
}

export function formatBytes(bytes: number): string {
  if (bytes < 0 || !Number.isFinite(bytes)) return "";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? value : value.toFixed(value >= 100 ? 0 : 1)} ${units[unit]}`;
}

export function formatClock(ms: number): string {
  return new Date(ms).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
}

export function dayLabel(ms: number, now = Date.now()): string {
  const day = (t: number) => new Date(t).setHours(0, 0, 0, 0);
  const days = Math.round((day(now) - day(ms)) / 86_400_000);
  const date = new Date(ms).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
  if (days === 0) return `Today · ${date}`;
  if (days === 1) return `Yesterday · ${date}`;
  const year = new Date(ms).getFullYear();
  return year === new Date(now).getFullYear() ? date : `${date} ${year}`;
}

const TILE_COLORS = ["#e52e3b", "#f97316", "#d97706", "#16a34a", "#0891b2", "#2563eb", "#7c3aed", "#db2777"];

/** A stable colour and letter for a site without an icon. */
export function letterTile(url: string): { letter: string; color: string } {
  const host = hostOf(url).replace(/^www\./, "") || url;
  let hash = 0;
  for (const c of host) hash = (hash * 31 + c.charCodeAt(0)) >>> 0;
  return { letter: (host[0] ?? "?").toUpperCase(), color: TILE_COLORS[hash % TILE_COLORS.length] };
}

export function rectOf(element: Element): Anchor {
  const r = element.getBoundingClientRect();
  return { x: r.x, y: r.y, width: r.width, height: r.height };
}

export const PERMISSION_LABELS: Record<PermissionKind, string> = {
  microphone: "Microphone",
  camera: "Camera",
  location: "Location",
  notifications: "Notifications",
  sensors: "Motion sensors",
  clipboard: "Clipboard",
  automaticDownloads: "Multiple downloads",
  fileAccess: "File editing",
  autoplay: "Autoplay",
  localFonts: "Fonts on your PC",
  midi: "MIDI devices",
  windowManagement: "Window management",
  other: "Other device features",
};
