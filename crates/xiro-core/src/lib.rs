//! Platform-independent browser logic.
//!
//! Nothing in this crate talks to WebView2 or the operating system, so it can be
//! unit-tested on any platform. The Windows engine (`src-tauri/src/engine`) owns
//! the native WebViews and keeps them in sync with [`tabs::TabStrip`].

pub mod address;
pub mod policy;
pub mod tabs;
