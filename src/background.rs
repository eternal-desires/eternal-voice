//! The part that's always running: keybinds, the tray icon, and opening the window.

use crate::app::{App, Nudge};
use crate::ipc::Server;
use crate::keys::{self, Key, Tracker};
use crate::model::Command;
use crate::{autostart, icon, update};
use std::cell::RefCell;
use std::process::Child;
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{GetSystemTimePreciseAsFileTime, GetTickCount64};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

const WM_NUDGE: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const TRAY_RETRY: usize = 1;

static APP: OnceLock<Arc<App>> = OnceLock::new();
static WINDOW: Mutex<Option<Child>> = Mutex::new(None);

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::default());
}

/// What only the main thread touches.
#[derive(Default)]
struct Host {
    tracker: Tracker,
    mouse: bool,
    tray: Option<Tray>,
    /// Sent by Windows whenever the taskbar (re)starts.
    taskbar_created: u32,
}

struct Tray {
    normal: HICON,
    muted: HICON,
    shown: bool,
    /// The icon style that `normal` and `muted` were drawn in.
    style: u8,
}

/// Runs until the user quits.
pub fn run(server: Server, show_window: bool, updated: bool) -> Result<()> {
    let hwnd = create_window()?;
    let target = hwnd.0 as isize;
    let app = App::new(crate::data_dir(), move |nudge| unsafe {
        let hwnd = HWND(target as *mut _);
        let _ = PostMessageW(Some(hwnd), WM_NUDGE, WPARAM(nudge as usize), LPARAM(0));
    })?;
    let _ = APP.set(app.clone());
    listen(hwnd, app.needs_mouse(), true)?;
    server.run(app.clone());

    let ready = since_launch();
    app.set_ready(ready);
    crate::log!("ready in {ready:.0} ms, {}", since_sign_in());

    HOST.with_borrow_mut(|h| {
        h.taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let style = app.tray_state().2;
        h.tray = Some(Tray { normal: tray_icon(false, style), muted: tray_icon(true, style), shown: false, style });
    });
    update_tray(hwnd);
    if show_window {
        open_window();
    }
    update::watch(app.clone());
    let _ = std::thread::Builder::new().name("autostart".into()).spawn(move || {
        if updated {
            update::arrived(&app);
        }
        autostart::repair();
        app.set_start_with_windows(autostart::is_on());
    });

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
        if let Some(app) = APP.get() {
            app.leave();
        }
        let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
    }
    Ok(())
}

/// A window that's never shown. It receives keys, tray clicks and system announcements.
fn create_window() -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: w!("EternalVoiceBackground"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("Eternal Voice"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(app) = APP.get() else {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    };
    match msg {
        WM_INPUT => {
            if let Some((key, up)) = read_key(HRAWINPUT(lp.0 as *mut _)) {
                let now = unsafe { GetTickCount64() };
                let event =
                    HOST.with_borrow_mut(|h| h.tracker.event(key, up, now, modifier_is_down));
                if let Some(event) = event {
                    app.key(event);
                }
            }
        }
        WM_NUDGE if wp.0 == Nudge::ShowWindow as usize => open_window(),
        WM_NUDGE if wp.0 == Nudge::Quit as usize => unsafe { PostQuitMessage(0) },
        WM_NUDGE => {
            let wanted = app.needs_mouse();
            if HOST.with_borrow(|h| h.mouse) != wanted {
                let _ = listen(hwnd, wanted, false);
            }
            update_tray(hwnd);
        }
        WM_TRAY => match lp.0 as u32 & 0xFFFF {
            NIN_SELECT | WM_LBUTTONDBLCLK => open_window(),
            WM_CONTEXTMENU => show_menu(hwnd, app),
            _ => {}
        },
        WM_TIMER if wp.0 == TRAY_RETRY => update_tray(hwnd),
        WM_POWERBROADCAST if wp.0 as u32 == PBT_APMRESUMEAUTOMATIC => app.wake(),
        // Windows is shutting down and won't wait for the usual way out.
        WM_ENDSESSION if wp.0 != 0 => app.leave(),
        m if m == HOST.with_borrow(|h| h.taskbar_created) => {
            HOST.with_borrow_mut(|h| h.tray.iter_mut().for_each(|t| t.shown = false));
            update_tray(hwnd);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

// --- Keyboard and mouse buttons ---

/// Raw input sees every key without holding any of them up, unlike a keyboard hook, which the
/// whole system has to wait for.
fn listen(hwnd: HWND, mouse: bool, keyboard: bool) -> Result<()> {
    let device = |usage, flags, target| RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: flags,
        hwndTarget: target,
    };
    let mut devices = Vec::new();
    if keyboard {
        devices.push(device(6, RIDEV_INPUTSINK, hwnd));
    }
    if mouse {
        devices.push(device(2, RIDEV_INPUTSINK, hwnd));
    } else if !keyboard {
        devices.push(device(2, RIDEV_REMOVE, HWND::default()));
    }
    unsafe { RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32)? };
    HOST.with_borrow_mut(|h| h.mouse = mouse);
    Ok(())
}

fn read_key(handle: HRAWINPUT) -> Option<(Key, bool)> {
    unsafe {
        let mut data = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let header = size_of::<RAWINPUTHEADER>() as u32;
        let into = Some(&mut data as *mut _ as *mut _);
        if GetRawInputData(handle, RID_INPUT, into, &mut size, header) == u32::MAX {
            return None;
        }
        if data.header.dwType == RIM_TYPEKEYBOARD.0 {
            let k = data.data.keyboard;
            return key_code(k.MakeCode, k.Flags, k.VKey).map(|key| (key, k.Flags & 1 != 0));
        }
        if data.header.dwType == RIM_TYPEMOUSE.0 {
            let buttons = data.data.mouse.Anonymous.Anonymous.usButtonFlags;
            let changes = [
                (0x010, keys::MOUSE_MIDDLE, false),
                (0x020, keys::MOUSE_MIDDLE, true),
                (0x040, keys::MOUSE_4, false),
                (0x080, keys::MOUSE_4, true),
                (0x100, keys::MOUSE_5, false),
                (0x200, keys::MOUSE_5, true),
            ];
            return changes.iter().find(|c| buttons & c.0 != 0).map(|c| (c.1, c.2));
        }
        None
    }
}

fn key_code(make: u16, flags: u16, vkey: u16) -> Option<Key> {
    const NOT_A_KEY: u16 = 0xFF;
    if vkey == NOT_A_KEY || make == NOT_A_KEY {
        return None;
    }
    let prefix = match flags & 6 {
        2 => 0xE000,
        4 => 0xE100,
        _ => 0,
    };
    let mut scan = make;
    if scan == 0 {
        // Macro software often leaves out the position, so work it out from the meaning.
        scan = unsafe { MapVirtualKeyW(vkey as u32, MAPVK_VK_TO_VSC_EX) } as u16;
        if scan == 0 {
            return None;
        }
    }
    let key = if scan > 0xFF { scan } else { scan | prefix };
    // The keyboard driver wraps some keys in made-up Shift presses.
    (key != 0xE02A && key != 0xE036).then_some(key)
}

fn modifier_is_down(modifier: u8) -> bool {
    let down = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(vk.0 as i32) } < 0;
    match modifier {
        keys::CTRL => down(VK_CONTROL),
        keys::SHIFT => down(VK_SHIFT),
        keys::ALT => down(VK_MENU),
        _ => down(VK_LWIN) || down(VK_RWIN),
    }
}

// --- Tray ---

fn tray_icon(muted: bool, style: u8) -> HICON {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let mut pixels = icon::render_style(size as usize, muted, style as usize);
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        let color = CreateBitmap(size, size, 1, 32, Some(pixels.as_ptr() as *const _));
        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: color, ..Default::default() };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

fn update_tray(hwnd: HWND) {
    let Some(app) = APP.get() else { return };
    let (muted, binds_on, style) = app.tray_state();
    HOST.with_borrow_mut(|h| {
        let Some(tray) = &mut h.tray else { return };
        if tray.style != style {
            unsafe {
                let _ = DestroyIcon(tray.normal);
                let _ = DestroyIcon(tray.muted);
            }
            (tray.normal, tray.muted, tray.style) = (tray_icon(false, style), tray_icon(true, style), style);
        }
        let mut data = tray_data(hwnd);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = if muted { tray.muted } else { tray.normal };
        let tip = match (muted, binds_on) {
            (true, _) => "Eternal Voice: your microphone is muted",
            (_, false) => "Eternal Voice: keybinds are off",
            _ => "Eternal Voice",
        };
        for (to, from) in data.szTip.iter_mut().zip(tip.encode_utf16()) {
            *to = from;
        }
        unsafe {
            if tray.shown && Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() {
                return;
            }
            tray.shown = Shell_NotifyIconW(NIM_ADD, &data).as_bool();
            if tray.shown {
                data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
                let _ = KillTimer(Some(hwnd), TRAY_RETRY);
            } else {
                // Eternal Voice is up before the taskbar is. Try again in a moment.
                SetTimer(Some(hwnd), TRAY_RETRY, 1000, None);
            }
        }
    });
}

fn show_menu(hwnd: HWND, app: &Arc<App>) {
    let (muted, binds_on, _) = app.tray_state();
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let item = |id: usize, text: PCWSTR, checked: bool| {
            let flags = if checked { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(menu, flags, id, text);
        };
        let line = || {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        };
        item(1, w!("Open Eternal Voice"), false);
        line();
        item(2, w!("Stop all sounds"), false);
        item(3, w!("Mute microphone"), muted);
        item(4, w!("Keybinds"), binds_on);
        line();
        item(5, w!("Quit"), false);
        let _ = SetMenuDefaultItem(menu, 1, 0);

        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this, the menu wouldn't close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
        let picked = TrackPopupMenu(menu, flags, at.x, at.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        match picked.0 {
            1 => open_window(),
            2 => app.run(Command::StopAll),
            3 => app.change_settings(|s| s.mic_muted = !s.mic_muted),
            4 => app.change_settings(|s| s.binds_on = !s.binds_on),
            5 => PostQuitMessage(0),
            _ => {}
        }
    }
}

// --- Window ---

/// The window is a process of its own, so that closing it gives back all the memory it used.
fn open_window() {
    let mut window = WINDOW.lock().unwrap();
    if let Some(child) = &mut *window
        && matches!(child.try_wait(), Ok(None))
    {
        unsafe {
            let _ = AllowSetForegroundWindow(child.id());
        }
        if let Some(app) = APP.get() {
            app.focus_window();
        }
        return;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    match std::process::Command::new(exe).arg("--window").spawn() {
        Ok(child) => {
            unsafe {
                let _ = AllowSetForegroundWindow(child.id());
            }
            *window = Some(child);
        }
        Err(e) => crate::log!("can't open the window: {e}"),
    }
}

// --- Timing ---

fn ticks(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

/// Milliseconds since Windows created this process.
pub fn since_launch() -> f32 {
    unsafe {
        let mut created = FILETIME::default();
        let mut unused = [FILETIME::default(); 3];
        let [exit, kernel, user] = &mut unused;
        if GetProcessTimes(GetCurrentProcess(), &mut created, exit, kernel, user).is_err() {
            return 0.0;
        }
        (ticks(GetSystemTimePreciseAsFileTime()).saturating_sub(ticks(created))) as f32 / 10_000.0
    }
}

/// How long ago the user signed in, for the log.
fn since_sign_in() -> String {
    use windows::Win32::System::RemoteDesktop::*;
    unsafe {
        let (mut data, mut size) = (windows::core::PWSTR::null(), 0);
        let query = WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            WTS_CURRENT_SESSION,
            WTSSessionInfo,
            &mut data,
            &mut size,
        );
        if query.is_err() || (size as usize) < size_of::<WTSINFOW>() {
            return "sign-in time unknown".into();
        }
        let info = std::ptr::read_unaligned(data.0 as *const WTSINFOW);
        WTSFreeMemory(data.0 as *mut _);
        let now = ticks(GetSystemTimePreciseAsFileTime()) as i64;
        format!("{:.1} s after sign-in", (now - info.LogonTime) as f64 / 1e7)
    }
}
