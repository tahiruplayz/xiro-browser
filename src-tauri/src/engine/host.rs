//! One child window per tab, holding that tab's WebView2 controller.

use std::sync::Once;

use crate::log_error;

use windows::{
    core::{w, BOOL, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{ClientToScreen, CreateSolidBrush},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, EnumChildWindows, GetClassNameW, GetParent,
            GetTopWindow, GetWindow, GetWindowLongPtrW, GetWindowRect, IsWindow, RegisterClassW, SetWindowLongPtrW,
            SetWindowPos, ShowWindow, GWL_STYLE, GW_HWNDNEXT, HWND_TOP, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNA, WINDOW_EX_STYLE,
            WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_VISIBLE,
        },
    },
};

const CLASS_NAME: &str = "XiroTabHost";
const CLASS: PCWSTR = w!("XiroTabHost");
static REGISTER: Once = Once::new();

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn instance() -> HINSTANCE {
    // SAFETY: handle of the running executable.
    unsafe { GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).unwrap_or_default() }
}

pub(super) struct HostWindow(HWND);

impl HostWindow {
    pub(super) fn create(parent: HWND) -> windows::core::Result<Self> {
        REGISTER.call_once(|| {
            let class = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance(),
                lpszClassName: CLASS,
                // Matches the #09090B chrome so resizing never flashes white.
                hbrBackground: unsafe { CreateSolidBrush(COLORREF(0x000B_0909)) },
                ..Default::default()
            };
            // SAFETY: registering a window class once.
            unsafe { RegisterClassW(&class) };
        });
        // Created hidden; the engine shows it when the tab becomes active.
        // SAFETY: `parent` is the live Tauri main window.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                PCWSTR::null(),
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                Some(instance()),
                None,
            )?
        };
        Ok(HostWindow(hwnd))
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.0
    }
}

impl Drop for HostWindow {
    fn drop(&mut self) {
        // SAFETY: we own the window; it may already be gone with its parent.
        unsafe {
            if IsWindow(Some(self.0)).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

pub(super) fn set_bounds(hwnd: HWND, rect: RECT) {
    // SAFETY: plain window positioning.
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    };
}

/// Shows (on top of the chrome WebView's window) or hides a tab host.
pub(super) fn show(hwnd: HWND, visible: bool) {
    // SAFETY: plain window operations.
    unsafe {
        let _ = ShowWindow(hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
        if visible {
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

/// Stops `hwnd` from drawing into sibling windows stacked above it.
pub(super) fn clip_siblings(hwnd: HWND) {
    // SAFETY: a style change on a live window of the UI thread.
    let applied = unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_CLIPSIBLINGS.0 as isize);
        let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        SetWindowPos(hwnd, None, 0, 0, 0, 0, flags)
    };
    if let Err(e) = applied {
        log_error!("cannot clip window to its siblings: {e}");
    }
}

/// Child windows of `parent` from the top of the stack down:
/// `(handle, class name, style)`.
pub(super) fn stacking(parent: HWND) -> Vec<(isize, String, u32)> {
    let mut windows = Vec::new();
    // SAFETY: reading window relations, classes and styles.
    unsafe {
        let mut next = GetTopWindow(Some(parent)).ok();
        while let Some(hwnd) = next {
            let mut name = [0u16; 64];
            let len = GetClassNameW(hwnd, &mut name);
            let class = String::from_utf16_lossy(&name[..len.max(0) as usize]);
            windows.push((hwnd.0 as isize, class, GetWindowLongPtrW(hwnd, GWL_STYLE) as u32));
            next = GetWindow(hwnd, GW_HWNDNEXT).ok();
        }
    }
    windows
}

/// Whether the window has the visible style (independent of the parent).
pub(super) fn is_shown(hwnd: HWND) -> bool {
    // SAFETY: reading a window style.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    style as u32 & WS_VISIBLE.0 != 0
}

/// `(x, y, width, height)` of `hwnd` in `parent`'s client coordinates.
pub(super) fn rect_in_parent(hwnd: HWND, parent: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut rect = RECT::default();
    let mut origin = POINT::default();
    // SAFETY: reading window geometry.
    unsafe {
        GetWindowRect(hwnd, &mut rect).ok()?;
        ClientToScreen(parent, &mut origin).ok().ok()?;
    }
    Some((rect.left - origin.x, rect.top - origin.y, rect.right - rect.left, rect.bottom - rect.top))
}

struct Count {
    parent: HWND,
    hosts: usize,
}

unsafe extern "system" fn count_hosts(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let count = &mut *(lparam.0 as *mut Count);
    if GetParent(hwnd).ok() == Some(count.parent) {
        let mut name = [0u16; 32];
        let len = GetClassNameW(hwnd, &mut name);
        if String::from_utf16_lossy(&name[..len.max(0) as usize]) == CLASS_NAME {
            count.hosts += 1;
        }
    }
    true.into()
}

/// Number of tab host windows that currently exist under `parent`.
pub(super) fn count_children(parent: HWND) -> usize {
    let mut count = Count { parent, hosts: 0 };
    // SAFETY: the callback only runs during this call.
    let _ = unsafe {
        EnumChildWindows(Some(parent), Some(count_hosts), LPARAM(&mut count as *mut Count as isize))
    };
    count.hosts
}
