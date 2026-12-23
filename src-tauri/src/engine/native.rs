//! Small wrappers around Windows shell features: opening files, the folder and
//! file pickers, and the Downloads folder.

use std::{os::windows::process::CommandExt, path::PathBuf};

use windows::{
    core::{w, IUnknown, IUnknown_Vtbl, Interface, HRESULT, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::HWND,
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
        UI::{
            Shell::{
                FOLDERID_Downloads, FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
                SHCreateItemFromParsingName, SHGetKnownFolderPath, ShellExecuteW, FOS_FORCEFILESYSTEM,
                FOS_PICKFOLDERS, KF_FLAG_DEFAULT, SIGDN_FILESYSPATH,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
};

use crate::log_error;

/// Opens a file or folder with its default application.
pub fn shell_open(path: &str) -> Result<(), String> {
    // SAFETY: all strings are null-terminated and outlive the call.
    let result = unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
    };
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(format!("Windows could not open the file (error {})", result.0 as usize))
    }
}

/// Opens Explorer with the file selected.
pub fn show_in_folder(path: &str) -> Result<(), String> {
    // Windows paths cannot contain quotes, so this quoting is exact.
    std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", path.replace('"', "")))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot open Explorer: {e}"))
}

fn take_path(path: PWSTR) -> Option<PathBuf> {
    // SAFETY: a null-terminated string allocated by the shell.
    let text = unsafe { path.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    text.map(PathBuf::from)
}

pub fn downloads_folder() -> Option<PathBuf> {
    // SAFETY: the result is freed by `take_path`.
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) };
    path.ok().and_then(take_path)
}

fn result_path(item: windows::core::Result<IShellItem>) -> Option<PathBuf> {
    // SAFETY: the display name is freed by `take_path`.
    item.and_then(|i| unsafe { i.GetDisplayName(SIGDN_FILESYSPATH) }).ok().and_then(take_path)
}

fn shell_item(path: &str) -> Option<IShellItem> {
    // SAFETY: the string outlives the call.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()
}

/// Modal folder picker. Call only from a deferred task, never from inside a
/// WebView2 event.
pub fn pick_folder(owner: Option<HWND>) -> Option<PathBuf> {
    // SAFETY: COM is initialised on the UI thread; standard dialog usage.
    unsafe {
        let dialog: IFileOpenDialog = match CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) {
            Ok(d) => d,
            Err(e) => {
                log_error!("cannot create the folder picker: {e}");
                return None;
            }
        };
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        dialog.Show(owner).ok()?;
        result_path(dialog.GetResult())
    }
}

/// `COMDLG_FILTERSPEC`.
#[repr(C)]
struct FileFilter {
    name: PCWSTR,
    pattern: PCWSTR,
}

/// The first two methods of `IFileDialog`, enough to set the file types
/// without the large `Win32_UI_Shell_Common` bindings.
#[allow(non_snake_case)]
mod com {
    use super::{FileFilter, IUnknown, IUnknown_Vtbl, HRESULT, HWND};

    #[windows::core::interface("42f85136-db7e-439c-85f1-e4075d135fc8")]
    pub unsafe trait IFileTypes: IUnknown {
        pub unsafe fn Show(&self, owner: HWND) -> HRESULT;
        pub unsafe fn SetFileTypes(&self, count: u32, filters: *const FileFilter) -> HRESULT;
    }
}
use com::IFileTypes;

/// Picks an existing bookmark file.
pub fn pick_bookmark_file(owner: Option<HWND>) -> Option<PathBuf> {
    // SAFETY: as above; the filter strings are static.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filters = [
            FileFilter { name: w!("Bookmark files"), pattern: w!("*.html;*.htm") },
            FileFilter { name: w!("All files"), pattern: w!("*.*") },
        ];
        if let Ok(types) = dialog.cast::<IFileTypes>() {
            let _ = types.SetFileTypes(filters.len() as u32, filters.as_ptr());
        }
        dialog.Show(owner).ok()?;
        result_path(dialog.GetResult())
    }
}

/// Asks where to save a file. `dir` is the folder shown first.
pub fn pick_save_file(owner: Option<HWND>, name: &str, dir: Option<&str>) -> Option<PathBuf> {
    // SAFETY: as above.
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetFileName(&HSTRING::from(name)).ok()?;
        if let Some(ext) = name.rsplit_once('.').map(|(_, e)| e) {
            let _ = dialog.SetDefaultExtension(&HSTRING::from(ext));
        }
        if let Some(folder) = dir.and_then(shell_item) {
            let _ = dialog.SetFolder(&folder);
        }
        dialog.Show(owner).ok()?;
        result_path(dialog.GetResult())
    }
}
