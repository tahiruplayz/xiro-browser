// The Customise panel: every part of the New Tab page can be changed here,
// and nothing is lost on restart because each change is written to the profile's
// settings file.

import { useRef, useState } from "react";
import { Icon } from "../../icons";
import type { NewTabConfig, NewTabLayout, Widget, WidgetKind, Wallpaper } from "../../types";
import {
  ANIMATED,
  CATEGORIES,
  WALLPAPERS,
  emptyConfig,
  readFileAsDataUrl,
  type GalleryItem,
} from "./data";
import { WIDGET_META, WIDGET_ORDER } from "./Widgets";

interface Props {
  config: NewTabConfig;
  onChange: (next: NewTabConfig) => void;
  onAddWidget: (kind: WidgetKind) => void;
  onClose: () => void;
}

type Tab = "wallpaper" | "look" | "elements" | "widgets";

const PRESETS: { id: string; name: string; detail: string; kinds: WidgetKind[] }[] = [
  { id: "minimal", name: "Minimal", detail: "Nothing but the search box", kinds: [] },
  { id: "focus", name: "Focus", detail: "Clock, weather and to-dos", kinds: ["clock", "weather", "todos"] },
  {
    id: "dashboard",
    name: "Dashboard",
    detail: "Clock, weather, calendar, notes, recent sites",
    kinds: ["clock", "weather", "calendar", "notes", "recentSites"],
  },
  { id: "work", name: "Work", detail: "To-dos, bookmarks, notes and stats", kinds: ["todos", "bookmarks", "notes", "systemStats"] },
];

/** Lays the preset's widgets out in two columns, one under the other. */
function placed(kinds: WidgetKind[]): Widget[] {
  const next = [0, 0]; // the next free row of each column
  return kinds.map((kind, index) => {
    const meta = WIDGET_META[kind];
    const column = index % 2;
    const widget: Widget = {
      id: index + 1,
      kind,
      x: column * 6,
      y: next[column],
      w: Math.min(meta.w, 6),
      h: meta.h,
      place: null,
      options: {},
    };
    next[column] += meta.h;
    return widget;
  });
}

export function Customise({ config, onChange, onAddWidget, onClose }: Props) {
  const [tab, setTab] = useState<Tab>("wallpaper");
  const [category, setCategory] = useState<GalleryItem["category"] | "all">("all");
  const [notice, setNotice] = useState<string | null>(null);
  const imageInput = useRef<HTMLInputElement | null>(null);
  const videoInput = useRef<HTMLInputElement | null>(null);

  const patch = (part: Partial<NewTabConfig>) => onChange({ ...config, ...part });
  const setWallpaper = (wallpaper: Wallpaper) => patch({ wallpaper });

  const pickFile = async (file: File | undefined, kind: "image" | "video") => {
    if (!file) return;
    try {
      // The settings keep the file inline as a data URL, and the engine refuses one
      // bigger than this, so check here first and say so plainly.
      const limit = kind === "video" ? 24 * 1024 * 1024 : 12 * 1024 * 1024;
      const path = await readFileAsDataUrl(file, limit);
      setWallpaper(kind === "image" ? { kind: "image", path } : { kind: "video", path });
      setNotice(`${file.name} is now your wallpaper.`);
    } catch (error) {
      setNotice((error as Error).message);
    }
  };

  const gallery = WALLPAPERS.filter((item) => category === "all" || item.category === category);

  return (
    <aside className="nt-panel" aria-label="Customise the New Tab page">
      <header className="nt-panel-head">
        <h2>Customise</h2>
        <button type="button" className="nt-icon-button" title="Close" onClick={onClose}>
          <Icon name="close" size={14} />
        </button>
      </header>

      <nav className="nt-panel-tabs" role="tablist">
        {(["wallpaper", "look", "elements", "widgets"] as Tab[]).map((id) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={tab === id}
            className={tab === id ? "on" : undefined}
            onClick={() => setTab(id)}
          >
            {id === "wallpaper" ? "Wallpaper" : id === "look" ? "Look" : id === "elements" ? "Elements" : "Widgets"}
          </button>
        ))}
      </nav>

      <div className="nt-panel-body">
        {tab === "wallpaper" && (
          <>
            <div className="nt-chips">
              {CATEGORIES.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={category === item.id ? "on" : undefined}
                  onClick={() => setCategory(item.id)}
                >
                  {item.label}
                </button>
              ))}
            </div>
            <div className="nt-gallery">
              {gallery.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={`nt-swatch${config.wallpaper.kind === "builtin" && config.wallpaper.id === item.id ? " on" : ""}`}
                  title={item.name}
                  style={{ backgroundImage: item.css }}
                  onClick={() => setWallpaper({ kind: "builtin", id: item.id })}
                >
                  <span>{item.name}</span>
                </button>
              ))}
            </div>

            <h3>Moving backgrounds</h3>
            <div className="nt-row wrap">
              {ANIMATED.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={`nt-small${config.wallpaper.kind === "animated" && config.wallpaper.id === item.id ? " on" : ""}`}
                  onClick={() => setWallpaper({ kind: "animated", id: item.id })}
                >
                  {item.name}
                </button>
              ))}
            </div>

            <h3>Your own picture or video</h3>
            <div className="nt-row wrap">
              <button type="button" className="nt-small" onClick={() => imageInput.current?.click()}>
                <Icon name="image" size={13} /> Choose image
              </button>
              <button type="button" className="nt-small" onClick={() => videoInput.current?.click()}>
                <Icon name="play" size={13} /> Choose video
              </button>
              <button type="button" className="nt-small ghost" onClick={() => setWallpaper({ kind: "none" })}>
                No wallpaper
              </button>
            </div>
            <input
              ref={imageInput}
              type="file"
              accept="image/png,image/jpeg,image/webp,image/gif,image/avif"
              hidden
              onChange={(event) => {
                void pickFile(event.target.files?.[0], "image");
                event.target.value = "";
              }}
            />
            <input
              ref={videoInput}
              type="file"
              accept="video/mp4,video/webm"
              hidden
              onChange={(event) => {
                void pickFile(event.target.files?.[0], "video");
                event.target.value = "";
              }}
            />
            <p className="nt-hint">
              Pictures and videos are stored inside your XIRO profile on this computer. Nothing is uploaded.
            </p>

            <h3>Gradient</h3>
            <GradientEditor config={config} onChange={onChange} />
            {notice && <p className="nt-hint">{notice}</p>}
          </>
        )}

        {tab === "look" && (
          <>
            <Slider
              label="Blur the wallpaper"
              value={config.blur}
              min={0}
              max={40}
              step={1}
              suffix=" px"
              onChange={(blur) => patch({ blur })}
            />
            <Slider
              label="Brightness"
              value={config.brightness}
              min={0.2}
              max={1.5}
              step={0.05}
              format={(value) => `${Math.round(value * 100)}%`}
              onChange={(brightness) => patch({ brightness })}
            />
            <Slider
              label="Shade behind the text"
              value={config.overlay}
              min={0}
              max={0.9}
              step={0.05}
              format={(value) => `${Math.round(value * 100)}%`}
              onChange={(overlay) => patch({ overlay })}
            />
            <Slider
              label="Spacing"
              value={config.spacing}
              min={0.6}
              max={1.6}
              step={0.05}
              format={(value) => `${value.toFixed(2)}×`}
              onChange={(spacing) => patch({ spacing })}
            />
            <Slider
              label="Text size"
              value={config.fontScale}
              min={0.75}
              max={1.4}
              step={0.05}
              format={(value) => `${Math.round(value * 100)}%`}
              onChange={(fontScale) => patch({ fontScale })}
            />
            <label className="nt-field">
              <span>Accent</span>
              <input
                type="color"
                value={config.accent}
                onChange={(event) => patch({ accent: event.target.value })}
              />
            </label>
            <div className="nt-field">
              <span>Alignment</span>
              <div className="nt-segment">
                {(["left", "center", "right"] as const).map((align) => (
                  <button
                    key={align}
                    type="button"
                    className={config.align === align ? "on" : undefined}
                    onClick={() => patch({ align })}
                  >
                    {align}
                  </button>
                ))}
              </div>
            </div>
            <div className="nt-field">
              <span>Layout</span>
              <div className="nt-segment">
                {(["stacked", "grid"] as NewTabLayout[]).map((layout) => (
                  <button
                    key={layout}
                    type="button"
                    className={config.layout === layout ? "on" : undefined}
                    onClick={() => patch({ layout })}
                  >
                    {layout}
                  </button>
                ))}
              </div>
            </div>
            <p className="nt-hint">Layouts set how the clock, search box and widgets sit on the page.</p>
          </>
        )}

        {tab === "elements" && (
          <>
            <Toggle label="XIRO logo" checked={config.showLogo} onChange={(showLogo) => patch({ showLogo })} />
            <Toggle label="Clock" checked={config.showClock} onChange={(showClock) => patch({ showClock })} />
            <Toggle label="Date" checked={config.showDate} onChange={(showDate) => patch({ showDate })} />
            <Toggle label="Search box" checked={config.showSearch} onChange={(showSearch) => patch({ showSearch })} />
            <Toggle
              label="Most visited sites"
              checked={config.showQuickLinks}
              onChange={(showQuickLinks) => patch({ showQuickLinks })}
            />
            <label className="nt-field column">
              <span>Greeting</span>
              <input
                className="nt-input"
                value={config.greeting}
                maxLength={120}
                placeholder="Leave empty for no greeting"
                onChange={(event) => patch({ greeting: event.target.value })}
              />
            </label>
            <h3>Layout presets</h3>
            <div className="nt-presets">
              {PRESETS.map((preset) => (
                <button
                  key={preset.id}
                  type="button"
                  className="nt-preset"
                  onClick={() => onChange({ ...config, widgets: placed(preset.kinds) })}
                >
                  <strong>{preset.name}</strong>
                  <span>{preset.detail}</span>
                </button>
              ))}
            </div>
            <button
              type="button"
              className="nt-small ghost"
              onClick={() => onChange({ ...emptyConfig(), wallpaper: config.wallpaper })}
            >
              Reset everything else
            </button>
          </>
        )}

        {tab === "widgets" && (
          <>
            <h3>Placement</h3>
            <div className="nt-row">
              <label className="nt-field">
                <span>Widgets sit</span>
                <select
                  value={config.widgetLayout}
                  onChange={(e) => patch({ widgetLayout: e.target.value as NewTabConfig["widgetLayout"] })}
                >
                  <option value="free">Anywhere on the page</option>
                  <option value="grid">Snapped to a grid</option>
                </select>
              </label>
            </div>
            <p className="nt-hint">
              {config.widgetLayout === "free"
                ? "Drag a widget by its title bar to put it anywhere on the page — the position is kept. Pull the bottom-right corner to resize."
                : "Widgets snap to a twelve-column grid while you are editing. Pull the bottom-right corner to resize."}
            </p>
            <div className="nt-widget-list">
              {WIDGET_ORDER.map((kind) => (
                <button key={kind} type="button" className="nt-widget-add" onClick={() => onAddWidget(kind)}>
                  <Icon name={WIDGET_META[kind].icon} size={14} />
                  <span>{WIDGET_META[kind].label}</span>
                  <Icon name="plus" size={13} />
                </button>
              ))}
            </div>
            {config.widgets.length > 0 && (
              <>
                <h3>On the page</h3>
                <ul className="nt-widget-current">
                  {config.widgets.map((widget) => (
                    <li key={widget.id}>
                      <span>{WIDGET_META[widget.kind].label}</span>
                      <button
                        type="button"
                        className="nt-remove"
                        title="Remove"
                        onClick={() => patch({ widgets: config.widgets.filter((item) => item.id !== widget.id) })}
                      >
                        <Icon name="close" size={11} />
                      </button>
                    </li>
                  ))}
                </ul>
              </>
            )}
          </>
        )}
      </div>
    </aside>
  );
}

function GradientEditor({ config, onChange }: { config: NewTabConfig; onChange: (next: NewTabConfig) => void }) {
  const gradient = config.wallpaper.kind === "gradient" ? config.wallpaper : { from: "#0b0b10", to: "#2a0b12", angle: 160 };
  return (
    <div className="nt-gradient">
      <label className="nt-field">
        <span>From</span>
        <input
          type="color"
          value={gradient.from}
          onChange={(event) =>
            onChange({ ...config, wallpaper: { kind: "gradient", from: event.target.value, to: gradient.to, angle: gradient.angle } })
          }
        />
      </label>
      <label className="nt-field">
        <span>To</span>
        <input
          type="color"
          value={gradient.to}
          onChange={(event) =>
            onChange({ ...config, wallpaper: { kind: "gradient", from: gradient.from, to: event.target.value, angle: gradient.angle } })
          }
        />
      </label>
      <Slider
        label="Angle"
        value={gradient.angle}
        min={0}
        max={360}
        step={5}
        suffix="°"
        onChange={(angle) =>
          onChange({ ...config, wallpaper: { kind: "gradient", from: gradient.from, to: gradient.to, angle } })
        }
      />
    </div>
  );
}

function Slider({
  label,
  value,
  min,
  max,
  step,
  suffix = "",
  format,
  onChange,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  suffix?: string;
  format?: (value: number) => string;
  onChange: (value: number) => void;
}) {
  return (
    <label className="nt-slider">
      <span>
        {label}
        <em>
          {format ? format(value) : `${value}${suffix}`}
        </em>
      </span>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(event) => onChange(Number(event.target.value))}
      />
    </label>
  );
}

function Toggle({ label, checked, onChange }: { label: string; checked: boolean; onChange: (checked: boolean) => void }) {
  return (
    <label className="nt-toggle">
      <span>{label}</span>
      <input type="checkbox" checked={checked} onChange={(event) => onChange(event.target.checked)} />
      <span className="nt-toggle-track" aria-hidden="true">
        <span />
      </span>
    </label>
  );
}
