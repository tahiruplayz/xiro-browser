//! Platform-independent browser logic.
//!
//! Nothing in this crate talks to WebView2 or the operating system, so it can be
//! unit-tested on any platform. The Windows engine (`src-tauri/src/engine`) owns
//! the native WebViews and keeps them in sync with [`tabs::TabStrip`].

pub mod address;
pub mod bookmarks_html;
pub mod downloads;
pub mod import;
pub mod internal;
pub mod newtab;
pub mod permissions;
pub mod policy;
pub mod profiles;
pub mod protocol;
pub mod searchsvc;
pub mod session;
pub mod settings;
pub mod shortcuts;
pub mod sysinfo;
pub mod store;
pub mod tabs;
pub mod time;
