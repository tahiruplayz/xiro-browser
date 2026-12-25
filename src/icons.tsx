// Inline line icons (no fonts or image files; the CSP allows neither).

const PATHS = {
  back: <path d="M19 12H5m6-7-7 7 7 7" />,
  forward: <path d="M5 12h14m-6-7 7 7-7 7" />,
  reload: <path d="M20 11a8 8 0 1 0-2.3 6M20 5v6h-6" />,
  stop: <path d="M6 6l12 12M18 6 6 18" />,
  close: <path d="M7 7l10 10M17 7 7 17" />,
  plus: <path d="M12 5v14M5 12h14" />,
  minus: <path d="M5 12h14" />,
  home: <path d="M3.5 11 12 4l8.5 7M5.5 10v10h13V10M10 20v-5h4v5" />,
  search: <path d="M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14Zm9 16-4-4" />,
  lock: <path d="M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3" />,
  warning: <path d="M12 4 2.8 20h18.4zM12 10v4m0 3v.5" />,
  info: <path d="M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17Zm0 7.5v5.5M12 8v.2" />,
  globe: <path d="M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17ZM3.5 12h17M12 3.5c-5.5 5.5-5.5 11.5 0 17 5.5-5.5 5.5-11.5 0-17Z" />,
  star: <path d="m12 4 2.4 5 5.6.7-4.1 3.8 1.1 5.5-5-2.8-5 2.8 1.1-5.5L4 9.7 9.6 9z" />,
  download: <path d="M12 4v11m-5-5 5 5 5-5M5 20h14" />,
  menu: <path d="M5 7h14M5 12h14M5 17h14" />,
  volume: <path d="M4 9.5h4l5-4v13l-5-4H4zM16.5 9a4 4 0 0 1 0 6M19 6.5a7.5 7.5 0 0 1 0 11" />,
  mute: <path d="M4 9.5h4l5-4v13l-5-4H4zM16.5 9.5l5 5m0-5-5 5" />,
  pin: <path d="M9 4h6l-1 5 3 4H7l3-4zM12 13v7" />,
  folder: <path d="M3.5 6h6l2 2.5h9V19h-17z" />,
  bookmark: <path d="M7 4h10v16l-5-3.5L7 20z" />,
  history: <path d="M4 12a8 8 0 1 0 2.5-5.8M4 4v4h4M12 8v4.5l3 2" />,
  settings: (
    <path d="M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6Zm-1.6-5.5h3.2l.5 2.3 1.7 1 2.3-.7 1.6 2.8-1.8 1.6v2l1.8 1.6-1.6 2.8-2.3-.7-1.7 1-.5 2.3h-3.2l-.5-2.3-1.7-1-2.3.7-1.6-2.8 1.8-1.6v-2L4.3 8.9l1.6-2.8 2.3.7 1.7-1z" />
  ),
  shield: <path d="M12 3.5 19 6v5.5c0 4.5-3 7.6-7 9-4-1.4-7-4.5-7-9V6z" />,
  chevronRight: <path d="m10 6 6 6-6 6" />,
  chevronDown: <path d="m6 10 6 6 6-6" />,
  chevronUp: <path d="m6 14 6-6 6 6" />,
  chevronsRight: <path d="m7 6 6 6-6 6M13 6l6 6-6 6" />,
  external: <path d="M14 4h6v6m0-6-9 9M10 5H5v14h14v-5" />,
  trash: <path d="M5 7h14M10 4h4m-7 3 1 13h8l1-13M10 11v5m4-5v5" />,
  pause: <path d="M8.5 5v14M15.5 5v14" />,
  play: <path d="M8 5.5v13l10-6.5z" />,
  retry: <path d="M4 12a8 8 0 1 0 2.5-5.8M4 4v4h4" />,
  file: <path d="M6 3.5h8l4 4v13H6zM14 3.5v4h4" />,
  check: <path d="m5 12.5 4.5 4.5L19 7.5" />,
  user: <path d="M12 4.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7ZM5 20c0-3.6 3.1-6 7-6s7 2.4 7 6" />,
  incognito: (
    <path d="M4 11h16M7 11l1.5-6 3.5 1.5L15.5 5 17 11M8 14a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5Zm8 0a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5Zm-5.5 2.5c1-.8 2-.8 3 0" />
  ),
  window: <path d="M4 5h16v14H4zM4 9h16" />,
  print: <path d="M7 9V4h10v5M7 17H4.5V9.5h15V17H17M7 14h10v6H7z" />,
  code: <path d="m8 7-5 5 5 5m8-10 5 5-5 5M13.5 5l-3 14" />,
  expand: <path d="M9 4H4v5m11-5h5v5m0 6v5h-5M9 20H4v-5" />,
  find: <path d="M10 4a6 6 0 1 0 0 12 6 6 0 0 0 0-12Zm4.5 10.5L20 20M7.5 10h5" />,
  zoom: <path d="M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14Zm9 16-4-4M11 8v6M8 11h6" />,
  popupBlocked: <path d="M4 5h16v14H4zM4 9h16M9.5 12l5 5m0-5-5 5" />,
  copy: <path d="M9 9h11v11H9zM5 15H4V4h11v1" />,
  edit: <path d="M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4" />,
  crash: <path d="M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17ZM9 9.5l1.5 1.5m0-1.5L9 11m4.5-1.5L15 11m0-1.5L13.5 11M8.5 16c2-2 5-2 7 0" />,
  cookie: <path d="M12 3.5a8.5 8.5 0 1 0 8.5 8.5 3 3 0 0 1-3.5-3 3 3 0 0 1-3-3.5 3 3 0 0 1-2-2ZM8.5 10v.2M9 15v.2M13.5 13v.2M15 16.5v.2" />,
  sparkle: <path d="M12 4c.8 4 2 6.2 8 8-6 1.8-7.2 4-8 8-.8-4-2-6.2-8-8 6-1.8 7.2-4 8-8Z" />,
  gauge: <path d="M4.5 17a8.5 8.5 0 1 1 15 0M12 13l4-4" />,
  keyboard: <path d="M3.5 6.5h17v11h-17zM7 10h.2m3.8 0h.2m3.8 0h.2M7 14h10" />,
  clock: <path d="M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17ZM12 7.5V12l3 2" />,
  calendar: <path d="M4 6.5h16V20H4zM4 10h16M8 3.5V7m8-3.5V7" />,
  cloud: <path d="M7.5 18a4 4 0 0 1-.4-8 5.5 5.5 0 0 1 10.6 1.4A3.4 3.4 0 0 1 17 18z" />,
  note: <path d="M5 4h14v11l-4 5H5zM15 20v-5h4M8.5 8.5h7m-7 3.5h5" />,
  list: <path d="M9 7h11M9 12h11M9 17h7M4.5 7h.2M4.5 12h.2M4.5 17h.2" />,
  cpu: <path d="M7 7h10v10H7zM4.5 10h-2m2 4h-2m19-4h-2m2 4h-2M10 4.5v-2m4 2v-2m-4 19v-2m4 2v-2" />,
  battery: <path d="M3.5 8.5h14v7h-14zM20 11v2M6.5 11v2m3.5-2v2" />,
  image: <path d="M4 5h16v14H4zM8.5 10a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3ZM4 16l5-4 4 3 3-2 4 4" />,
  eye: <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12ZM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z" />,
} as const;

import markUrl from "./assets/xiro-mark.png";
export type IconName = keyof typeof PATHS;

export function Icon({ name, size = 16, fill = false }: { name: IconName; size?: number; fill?: boolean }) {
  return (
    <svg
      className="icon"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill={fill ? "currentColor" : "none"}
      stroke="currentColor"
      strokeWidth={1.75}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {PATHS[name]}
    </svg>
  );
}

/**
 * The XIRO mark.
 *
 * This is the supplied brand asset (`src/assets/xiro-mark.png`, produced from the
 * master by `tools/brand/make-icons.py`), not a drawing that approximates it.
 * Sizes below 24 px get the same file: scaling a 256 px render down looks better
 * than any hand-drawn stand-in at that size.
 */
export function Logo({ size = 16 }: { size?: number }) {
  return (
    <img
      src={markUrl}
      width={size}
      height={size}
      alt=""
      aria-hidden="true"
      draggable={false}
      style={{ borderRadius: Math.max(3, Math.round(size * 0.22)), display: "block" }}
    />
  );
}
