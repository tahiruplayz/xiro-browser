//! Gives the window a real resize frame.
//!
//! XIRO's window has no caption: the UI WebView and the tab hosts are child
//! windows that cover the whole client area, so when the mouse is at the edge of
//! the window Windows asks *them* what is under the cursor and never reaches the
//! frame. The answer here is `HTTRANSPARENT` for a narrow band along the edge:
//! the system then continues to the top-level window, whose own handler (Tauri's)
//! answers `HTLEFT`, `HTBOTTOMRIGHT` and so on, so dragging the border resizes the
//! window natively — with the system's own cursor, snap and minimum sizes.
//!
//! Only the outer few pixels are affected; everything inside keeps its clicks.

use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            EnumChildWindows, GetClientRect, GetParent, HTTRANSPARENT, WM_NCDESTROY, WM_NCHITTEST,
        },
    },
};

/// How wide the grab band is, in physical pixels.
const BORDER: i32 = 6;
const SUBCLASS_ID: usize = 0x5849_4652;

/// A point in the parent's client space, plus its client rectangle.
fn client_point(parent: HWND, mut point: POINT) -> Option<(i32, i32, RECT)> {
    let mut rect = RECT::default();
    // SAFETY: both calls take out-parameters we own.
    unsafe {
        if !ClientToScreen(parent, &mut point).as_bool() {
            return None;
        }
        if GetClientRect(parent, &mut rect).is_err() {
            return None;
        }
    }
    Some((point.x, point.y, rect))
}

fn is_on_frame(parent: HWND, screen: POINT) -> bool {
    let Some((x, y, rect)) = client_point(parent, screen) else { return false };
    x < BORDER || y < BORDER || x >= rect.right - BORDER || y >= rect.bottom - BORDER
}

unsafe extern "system" fn frame_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_NCHITTEST {
        // SAFETY: reading our own window tree.
        let parent = unsafe { GetParent(hwnd) };
        if let Ok(parent) = parent {
            let x = (lparam.0 & 0xffff) as u16 as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as u16 as i16 as i32;
            if is_on_frame(parent, POINT { x, y }) {
                return LRESULT(HTTRANSPARENT as isize);
            }
        }
    } else if msg == WM_NCDESTROY {
        // SAFETY: removing our own subclass while the window is being destroyed.
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(frame_proc), SUBCLASS_ID) };
    }
    // SAFETY: the remaining message handling belongs to the window's own proc.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Makes one child window let the frame through.
pub fn install(hwnd: HWND) {
    // SAFETY: subclassing a window that belongs to this thread.
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(frame_proc), SUBCLASS_ID, 0);
    }
}

unsafe extern "system" fn enum_proc(hwnd: HWND, _data: LPARAM) -> windows::core::BOOL {
    install(hwnd);
    true.into()
}

/// Subclasses every child of the window: the UI WebView, the tab hosts and the
/// popups. Cheap enough to repeat whenever one of them is created.
pub fn install_all(root: HWND) {
    // SAFETY: enumerating the children of our own window on its thread.
    unsafe {
        let _ = EnumChildWindows(Some(root), Some(enum_proc), LPARAM(0));
    }
}
