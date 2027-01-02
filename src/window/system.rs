//! Windows' own dialogs.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::mpsc;
use windows::Win32::Foundation::{HWND, LPARAM, S_FALSE, S_OK, WPARAM};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL, SendMessageW,
};
use windows::core::{HRESULT, HSTRING, PCWSTR, Result, w};

const SOUNDS: PCWSTR = w!(
    "*.mp3;*.wav;*.ogg;*.oga;*.opus;*.flac;*.m4a;*.aac;*.wma;*.aiff;*.aif;*.mp4;*.webm;*.mkv;*.mov"
);

/// Lets the user choose sounds, and calls back if anything was chosen.
pub fn pick_sounds(done: impl FnOnce(Vec<PathBuf>) + Send + 'static) {
    let filters = [
        COMDLG_FILTERSPEC { pszName: w!("Sounds and videos"), pszSpec: SOUNDS },
        COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
    ];
    pick_files(w!("Add sounds"), filters, FOS_ALLOWMULTISELECT, done);
}

/// Lets the user choose one program, and calls back if they did.
pub fn pick_program(done: impl FnOnce(PathBuf) + Send + 'static) {
    let filters = [COMDLG_FILTERSPEC { pszName: w!("Programs"), pszSpec: w!("*.exe") }];
    pick_files(w!("Choose a program"), filters, FILEOPENDIALOGOPTIONS(0), |paths| {
        if let Some(path) = paths.into_iter().next() {
            done(path);
        }
    });
}

/// Opens the file picker without blocking the window, and calls back if anything was chosen.
fn pick_files<const N: usize>(
    title: PCWSTR,
    filters: [COMDLG_FILTERSPEC; N],
    options: FILEOPENDIALOGOPTIONS,
    done: impl FnOnce(Vec<PathBuf>) + Send + 'static,
) {
    /// The texts are part of the program, so any thread may read them.
    struct Texts<const N: usize>(PCWSTR, [COMDLG_FILTERSPEC; N]);
    unsafe impl<const N: usize> Send for Texts<N> {}
    let texts = Texts(title, filters);
    // The user just clicked in our window, so that's normally the one in front.
    let owner = unsafe {
        let front = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(front, Some(&mut pid));
        if pid == std::process::id() { front.0 as isize } else { 0 }
    };
    let _ = std::thread::Builder::new().name("picker".into()).spawn(move || {
        let texts = texts;
        let Texts(title, filters) = &texts;
        if let Ok(paths) = pick(owner, *title, filters, options)
            && !paths.is_empty()
        {
            done(paths);
        }
    });
}

fn pick(
    owner: isize,
    title: PCWSTR,
    filters: &[COMDLG_FILTERSPEC],
    options: FILEOPENDIALOGOPTIONS,
) -> Result<Vec<PathBuf>> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        dialog.SetOptions(dialog.GetOptions()? | options | FOS_FILEMUSTEXIST)?;
        dialog.SetTitle(title)?;
        dialog.SetFileTypes(filters)?;
        let owner = HWND(owner as *mut _);
        dialog.Show((!owner.is_invalid()).then_some(owner))?;
        let items = dialog.GetResults()?;
        let mut paths = Vec::new();
        for i in 0..items.GetCount()? {
            let name = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            paths.push(crate::audio::devices::take_pwstr(name).into());
        }
        Ok(paths)
    }
}

/// Whether files can be dropped onto the window.
pub fn takes_files() -> bool {
    true
}

pub fn open_url(url: &str) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL);
    }
}

pub fn message(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("Eternal Voice"), MB_ICONERROR);
    }
}

/// A question with two answers.
#[derive(Default)]
pub struct Dialog<'a> {
    pub heading: &'a str,
    pub text: &'a str,
    pub footer: &'a str,
    pub yes: &'a str,
    pub no: &'a str,
    /// Enter answers yes.
    pub yes_first: bool,
    /// Gets the href of a link in the footer that was clicked.
    pub link: Option<&'a dyn Fn(&str)>,
}

const YES: i32 = 101;
const NO: i32 = 102;

/// Shows it and returns whether the answer was yes.
pub fn ask(d: &Dialog) -> bool {
    let texts = [d.heading, d.text, d.footer, d.yes, d.no].map(HSTRING::from);
    let p = texts.each_ref().map(|t| PCWSTR(t.as_ptr()));
    let buttons =
        [TASKDIALOG_BUTTON { nButtonID: YES, pszButtonText: p[3] }, TASKDIALOG_BUTTON { nButtonID: NO, pszButtonText: p[4] }];
    // Without a "no", there's only something to read.
    let buttons = &buttons[..if d.no.is_empty() { 1 } else { 2 }];
    let mut config = dialog_config(p[0], p[1]);
    config.dwFlags = TDF_SIZE_TO_CONTENT | TDF_ENABLE_HYPERLINKS | TDF_ALLOW_DIALOG_CANCELLATION;
    if !d.footer.is_empty() {
        config.pszFooter = p[2];
    }
    config.cButtons = buttons.len() as u32;
    config.pButtons = buttons.as_ptr();
    config.nDefaultButton = if d.yes_first || d.no.is_empty() { YES } else { NO };
    config.pfCallback = Some(clicked);
    config.lpCallbackData = &raw const d.link as isize;
    let mut answer = 0;
    unsafe {
        let _ = TaskDialogIndirect(&config, Some(&mut answer), None, None);
    }
    answer == YES
}

/// Something to read, with a button to close it.
pub fn tell(heading: &str, text: &str) {
    ask(&Dialog { heading, text, yes: "OK", ..Default::default() });
}

extern "system" fn clicked(_: HWND, what: u32, _: WPARAM, lp: LPARAM, data: isize) -> HRESULT {
    if TASKDIALOG_NOTIFICATIONS(what as i32) == TDN_HYPERLINK_CLICKED {
        let link = unsafe { &*(data as *const Option<&dyn Fn(&str)>) };
        if let (Some(link), Ok(href)) = (link, unsafe { PCWSTR(lp.0 as *const u16).to_string() }) {
            link(&href);
        }
    }
    S_OK
}

struct Progress {
    ready: mpsc::Sender<isize>,
    done: AtomicBool,
}

/// Shows that something is going on until `work` is finished. `work` gets the dialog's window.
pub fn busy<T: Send>(heading: &str, text: &str, work: impl FnOnce(HWND) -> T + Send) -> T {
    let (ready, window) = mpsc::channel();
    let progress = Progress { ready, done: AtomicBool::new(false) };
    let texts = [heading, text].map(HSTRING::from);
    std::thread::scope(|s| {
        let done = &progress.done;
        let worker = s.spawn(move || {
            // If the dialog can't open, the work still has to happen.
            let window = window.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(0);
            let result = work(HWND(window as *mut _));
            done.store(true, Release);
            result
        });
        let mut config = dialog_config(PCWSTR(texts[0].as_ptr()), PCWSTR(texts[1].as_ptr()));
        config.dwFlags = TDF_SIZE_TO_CONTENT | TDF_SHOW_MARQUEE_PROGRESS_BAR | TDF_CALLBACK_TIMER;
        config.dwCommonButtons = TDCBF_CLOSE_BUTTON;
        config.pfCallback = Some(ticked);
        config.lpCallbackData = &raw const progress as isize;
        unsafe {
            let _ = TaskDialogIndirect(&config, None, None, None);
        }
        worker.join().expect("the work doesn't panic")
    })
}

extern "system" fn ticked(hwnd: HWND, what: u32, _: WPARAM, _: LPARAM, data: isize) -> HRESULT {
    const CLOSE: WPARAM = WPARAM(8);
    let progress = unsafe { &*(data as *const Progress) };
    let done = progress.done.load(Acquire);
    let send = |message: TASKDIALOG_MESSAGES, wp, lp| unsafe { SendMessageW(hwnd, message.0 as u32, Some(wp), Some(LPARAM(lp))) };
    match TASKDIALOG_NOTIFICATIONS(what as i32) {
        TDN_CREATED => {
            send(TDM_SET_PROGRESS_BAR_MARQUEE, WPARAM(1), 0);
            send(TDM_ENABLE_BUTTON, CLOSE, 0);
            let _ = progress.ready.send(hwnd.0 as isize);
        }
        TDN_TIMER if done => {
            send(TDM_ENABLE_BUTTON, CLOSE, 1);
            send(TDM_CLICK_BUTTON, CLOSE, 0);
        }
        // It can't be closed before the work is done.
        TDN_BUTTON_CLICKED if !done => return S_FALSE,
        _ => {}
    }
    S_OK
}

fn dialog_config(heading: PCWSTR, text: PCWSTR) -> TASKDIALOGCONFIG {
    TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        pszWindowTitle: w!("Eternal Voice"),
        pszMainInstruction: heading,
        pszContent: text,
        ..Default::default()
    }
}

/// Gives this process's main window the icon in `style`, both the small one in the title bar and
/// the large one in the taskbar. egui only changes the small one once the window exists. Returns
/// whether the window was found.
pub fn set_window_icon(style: usize) -> bool {
    use std::sync::Mutex;
    use windows::Win32::Foundation::{FALSE, TRUE};
    use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, EnumWindows, GW_OWNER, GetSystemMetrics, GetWindow, HICON, ICON_BIG,
        ICON_SMALL, ICONINFO, IsWindowVisible, SM_CXICON, SM_CXSMICON, WM_SETICON,
    };
    // The icons this function made before, to be let go once they're replaced.
    static MADE: Mutex<Vec<isize>> = Mutex::new(Vec::new());

    struct Job {
        big: HICON,
        small: HICON,
        found: bool,
    }
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
        let job = unsafe { &mut *(lp.0 as *mut Job) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        // A dialog, such as the file picker, belongs to the main window, which belongs to no one.
        let main = unsafe { GetWindow(hwnd, GW_OWNER) }.unwrap_or_default().is_invalid();
        if pid == std::process::id() && main && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            for (which, icon) in [(ICON_BIG, job.big), (ICON_SMALL, job.small)] {
                unsafe { SendMessageW(hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(icon.0 as isize))) };
            }
            job.found = true;
        }
        if job.found { FALSE } else { TRUE }
    }
    let make = |size: i32| unsafe {
        let mut pixels = crate::icon::render_style(size as usize, false, style);
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        let color = CreateBitmap(size, size, 1, 32, Some(pixels.as_ptr() as *const _));
        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: color, ..Default::default() };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    };
    unsafe {
        let big = make(GetSystemMetrics(SM_CXICON).max(32));
        let small = make(GetSystemMetrics(SM_CXSMICON).max(16));
        let mut job = Job { big, small, found: false };
        let _ = EnumWindows(Some(each), LPARAM(&mut job as *mut Job as isize));
        let mut made = MADE.lock().unwrap();
        if job.found {
            for old in made.drain(..) {
                let _ = DestroyIcon(HICON(old as *mut _));
            }
            made.extend([big.0 as isize, small.0 as isize]);
        } else {
            let _ = DestroyIcon(big);
            let _ = DestroyIcon(small);
        }
        job.found
    }
}
