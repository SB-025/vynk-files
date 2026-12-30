//! Opening files, Windows' own right-click menu, and dragging files out. Menu extensions of other programs run here,
//! on a thread of their own, so a slow one cannot freeze the window.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, OleInitialize};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LBUTTON, VK_RBUTTON, VK_SHIFT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, BHID_SFUIObject, CMF_NORMAL, CMINVOKECOMMANDINFO, IContextMenu, IContextMenu2, IContextMenu3, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
    SHParseDisplayName, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCSTR, PCWSTR, w};

use crate::ops::{OpError, on_shell_thread};
use crate::paths::{shell_safe, wide};

type Job = Box<dyn FnOnce(HWND) + Send>;

struct ShellThread {
    hwnd: isize,
    jobs: mpsc::Sender<Job>,
}

thread_local! {
    static JOBS: RefCell<Option<mpsc::Receiver<Job>>> = const { RefCell::new(None) };
    /// The open menu: submenus such as "Send to" fill themselves through it.
    static MENU: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
}

const WM_JOB: u32 = WM_APP + 1;

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_JOB => {
            let job = JOBS.with_borrow(|r| r.as_ref().and_then(|r| r.try_recv().ok()));
            if let Some(job) = job {
                job(hwnd);
            }
            LRESULT(0)
        }
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR => {
            let menu = MENU.with_borrow(|m| m.clone());
            if let Some(m) = menu {
                if let Ok(m3) = m.cast::<IContextMenu3>() {
                    let mut out = LRESULT(0);
                    if unsafe { m3.HandleMenuMsg2(msg, wp, lp, Some(&mut out)) }.is_ok() {
                        return out;
                    }
                } else if let Ok(m2) = m.cast::<IContextMenu2>()
                    && unsafe { m2.HandleMenuMsg(msg, wp, lp) }.is_ok()
                {
                    return LRESULT(0);
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn shell_thread() -> &'static ShellThread {
    static T: OnceLock<ShellThread> = OnceLock::new();
    T.get_or_init(|| {
        let (jobs, rx) = mpsc::channel::<Job>();
        let (tx, ready) = mpsc::channel();
        std::thread::Builder::new()
            .name("shell".into())
            .spawn(move || unsafe {
                let _ = OleInitialize(None);
                JOBS.set(Some(rx));
                let inst = GetModuleHandleW(None).unwrap_or_default();
                let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("VynKShellOwner"), ..Default::default() };
                RegisterClassW(&class);
                let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class.lpszClassName, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None);
                let _ = tx.send(hwnd.map(|h| h.0 as isize).unwrap_or(0));
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .expect("the shell thread starts");
        ShellThread { hwnd: ready.recv().unwrap_or(0), jobs }
    })
}

fn call<T: Send + 'static>(f: impl FnOnce(HWND) -> Result<T, OpError> + Send + 'static) -> Result<T, OpError> {
    let t = shell_thread();
    let gone = || OpError::Refused("Windows didn't answer.".into());
    let (tx, rx) = mpsc::channel();
    t.jobs.send(Box::new(move |h| drop(tx.send(f(h))))).map_err(|_| gone())?;
    unsafe { PostMessageW(Some(HWND(t.hwnd as *mut _)), WM_JOB, WPARAM(0), LPARAM(0))? };
    rx.recv().map_err(|_| gone())?
}

/// Opens a file with its usual program.
pub fn open(path: PathBuf) -> Result<(), OpError> {
    if !shell_safe(&path) {
        return Err(OpError::Refused("Windows can't open a name that ends with a dot or a space.".into()));
    }
    call(move |_| {
        let file = wide(&path);
        let dir = wide(path.parent().unwrap_or(Path::new("")));
        let r = unsafe { ShellExecuteW(None, PCWSTR::null(), PCWSTR(file.as_ptr()), None, PCWSTR(dir.as_ptr()), SW_SHOWNORMAL) }.0 as isize;
        match r {
            33.. => Ok(()),
            2 | 3 => Err(OpError::Refused("This file doesn't exist any more.".into())),
            5 => Err(OpError::Refused("Windows didn't allow this file to be opened.".into())),
            31 => Err(OpError::Refused("No program is set to open this kind of file. Right-click it and choose \"More options\" to pick one.".into())),
            code => Err(OpError::Refused(format!("Windows couldn't open this file (error {code})."))),
        }
    })
}

struct IdLists(Vec<*const ITEMIDLIST>);
impl Drop for IdLists {
    fn drop(&mut self) {
        for p in &self.0 {
            unsafe { CoTaskMemFree(Some(p.cast())) };
        }
    }
}

fn items(paths: &[PathBuf]) -> Result<IShellItemArray, OpError> {
    let mut ids = IdLists(Vec::with_capacity(paths.len()));
    for p in paths {
        if !shell_safe(p) {
            return Err(OpError::Refused("Windows can't handle a name that ends with a dot or a space.".into()));
        }
        let mut id = std::ptr::null_mut();
        let w = wide(p);
        unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut id, 0, None)? };
        ids.0.push(id);
    }
    Ok(unsafe { SHCreateShellItemArrayFromIDLists(&ids.0)? })
}

/// Windows' window for choosing a folder. None when it was closed.
pub fn pick_folder(window: isize) -> Result<Option<PathBuf>, OpError> {
    use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    crate::ops::on_shell_thread(|| unsafe {
        let d: IFileOpenDialog = windows::Win32::System::Com::CoCreateInstance(&FileOpenDialog, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER)?;
        d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        match d.Show(Some(HWND(window as *mut _))) {
            Err(e) if e.code() == windows::Win32::Foundation::ERROR_CANCELLED.to_hresult() => return Ok(None),
            r => r?,
        }
        let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(name.to_hstring().to_os_string());
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0.cast()));
        Ok(Some(path))
    })
}

/// Shows Windows' menu for `paths` (all in one folder) at the mouse pointer and runs what is chosen.
pub fn show_menu(paths: Vec<PathBuf>, window: isize) -> Result<(), OpError> {
    call(move |owner| unsafe {
        let menu: IContextMenu = items(&paths)?.BindToHandler(None, &BHID_SFUIObject)?;
        let popup = CreatePopupMenu()?;
        let result = (|| {
            menu.QueryContextMenu(popup, 0, 1, 0x7FFF, CMF_NORMAL).ok()?;
            let mut at = POINT::default();
            GetCursorPos(&mut at)?;
            MENU.set(Some(menu.clone()));
            // without this the menu stays open when the user clicks elsewhere
            let _ = SetForegroundWindow(owner);
            let chosen = TrackPopupMenuEx(popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, owner, None).0;
            let _ = SetForegroundWindow(HWND(window as *mut _));
            if chosen > 0 {
                let info = CMINVOKECOMMANDINFO {
                    cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd: HWND(window as *mut _),
                    lpVerb: PCSTR((chosen - 1) as usize as *const u8),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                menu.InvokeCommand(&info)?;
            }
            Ok(())
        })();
        MENU.set(None);
        let _ = DestroyMenu(popup);
        result
    })
}

/// Drags files out to any program; returns when the mouse button is let go.
///
/// Windows' drag loop holds up the thread it runs on. On the window's own thread that froze the window for the whole drag, and the
/// folder under the pointer was never highlighted. So it gets a thread of its own, which shares the window's mouse input.
pub fn drag(paths: &[PathBuf], window: isize) -> Result<(), OpError> {
    on_shell_thread(|| unsafe {
        let data: IDataObject = items(paths)?.BindToHandler(None, &BHID_DataObject)?;
        let (own, ui) = (GetCurrentThreadId(), GetWindowThreadProcessId(HWND(window as *mut _), None));
        AttachThreadInput(own, ui, true).ok()?;
        // A quick flick can be over before we get here. Windows would then drop at once, on whatever is under the pointer.
        // (GetAsyncKeyState reads the physical button, which left-handed people have swapped)
        let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        let result = if GetAsyncKeyState(button.0 as i32) < 0 {
            // Whatever the target answers, nothing is deleted here: a target that moves files does that itself.
            SHDoDragDrop(None, &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK).map(|_| ())
        } else {
            Ok(())
        };
        let _ = AttachThreadInput(own, ui, false);
        Ok(result?)
    })
}

/// Whether Ctrl and Shift are held right now.
pub fn modifiers() -> (bool, bool) {
    let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } < 0;
    (down(VK_CONTROL), down(VK_SHIFT))
}

pub fn window_exists(hwnd: isize) -> bool {
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(windows::Win32::Foundation::HWND(hwnd as *mut _))).as_bool() }
}
