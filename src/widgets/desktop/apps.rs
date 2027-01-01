//! A native file picker runs on its own STA. Never interpret a saved path as
//! a command line, URL or document. Only launch a slot on an explicit click.
use super::{Path, PathBuf, Receiver, Reply, mpsc};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    Common::COMDLG_FILTERSPEC, FOS_FORCEFILESYSTEM, FOS_NODEREFERENCELINKS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Result, w};

pub(super) fn allowed(path: &Path) -> bool {
    path.is_absolute()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("lnk"))
}
fn pick() -> Result<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NODEREFERENCELINKS)?;
        dialog.SetTitle(w!("Add an app to Quick access"))?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
            pszName: w!("Apps and shortcuts"),
            pszSpec: w!("*.exe;*.lnk"),
        }])?;
        dialog.Show(None)?;
        let raw = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = raw.to_string();
        CoTaskMemFree(Some(raw.0 as *const _));
        Ok(PathBuf::from(path?))
    }
}
pub(super) fn open(index: usize, path: Option<PathBuf>) -> Receiver<Reply> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("widget-app".into()).spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return;
        }
        let result = match path {
            Some(path) => Reply::Launched(
                allowed(&path)
                    && path.is_file()
                    && ShellExecuteW(None, w!("open"), &HSTRING::from(path.as_os_str()), None, None, SW_SHOWNORMAL).0 as isize > 32,
            ),
            None => Reply::Choice(index, pick().ok()),
        };
        CoUninitialize();
        let _ = tx.send(result);
    });
    rx
}

/// Fill only empty slots. Dropping files never executes them.
pub(super) fn add(slots: &mut [Option<PathBuf>; 4], paths: impl IntoIterator<Item = PathBuf>) -> usize {
    let mut count = 0;
    for path in paths {
        if !allowed(&path) || slots.iter().flatten().any(|old| old == &path) {
            continue;
        }
        let Some(slot) = slots.iter_mut().find(|s| s.is_none()) else { break };
        *slot = Some(path);
        count += 1;
    }
    count
}
pub(super) fn dropped(handle: windows::Win32::Foundation::WPARAM) -> Vec<PathBuf> {
    use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
    unsafe {
        let drop = HDROP(handle.0 as *mut _);
        let count = DragQueryFileW(drop, u32::MAX, None).min(64);
        let mut paths = vec![];
        for i in 0..count {
            let n = DragQueryFileW(drop, i, None) as usize;
            let mut buffer = vec![0; n + 1];
            if DragQueryFileW(drop, i, Some(&mut buffer)) as usize == n {
                if let Ok(s) = String::from_utf16(&buffer[..n]) {
                    paths.push(PathBuf::from(s));
                }
            }
        }
        DragFinish(drop);
        paths
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drops_only_fill_vacancies() {
        let mut slots = Default::default();
        let files =
            ["One.exe", "One.exe", "Bad.txt", "Two.lnk", "Three.exe", "Four.exe", "Extra.exe"].map(|f| PathBuf::from(r"C:\Apps").join(f));
        assert_eq!(add(&mut slots, files.clone()), 4);
        assert_eq!(slots[0].as_ref(), Some(&files[0]));
        assert_eq!(slots[3].as_ref(), Some(&files[5]));
        assert_eq!(add(&mut slots, files), 0);
    }
}
