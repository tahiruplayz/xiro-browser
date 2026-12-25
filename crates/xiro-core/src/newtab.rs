//! The customisable New Tab page: wallpaper, layout, and the widget board.
//!
//! Everything here is plain data that lives in [`crate::settings::Settings`],
//! so the existing `updateSettings` command persists it, the settings queries
//! hand it back, and the history of the profile keeps it across restarts. The
//! rules (what counts as a valid wallpaper, how a widget may be moved or
//! resized) live here rather than in the UI so that a bad value can never be
//! saved.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Column and row grid the widget board is laid out on.
pub const GRID_COLUMNS: u16 = 12;
pub const MAX_WIDGETS: usize = 24;
pub const MAX_NOTE_CHARS: usize = 20_000;

/// How many characters a stored `data:` wallpaper may take: 24 MB of video becomes
/// roughly 32 MB of base64, so the ceiling sits just above that.
pub const MAX_WALLPAPER_CHARS: usize = 36_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Wallpaper {
    /// The plain page background.
    #[default]
    None,
    /// A two-colour linear gradient.
    Gradient {
        from: String,
        to: String,
        angle: u16,
    },
    /// One of the wallpapers that ships with the browser.
    Builtin { id: String },
    /// A picture chosen by the user (absolute path or `data:` URL).
    Image { path: String },
    /// A video that loops behind the page (absolute path or `data:` URL).
    Video { path: String },
    /// An animated gradient that is computed in the page (no video, no CPU
    /// cost when the page is hidden).
    Animated { id: String },
}

impl Wallpaper {
    pub fn is_default(&self) -> bool {
        matches!(self, Wallpaper::None)
    }

    pub fn validate(&self) -> Result<(), String> {
        let check_colour = |c: &str| -> Result<(), String> {
            if c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit())
            {
                Ok(())
            } else {
                Err(format!("{c:?} is not a #rrggbb colour"))
            }
        };
        match self {
            Wallpaper::None => Ok(()),
            Wallpaper::Gradient { from, to, angle } => {
                check_colour(from)?;
                check_colour(to)?;
                if *angle > 360 {
                    return Err("the gradient angle must be between 0 and 360".into());
                }
                Ok(())
            }
            Wallpaper::Builtin { id } => {
                if BUILTIN_WALLPAPERS.iter().any(|w| w.id == id.as_str()) {
                    Ok(())
                } else {
                    Err(format!("unknown wallpaper {id:?}"))
                }
            }
            Wallpaper::Animated { id } => {
                if ANIMATED_WALLPAPERS.iter().any(|w| w.id == id.as_str()) {
                    Ok(())
                } else {
                    Err(format!("unknown animated wallpaper {id:?}"))
                }
            }
            Wallpaper::Image { path } | Wallpaper::Video { path } => {
                if path.starts_with("data:") {
                    // A picture or video chosen from disk is kept in the settings as a
                    // data URL, so the limit has to be the size of a real video, not the
                    // size of a path: anything smaller silently refused to save and the
                    // wallpaper came back as a black page on the next start.
                    if path.chars().count() > MAX_WALLPAPER_CHARS {
                        return Err(format!(
                            "that wallpaper is too big to keep (the limit is about {} MB)",
                            MAX_WALLPAPER_CHARS / 1_400_000
                        ));
                    }
                    Ok(())
                } else if path.len() > 3 && path.chars().count() <= 4000 {
                    Ok(())
                } else {
                    Err("a wallpaper path must be a file or data URL".into())
                }
            }
        }
    }
}

/// Wallpapers that ship with the browser. They are CSS gradients (or tiny SVG
/// patterns built from them), so they cost nothing to load and work offline.
pub struct BuiltinWallpaper {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub css: &'static str,
}

pub const BUILTIN_WALLPAPERS: &[BuiltinWallpaper] = &[
    BuiltinWallpaper {
        id: "midnight",
        name: "Midnight",
        category: "dark",
        css: "radial-gradient(1100px 520px at 50% -10%, #2a0b12 0%, transparent 60%), linear-gradient(160deg, #08080a 0%, #12121a 55%, #050507 100%)",
    },
    BuiltinWallpaper {
        id: "ember",
        name: "Ember",
        category: "dark",
        css: "radial-gradient(900px 500px at 15% 10%, rgba(255,59,82,.28), transparent 65%), linear-gradient(200deg, #12070a 0%, #1b0a10 60%, #0a0507 100%)",
    },
    BuiltinWallpaper {
        id: "carbon",
        name: "Carbon",
        category: "minimal",
        css: "repeating-linear-gradient(135deg, #101014 0 14px, #141419 14px 28px)",
    },
    BuiltinWallpaper {
        id: "paper",
        name: "Paper",
        category: "minimal",
        css: "linear-gradient(180deg, #f4f4f6 0%, #e7e7ec 100%)",
    },
    BuiltinWallpaper {
        id: "aurora",
        name: "Aurora",
        category: "nature",
        css: "radial-gradient(1000px 600px at 20% 0%, rgba(56,211,159,.35), transparent 60%), radial-gradient(900px 500px at 80% 20%, rgba(124,92,255,.35), transparent 65%), linear-gradient(160deg, #05070c, #0a1220)",
    },
    BuiltinWallpaper {
        id: "forest",
        name: "Forest",
        category: "nature",
        css: "radial-gradient(800px 500px at 70% 10%, rgba(64,140,90,.35), transparent 60%), linear-gradient(180deg, #08120c, #0d1a12 60%, #060c08)",
    },
    BuiltinWallpaper {
        id: "nebula",
        name: "Nebula",
        category: "space",
        css: "radial-gradient(700px 400px at 30% 30%, rgba(196,0,22,.35), transparent 60%), radial-gradient(900px 500px at 75% 70%, rgba(60,80,220,.35), transparent 65%), linear-gradient(160deg, #05060d, #0b0a17)",
    },
    BuiltinWallpaper {
        id: "orbit",
        name: "Orbit",
        category: "space",
        css: "radial-gradient(circle at 75% 25%, rgba(255,255,255,.9) 0 2px, transparent 3px), radial-gradient(2px 2px at 20% 60%, #9ec5ff, transparent), radial-gradient(1.5px 1.5px at 60% 80%, #ffffff88, transparent), linear-gradient(180deg, #04060c, #0a0d18)",
    },
    BuiltinWallpaper {
        id: "arena",
        name: "Arena",
        category: "gaming",
        css: "linear-gradient(135deg, rgba(255,59,82,.16), transparent 40%), repeating-linear-gradient(90deg, #0b0b10 0 2px, #101017 2px 40px)",
    },
    BuiltinWallpaper {
        id: "circuit",
        name: "Circuit",
        category: "gaming",
        css: "linear-gradient(#0a0a0f, #0a0a0f), repeating-linear-gradient(0deg, rgba(255,59,82,.18) 0 1px, transparent 1px 28px), repeating-linear-gradient(90deg, rgba(255,59,82,.12) 0 1px, transparent 1px 28px)",
    },
    BuiltinWallpaper {
        id: "dusk",
        name: "Dusk",
        category: "abstract",
        css: "conic-gradient(from 210deg at 60% 40%, #1b1030, #2a0b12, #101a2e, #1b1030)",
    },
    BuiltinWallpaper {
        id: "glass",
        name: "Glass",
        category: "abstract",
        css: "radial-gradient(600px 300px at 25% 25%, rgba(255,255,255,.10), transparent 70%), radial-gradient(700px 400px at 80% 60%, rgba(255,59,82,.16), transparent 70%), linear-gradient(160deg, #0c0c12, #15101a)",
    },
];

pub struct AnimatedWallpaper {
    pub id: &'static str,
    pub name: &'static str,
    pub css: &'static str,
}

/// Keyframes are declared in the UI; here we only name the allowed ids.
pub const ANIMATED_WALLPAPERS: &[AnimatedWallpaper] = &[
    AnimatedWallpaper {
        id: "flow",
        name: "Slow flow",
        css: "xiro-flow",
    },
    AnimatedWallpaper {
        id: "pulse",
        name: "Pulse",
        css: "xiro-pulse",
    },
    AnimatedWallpaper {
        id: "drift",
        name: "Star drift",
        css: "xiro-drift",
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LayoutMode {
    /// Clock, date, search and quick links stacked in the middle.
    #[default]
    Stacked,
    /// A widget board filling the page.
    Grid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetKind {
    Clock,
    Date,
    WorldClock,
    Weather,
    Notes,
    Todos,
    Calendar,
    Bookmarks,
    QuickLinks,
    RecentSites,
    SystemStats,
    Battery,
}

impl WidgetKind {
    pub const ALL: [WidgetKind; 12] = [
        WidgetKind::Clock,
        WidgetKind::Date,
        WidgetKind::WorldClock,
        WidgetKind::Weather,
        WidgetKind::Notes,
        WidgetKind::Todos,
        WidgetKind::Calendar,
        WidgetKind::Bookmarks,
        WidgetKind::QuickLinks,
        WidgetKind::RecentSites,
        WidgetKind::SystemStats,
        WidgetKind::Battery,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WidgetKind::Clock => "Clock",
            WidgetKind::Date => "Date",
            WidgetKind::WorldClock => "World clock",
            WidgetKind::Weather => "Weather",
            WidgetKind::Notes => "Notes",
            WidgetKind::Todos => "To-do list",
            WidgetKind::Calendar => "Calendar",
            WidgetKind::Bookmarks => "Bookmarks",
            WidgetKind::QuickLinks => "Quick links",
            WidgetKind::RecentSites => "Recently visited",
            WidgetKind::SystemStats => "CPU and memory",
            WidgetKind::Battery => "Battery",
        }
    }

    /// `(columns, rows)` a new widget starts with.
    pub fn default_size(self) -> (u16, u16) {
        match self {
            WidgetKind::Clock => (4, 2),
            WidgetKind::Date => (4, 1),
            WidgetKind::WorldClock => (4, 3),
            WidgetKind::Weather => (4, 3),
            WidgetKind::Notes => (5, 4),
            WidgetKind::Todos => (5, 4),
            WidgetKind::Calendar => (4, 4),
            WidgetKind::Bookmarks => (4, 4),
            WidgetKind::QuickLinks => (6, 2),
            WidgetKind::RecentSites => (4, 4),
            WidgetKind::SystemStats => (4, 3),
            WidgetKind::Battery => (3, 2),
        }
    }

    pub fn minimum_size(self) -> (u16, u16) {
        match self {
            WidgetKind::Clock | WidgetKind::Date => (3, 1),
            WidgetKind::Battery => (2, 2),
            _ => (3, 2),
        }
    }
}

/// How the widget board arranges its widgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum WidgetLayout {
    /// Snapped to a twelve-column grid, the way a dashboard behaves.
    Grid,
    /// Anywhere on the page, in pixels: what the user asked for when they dragged
    /// a widget over the picture and expected it to stay there.
    #[default]
    Free,
}

/// A widget's free position on the page, in pixels. Only used once the user has
/// dragged it; until then the grid coordinates are what the page draws.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The smallest a freely placed widget may be, and the largest the page allows.
const PLACE_MIN_W: f32 = 140.0;
const PLACE_MIN_H: f32 = 90.0;
const PLACE_MAX_W: f32 = 2400.0;
const PLACE_MAX_H: f32 = 1600.0;
const PLACE_MAX: f32 = 20_000.0;

impl Place {
    /// Rounds to whole pixels and refuses nonsense, so a stored layout always
    /// draws where it was left.
    fn clamp(&mut self) {
        let fix = |value: f32, low: f32, high: f32| {
            if value.is_finite() {
                value.round().clamp(low, high)
            } else {
                low
            }
        };
        self.x = fix(self.x, 0.0, PLACE_MAX);
        self.y = fix(self.y, 0.0, PLACE_MAX);
        self.w = fix(self.w, PLACE_MIN_W, PLACE_MAX_W);
        self.h = fix(self.h, PLACE_MIN_H, PLACE_MAX_H);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Widget {
    pub id: u32,
    pub kind: WidgetKind,
    /// Grid position, 0-based, in columns from the left.
    pub x: u16,
    /// Grid position in rows from the top.
    pub y: u16,
    pub w: u16,
    pub h: u16,
    /// Where the user dropped it, in pixels. `None` means it still follows the grid.
    pub place: Option<Place>,
    /// Free-form per-widget options: time zone, city, note text, to-do items…
    pub options: BTreeMap<String, String>,
}

impl Default for Widget {
    fn default() -> Self {
        let (w, h) = WidgetKind::Clock.default_size();
        Widget {
            id: 1,
            kind: WidgetKind::Clock,
            x: 0,
            y: 0,
            w,
            h,
            place: None,
            options: BTreeMap::new(),
        }
    }
}

impl Widget {
    pub fn new(id: u32, kind: WidgetKind, x: u16, y: u16) -> Self {
        let (w, h) = kind.default_size();
        Widget {
            id,
            kind,
            x,
            y,
            w,
            h,
            place: None,
            options: BTreeMap::new(),
        }
    }

    /// A widget that starts life on the page itself, below whatever is already
    /// there, so adding one never drops it on top of another.
    pub fn placed(id: u32, kind: WidgetKind, x: f32, y: f32, w: f32, h: f32) -> Self {
        let mut widget = Widget::new(id, kind, 0, 0);
        widget.place = Some(Place { x, y, w, h });
        widget.clamp();
        widget
    }

    fn clamp(&mut self) {
        let (min_w, min_h) = self.kind.minimum_size();
        self.w = self.w.clamp(min_w, GRID_COLUMNS);
        self.h = self.h.clamp(min_h, 12);
        self.x = self.x.min(GRID_COLUMNS - self.w.min(GRID_COLUMNS));
        self.y = self.y.min(48);
        if let Some(place) = self.place.as_mut() {
            place.clamp();
            // A widget dragged off the page would be unreachable; keep its
            // top-left inside the area the page can scroll to.
            if place.x > PLACE_MAX || place.y > PLACE_MAX {
                self.place = None;
            }
        }
        // Keys are short in practice; long values (notes, to-do lists) are capped.
        self.options.retain(|key, _| key.chars().count() <= 64);
        for value in self.options.values_mut() {
            if value.chars().count() > MAX_NOTE_CHARS {
                *value = value.chars().take(MAX_NOTE_CHARS).collect();
            }
        }
    }

    pub fn overlaps(&self, other: &Widget) -> bool {
        self.id != other.id
            && self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NewTabConfig {
    pub wallpaper: Wallpaper,
    pub blur: f32,
    pub brightness: f32,
    pub overlay: f32,
    pub show_logo: bool,
    pub show_clock: bool,
    pub show_date: bool,
    pub show_search: bool,
    pub show_quick_links: bool,
    pub align: Align,
    pub layout: LayoutMode,
    pub spacing: f32,
    pub font_scale: f32,
    pub accent: String,
    pub greeting: String,
    /// Grid or free placement for the widgets.
    pub widget_layout: WidgetLayout,
    pub widgets: Vec<Widget>,
    next_id: u32,
}

impl Default for NewTabConfig {
    fn default() -> Self {
        NewTabConfig {
            wallpaper: Wallpaper::Builtin {
                id: "midnight".into(),
            },
            blur: 0.0,
            brightness: 1.0,
            overlay: 0.25,
            show_logo: true,
            show_clock: true,
            show_date: true,
            show_search: true,
            show_quick_links: true,
            align: Align::Center,
            layout: LayoutMode::Stacked,
            spacing: 1.0,
            font_scale: 1.0,
            accent: "#ff3b52".into(),
            greeting: String::new(),
            widget_layout: WidgetLayout::Free,
            widgets: vec![
                Widget::new(1, WidgetKind::Clock, 1, 0),
                Widget::new(2, WidgetKind::Date, 1, 2),
            ],
            next_id: 3,
        }
    }
}

impl NewTabConfig {
    pub fn validate(&mut self) -> Result<(), String> {
        self.wallpaper.validate()?;
        if !(0.0..=40.0).contains(&self.blur) {
            return Err("blur must be between 0 and 40".into());
        }
        if !(0.2..=1.5).contains(&self.brightness) {
            return Err("brightness must be between 0.2 and 1.5".into());
        }
        if !(0.0..=0.9).contains(&self.overlay) {
            return Err("overlay must be between 0 and 0.9".into());
        }
        if !(0.6..=1.6).contains(&self.spacing) {
            return Err("spacing must be between 0.6 and 1.6".into());
        }
        if !(0.75..=1.4).contains(&self.font_scale) {
            return Err("font scale must be between 0.75 and 1.4".into());
        }
        if self.accent.len() != 7 || !self.accent.starts_with('#') {
            return Err("accent must be a #rrggbb colour".into());
        }
        if self.greeting.chars().count() > 120 {
            self.greeting = self.greeting.chars().take(120).collect();
        }
        if self.widgets.len() > MAX_WIDGETS {
            return Err(format!("at most {MAX_WIDGETS} widgets are allowed"));
        }
        let mut seen = std::collections::HashSet::new();
        for widget in &mut self.widgets {
            widget.clamp();
            if !seen.insert(widget.id) {
                return Err("duplicate widget id".into());
            }
            widget.id = widget.id.max(1);
        }
        self.next_id = self
            .next_id
            .max(self.widgets.iter().map(|w| w.id).max().unwrap_or(0) + 1);
        Ok(())
    }

    pub fn add_widget(&mut self, kind: WidgetKind) -> Result<u32, String> {
        if self.widgets.len() >= MAX_WIDGETS {
            return Err(format!("at most {MAX_WIDGETS} widgets are allowed"));
        }
        let id = self.next_id;
        self.next_id += 1;
        let (w, h) = kind.default_size();
        // Find the first free row for this widget rather than stacking them.
        let mut y = 0u16;
        loop {
            let mut candidate = Widget::new(id, kind, 0, y);
            candidate.w = w;
            candidate.h = h;
            let clash = self.widgets.iter().any(|other| candidate.overlaps(other));
            if !clash || y > 40 {
                self.widgets.push(candidate);
                break;
            }
            y += 1;
        }
        Ok(id)
    }

    pub fn remove_widget(&mut self, id: u32) -> bool {
        let before = self.widgets.len();
        self.widgets.retain(|w| w.id != id);
        self.widgets.len() != before
    }

    pub fn move_widget(&mut self, id: u32, x: u16, y: u16) -> bool {
        let Some(widget) = self.widgets.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        widget.x = x;
        widget.y = y;
        widget.clamp();
        true
    }

    pub fn resize_widget(&mut self, id: u32, w: u16, h: u16) -> bool {
        let Some(widget) = self.widgets.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        widget.w = w;
        widget.h = h;
        widget.clamp();
        true
    }

    pub fn set_option(&mut self, id: u32, key: &str, value: &str) -> bool {
        let Some(widget) = self.widgets.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        widget.options.insert(key.to_string(), value.to_string());
        widget.clamp();
        true
    }

    pub fn widget(&self, id: u32) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }

    /// A ready-made board. Ids are reassigned so the next added widget cannot
    /// collide with a preset one.
    pub fn apply_preset(&mut self, preset: &str) -> Result<(), String> {
        let specs: &[(WidgetKind, u16, u16, u16, u16)] = match preset {
            "minimal" => &[(WidgetKind::Clock, 1, 1, 4, 2)],
            "focus" => &[
                (WidgetKind::Clock, 1, 0, 4, 2),
                (WidgetKind::Date, 1, 2, 4, 1),
                (WidgetKind::Todos, 4, 0, 5, 4),
            ],
            "dashboard" => &[
                (WidgetKind::Clock, 0, 0, 4, 2),
                (WidgetKind::Date, 0, 2, 4, 1),
                (WidgetKind::Weather, 8, 0, 4, 3),
                (WidgetKind::Notes, 0, 3, 5, 4),
                (WidgetKind::Todos, 5, 3, 4, 4),
                (WidgetKind::Calendar, 8, 3, 4, 4),
            ],
            "work" => &[
                (WidgetKind::Clock, 0, 0, 3, 2),
                (WidgetKind::WorldClock, 3, 0, 4, 3),
                (WidgetKind::SystemStats, 7, 0, 5, 3),
                (WidgetKind::Bookmarks, 0, 3, 4, 4),
                (WidgetKind::Notes, 4, 3, 5, 4),
                (WidgetKind::Todos, 9, 3, 4, 4),
            ],
            other => return Err(format!("unknown layout preset {other:?}")),
        };
        self.widgets.clear();
        let mut next = 1;
        for (kind, x, y, w, h) in specs {
            let mut widget = Widget::new(next, *kind, *x, *y);
            widget.w = *w;
            widget.h = *h;
            widget.clamp();
            self.widgets.push(widget);
            next += 1;
        }
        self.next_id = next;
        Ok(())
    }

    pub fn reset(&mut self) {
        let defaults = NewTabConfig::default();
        let accent = self.accent.clone();
        *self = defaults;
        self.accent = accent;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        let mut config = NewTabConfig::default();
        config.validate().unwrap();
        assert!(config.widgets.iter().any(|w| w.kind == WidgetKind::Clock));
        assert_eq!(config.layout, LayoutMode::Stacked);
    }

    #[test]
    fn round_trips_through_json() {
        let mut config = NewTabConfig::default();
        config.add_widget(WidgetKind::Notes).unwrap();
        config.wallpaper = Wallpaper::Gradient {
            from: "#101014".into(),
            to: "#2a0b12".into(),
            angle: 160,
        };
        let json = serde_json::to_string(&config).unwrap();
        let back: NewTabConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(config, back);
    }

    #[test]
    fn rejects_nonsense() {
        let mut blur = NewTabConfig { blur: 200.0, ..Default::default() };
        assert!(blur.validate().is_err());

        let mut wallpaper = NewTabConfig {
            wallpaper: Wallpaper::Builtin { id: "no-such".into() },
            ..Default::default()
        };
        assert!(wallpaper.validate().is_err());

        let mut accent = NewTabConfig { accent: "red".into(), ..Default::default() };
        assert!(accent.validate().is_err());
    }

    #[test]
    fn clamping_keeps_widgets_on_the_board() {
        let mut config = NewTabConfig::default();
        let id = config.add_widget(WidgetKind::Weather).unwrap();
        config.resize_widget(id, 99, 99);
        let widget = config.widget(id).unwrap();
        assert!(widget.x + widget.w <= GRID_COLUMNS);
        assert!(widget.h <= 12);
        config.move_widget(id, 50, 50);
        let widget = config.widget(id).unwrap();
        assert!(widget.x + widget.w <= GRID_COLUMNS);
        assert!(widget.y <= 48);
    }

    #[test]
    fn widgets_can_be_added_moved_and_removed() {
        let mut config = NewTabConfig::default();
        let before = config.widgets.len();
        let id = config.add_widget(WidgetKind::Todos).unwrap();
        assert_eq!(config.widgets.len(), before + 1);
        assert!(config.move_widget(id, 4, 6));
        assert!(config.set_option(id, "items", "[{\"text\":\"ship it\"}]"));
        assert_eq!(
            config.widget(id).unwrap().options["items"],
            "[{\"text\":\"ship it\"}]"
        );
        assert!(config.remove_widget(id));
        assert_eq!(config.widgets.len(), before);
        assert!(!config.remove_widget(id));
    }

    #[test]
    fn new_widgets_do_not_overlap() {
        let mut config = NewTabConfig::default();
        for kind in [
            WidgetKind::Weather,
            WidgetKind::Notes,
            WidgetKind::Todos,
            WidgetKind::Calendar,
        ] {
            let id = config.add_widget(kind).unwrap();
            let fresh = config.widget(id).unwrap().clone();
            assert!(
                !config.widgets.iter().any(|other| fresh.overlaps(other)),
                "{kind:?} overlaps another widget"
            );
        }
    }

    #[test]
    fn presets_are_valid() {
        for preset in ["minimal", "focus", "dashboard", "work"] {
            let mut config = NewTabConfig::default();
            config.apply_preset(preset).unwrap();
            config.validate().unwrap();
            assert!(!config.widgets.is_empty());
        }
        let mut config = NewTabConfig::default();
        assert!(config.apply_preset("nope").is_err());
    }

    #[test]
    fn widget_limit_is_enforced() {
        let mut config = NewTabConfig::default();
        while config.widgets.len() < MAX_WIDGETS {
            config.add_widget(WidgetKind::Clock).unwrap();
        }
        assert!(config.add_widget(WidgetKind::Clock).is_err());
    }

    #[test]
    fn every_widget_kind_has_a_size() {
        for kind in WidgetKind::ALL {
            let (w, h) = kind.default_size();
            let (min_w, min_h) = kind.minimum_size();
            assert!(w >= min_w && h >= min_h);
            assert!(w <= GRID_COLUMNS);
            assert!(!kind.label().is_empty());
        }
    }

    #[test]
    fn a_chosen_video_wallpaper_can_be_saved() {
        // The regression: a video picked in the panel is held in the settings as a
        // data URL, and a limit meant for file paths refused it, so the wallpaper
        // vanished on the next start and the page went black.
        let video = Wallpaper::Video {
            path: format!("data:video/mp4;base64,{}", "A".repeat(6_000_000)),
        };
        video.validate().expect("a six megabyte video is accepted");
        let too_big = Wallpaper::Video {
            path: format!("data:video/mp4;base64,{}", "A".repeat(MAX_WALLPAPER_CHARS + 4)),
        };
        assert!(too_big.validate().is_err(), "something larger is refused, with a reason");
        assert!(Wallpaper::Image { path: "C:\\wallpapers\\one.jpg".into() }.validate().is_ok());
        assert!(Wallpaper::Image { path: "x".repeat(5000) }.validate().is_err());
    }

    #[test]
    fn widgets_can_be_placed_anywhere_on_the_page() {
        let mut config = NewTabConfig::default();
        assert_eq!(config.widget_layout, WidgetLayout::Free, "free placement is the default");

        let mut widget = Widget::placed(9, WidgetKind::Weather, 120.4, 88.7, 320.2, 180.9);
        let place = widget.place.expect("a placed widget keeps its position");
        assert_eq!((place.x, place.y), (120.0, 89.0), "positions are whole pixels");
        assert_eq!((place.w, place.h), (320.0, 181.0));

        // A drop at the far corner is kept, even outside a twelve-column grid.
        widget.place = Some(Place { x: 1500.0, y: 900.0, w: 300.0, h: 200.0 });
        config.widgets.push(widget);
        config.validate().unwrap();
        let kept = config.widgets.last().and_then(|w| w.place).expect("kept");
        assert_eq!((kept.x, kept.y), (1500.0, 900.0));

        // Nonsense is pulled back into something drawable rather than refused.
        let broken = Widget::placed(10, WidgetKind::Clock, -40.0, f32::NAN, 4.0, 4.0);
        let fixed = broken.place.expect("still placed");
        assert_eq!((fixed.x, fixed.y), (0.0, 0.0));
        assert!(fixed.w >= 140.0 && fixed.h >= 90.0, "{fixed:?}");

        // And it survives the wire, which is what the page reads.
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["widgetLayout"], serde_json::json!("free"));
        let placed_json = json["widgets"].as_array().unwrap().last().unwrap();
        assert_eq!(placed_json["place"]["x"], serde_json::json!(1500.0));
        assert_eq!(json["widgets"][0]["place"], serde_json::Value::Null);
    }

    #[test]
    fn a_widget_without_a_place_stays_on_the_grid() {
        let widget = Widget::new(3, WidgetKind::Notes, 2, 1);
        assert!(widget.place.is_none());
        let json = serde_json::to_value(&widget).unwrap();
        assert_eq!(json["place"], serde_json::Value::Null);
        // Older layouts have no place field at all and still load.
        let old: Widget = serde_json::from_str(r#"{"id":1,"kind":"clock","x":0,"y":0,"w":4,"h":2}"#).unwrap();
        assert!(old.place.is_none());
    }
}
