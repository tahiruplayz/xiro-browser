// Wallpaper catalogue and small helpers shared by the New Tab page.
//
// The ids and CSS strings mirror `xiro_core::newtab::BUILTIN_WALLPAPERS`; the
// browser validates what it is given, so a stale entry here simply falls back
// to the default wallpaper instead of breaking the page.

import type { NewTabConfig, Wallpaper } from "../../types";

export interface GalleryItem {
  id: string;
  name: string;
  category: "dark" | "minimal" | "nature" | "space" | "gaming" | "abstract";
  css: string;
}

export const WALLPAPERS: GalleryItem[] = [
  {
    id: "midnight",
    name: "Midnight",
    category: "dark",
    css: "radial-gradient(1100px 520px at 50% -10%, #2a0b12 0%, transparent 60%), linear-gradient(160deg, #08080a 0%, #12121a 55%, #050507 100%)",
  },
  {
    id: "ember",
    name: "Ember",
    category: "dark",
    css: "radial-gradient(900px 500px at 15% 10%, rgba(255,59,82,.28), transparent 65%), linear-gradient(200deg, #12070a 0%, #1b0a10 60%, #0a0507 100%)",
  },
  {
    id: "carbon",
    name: "Carbon",
    category: "minimal",
    css: "repeating-linear-gradient(135deg, #101014 0 14px, #141419 14px 28px)",
  },
  {
    id: "paper",
    name: "Paper",
    category: "minimal",
    css: "linear-gradient(180deg, #f4f4f6 0%, #e7e7ec 100%)",
  },
  {
    id: "aurora",
    name: "Aurora",
    category: "nature",
    css: "radial-gradient(1000px 600px at 20% 0%, rgba(56,211,159,.35), transparent 60%), radial-gradient(900px 500px at 80% 20%, rgba(124,92,255,.35), transparent 65%), linear-gradient(160deg, #05070c, #0a1220)",
  },
  {
    id: "forest",
    name: "Forest",
    category: "nature",
    css: "radial-gradient(800px 500px at 70% 10%, rgba(64,140,90,.35), transparent 60%), linear-gradient(180deg, #08120c, #0d1a12 60%, #060c08)",
  },
  {
    id: "nebula",
    name: "Nebula",
    category: "space",
    css: "radial-gradient(700px 400px at 30% 30%, rgba(196,0,22,.35), transparent 60%), radial-gradient(900px 500px at 75% 70%, rgba(60,80,220,.35), transparent 65%), linear-gradient(160deg, #05060d, #0b0a17)",
  },
  {
    id: "orbit",
    name: "Orbit",
    category: "space",
    css: "radial-gradient(circle at 75% 25%, rgba(255,255,255,.9) 0 2px, transparent 3px), radial-gradient(2px 2px at 20% 60%, #9ec5ff, transparent), radial-gradient(1.5px 1.5px at 60% 80%, #ffffff88, transparent), linear-gradient(180deg, #04060c, #0a0d18)",
  },
  {
    id: "arena",
    name: "Arena",
    category: "gaming",
    css: "linear-gradient(135deg, rgba(255,59,82,.16), transparent 40%), repeating-linear-gradient(90deg, #0b0b10 0 2px, #101017 2px 40px)",
  },
  {
    id: "circuit",
    name: "Circuit",
    category: "gaming",
    css: "linear-gradient(#0a0a0f, #0a0a0f), repeating-linear-gradient(0deg, rgba(255,59,82,.18) 0 1px, transparent 1px 28px), repeating-linear-gradient(90deg, rgba(255,59,82,.12) 0 1px, transparent 1px 28px)",
  },
  {
    id: "dusk",
    name: "Dusk",
    category: "abstract",
    css: "conic-gradient(from 210deg at 60% 40%, #1b1030, #2a0b12, #101a2e, #1b1030)",
  },
  {
    id: "glass",
    name: "Glass",
    category: "abstract",
    css: "radial-gradient(600px 300px at 25% 25%, rgba(255,255,255,.10), transparent 70%), radial-gradient(700px 400px at 80% 60%, rgba(255,59,82,.16), transparent 70%), linear-gradient(160deg, #0c0c12, #15101a)",
  },
];

export const ANIMATED: { id: string; name: string }[] = [
  { id: "flow", name: "Slow flow" },
  { id: "pulse", name: "Pulse" },
  { id: "drift", name: "Star drift" },
];

export const CATEGORIES: { id: GalleryItem["category"] | "all"; label: string }[] = [
  { id: "all", label: "All" },
  { id: "dark", label: "Dark" },
  { id: "minimal", label: "Minimal" },
  { id: "nature", label: "Nature" },
  { id: "space", label: "Space" },
  { id: "gaming", label: "Gaming" },
  { id: "abstract", label: "Abstract" },
];

export function builtinById(id: string): GalleryItem | undefined {
  return WALLPAPERS.find((w) => w.id === id);
}

export function wallpaperStyle(wallpaper: Wallpaper, accent: string): React.CSSProperties {
  switch (wallpaper.kind) {
    case "gradient":
      return { backgroundImage: `linear-gradient(${wallpaper.angle}deg, ${wallpaper.from}, ${wallpaper.to})` };
    case "builtin": {
      const item = builtinById(wallpaper.id);
      return { backgroundImage: item ? item.css : fallbackCss(accent) };
    }
    case "animated":
      return { backgroundImage: fallbackCss(accent), animation: `xiro-${wallpaper.id} 24s ease-in-out infinite alternate` };
    case "image":
      return { backgroundImage: `url("${wallpaper.path}")`, backgroundSize: "cover", backgroundPosition: "center" };
    case "video":
      return {};
    case "none":
    default:
      return {};
  }
}

function fallbackCss(accent: string): string {
  return `radial-gradient(900px 500px at 50% -10%, ${accent}22, transparent 60%), linear-gradient(160deg, #08080a, #101017)`;
}

/** Default board for a layout preset; the browser applies the real one. */
export function emptyConfig(): NewTabConfig {
  return {
    wallpaper: { kind: "builtin", id: "midnight" },
    blur: 0,
    brightness: 1,
    overlay: 0.25,
    showLogo: true,
    showClock: true,
    showDate: true,
    showSearch: true,
    showQuickLinks: true,
    align: "center",
    layout: "stacked",
    spacing: 1,
    fontScale: 1,
    accent: "#ff3b52",
    greeting: "",
    widgetLayout: "free",
    widgets: [],
  };
}

/** Reads a picked file into a data URL, refusing anything absurdly large. */
export function readFileAsDataUrl(file: File, maxBytes = 24 * 1024 * 1024): Promise<string> {
  return new Promise((resolve, reject) => {
    if (file.size > maxBytes) {
      reject(new Error(`${file.name} is larger than ${Math.round(maxBytes / (1024 * 1024))} MB`));
      return;
    }
    const reader = new FileReader();
    reader.onerror = () => reject(new Error(`could not read ${file.name}`));
    reader.onload = () => resolve(String(reader.result ?? ""));
    reader.readAsDataURL(file);
  });
}

export function minutesToClock(minutes: number): string {
  const m = ((minutes % 1440) + 1440) % 1440;
  const h = Math.floor(m / 60);
  const mm = String(m % 60).padStart(2, "0");
  return `${String(h).padStart(2, "0")}:${mm}`;
}

export interface WeatherNow {
  temperature: number;
  apparent: number;
  humidity: number;
  wind: number;
  code: number;
  place: string;
  updated: number;
}

/** Real weather from Open-Meteo (no key, no account, nothing uploaded but the coordinates). */
export async function fetchWeather(
  latitude: number,
  longitude: number,
  place: string,
  signal?: AbortSignal,
): Promise<WeatherNow> {
  const url =
    `https://api.open-meteo.com/v1/forecast?latitude=${latitude.toFixed(3)}&longitude=${longitude.toFixed(3)}` +
    "&current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m";
  const response = await fetch(url, { signal, cache: "no-store" });
  if (!response.ok) throw new Error(`weather service answered ${response.status}`);
  const data = (await response.json()) as {
    current?: {
      temperature_2m?: number;
      apparent_temperature?: number;
      relative_humidity_2m?: number;
      wind_speed_10m?: number;
      weather_code?: number;
    };
  };
  const current = data.current;
  if (!current || typeof current.temperature_2m !== "number") throw new Error("no weather in the answer");
  return {
    temperature: current.temperature_2m,
    apparent: current.apparent_temperature ?? current.temperature_2m,
    humidity: current.relative_humidity_2m ?? 0,
    wind: current.wind_speed_10m ?? 0,
    code: current.weather_code ?? 0,
    place,
    updated: Date.now(),
  };
}

export async function geocode(place: string): Promise<{ latitude: number; longitude: number; name: string }> {
  const response = await fetch(
    `https://geocoding-api.open-meteo.com/v1/search?name=${encodeURIComponent(place)}&count=1&language=en&format=json`,
    { cache: "no-store" },
  );
  if (!response.ok) throw new Error(`lookup answered ${response.status}`);
  const data = (await response.json()) as {
    results?: { latitude: number; longitude: number; name: string; country?: string }[];
  };
  const first = data.results?.[0];
  if (!first) throw new Error(`no place called “${place}”`);
  return {
    latitude: first.latitude,
    longitude: first.longitude,
    name: first.country ? `${first.name}, ${first.country}` : first.name,
  };
}

export function weatherLabel(code: number): string {
  if (code === 0) return "Clear";
  if (code <= 2) return "Mostly clear";
  if (code === 3) return "Overcast";
  if (code <= 48) return "Fog";
  if (code <= 57) return "Drizzle";
  if (code <= 67) return "Rain";
  if (code <= 77) return "Snow";
  if (code <= 82) return "Showers";
  if (code <= 86) return "Snow showers";
  if (code <= 99) return "Thunderstorm";
  return "Unknown";
}
