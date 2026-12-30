//! Native OS-level file drag-out so files in the Downloads popover can be
//! dragged directly into external applications (Firefox, Explorer, Discord, etc.)
//! or back into Niwami itself.

use std::path::Path;

/// Strips Windows extended-length (`\\?\`) prefixes that Shell APIs reject.
#[cfg(any(windows, test))]
fn strip_verbatim_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        path.to_owned()
    }
}

#[cfg(windows)]
fn normalize_shell_path(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    strip_verbatim_prefix(&canonical.to_string_lossy())
}

/// Starts a native Windows OLE/Shell file drag operation using `SHDoDragDrop`.
///
/// Returns `Ok(true)` if the OS drag loop ran, `Ok(false)` on platforms without
/// native drag-out yet, or `Err` if the file could not be handed to the shell.
#[cfg(windows)]
pub fn start_file_drag(frame: &eframe::Frame, path: &Path) -> Result<bool, String> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::{
        DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, IDropSource, OleInitialize, OleUninitialize,
    };
    use windows::Win32::UI::Shell::{
        BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop,
    };
    use windows::core::HSTRING;

    if !path.exists() {
        return Err("File no longer exists on disk".to_owned());
    }

    let hwnd = frame
        .window_handle()
        .ok()
        .and_then(|handle| match handle.as_raw() {
            RawWindowHandle::Win32(win32) => Some(HWND(win32.hwnd.get() as *mut _)),
            _ => None,
        });

    let shell_path = HSTRING::from(normalize_shell_path(path));

    // SAFETY: runs on the UI (STA) thread with a live HWND; OleInitialize is
    // balanced with OleUninitialize only when it succeeded.
    unsafe {
        let ole_ok = OleInitialize(None).is_ok();
        let res = (|| -> windows::core::Result<()> {
            let item: IShellItem = SHCreateItemFromParsingName(&shell_path, None)?;
            let data_object: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
            let effects = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0);
            let _ = SHDoDragDrop(hwnd, &data_object, None::<&IDropSource>, effects);
            Ok(())
        })();
        if ole_ok {
            OleUninitialize();
        }
        res.map_err(|error| format!("Could not start file drag: {error}"))?;
    }
    Ok(true)
}

/// Non-Windows fallback: returns `Ok(false)` so the caller keeps the in-app drag.
#[cfg(not(windows))]
pub fn start_file_drag(_frame: &eframe::Frame, _path: &Path) -> Result<bool, String> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::strip_verbatim_prefix;

    #[test]
    fn strips_verbatim_prefixes() {
        assert_eq!(
            strip_verbatim_prefix(r"\\?\C:\Users\test\photo.jpg"),
            r"C:\Users\test\photo.jpg"
        );
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\server\share\doc.pdf"),
            r"\\server\share\doc.pdf"
        );
        assert_eq!(
            strip_verbatim_prefix(r"C:\Users\test\photo.jpg"),
            r"C:\Users\test\photo.jpg"
        );
    }
}
