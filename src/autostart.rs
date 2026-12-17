//! Starting with Windows.
//!
//! Windows holds back everything in the usual "Run" list until the desktop has settled, then works
//! through it one by one. A logon task starts right away, so Eternal Voice uses that. The Run list
//! is a backup: by the time it gets there the task has usually started Eternal Voice, and the second
//! copy just ends.

use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Registry::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, HSTRING, PCWSTR, Result, w};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

fn name() -> String {
    format!("Eternal Voice{}", crate::instance())
}

fn folder() -> Result<ITaskFolder> {
    crate::audio::devices::init_com();
    let none = VARIANT::default();
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_ALL)?;
        service.Connect(&none, &none, &none, &none)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

pub fn is_on() -> bool {
    task().is_some_and(|t| unsafe { t.Enabled() }.is_ok_and(|on| on.as_bool())) || run_entry().is_some()
}

fn task() -> Option<IRegisteredTask> {
    unsafe { folder().ok()?.GetTask(&BSTR::from(name())).ok() }
}

/// The exe that starts at the moment, if any.
fn current() -> Option<PathBuf> {
    let from_task = task().and_then(|t| unsafe {
        let mut xml = BSTR::new();
        t.Definition().ok()?.XmlText(&mut xml).ok()?;
        let xml = String::from_utf16_lossy(&xml);
        let exe = xml.split_once("<Command>")?.1.split_once("</Command>")?.0;
        Some(exe.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
    });
    let exe = from_task.or_else(|| Some(run_entry()?.split('"').nth(1)?.to_owned()))?;
    Some(exe.into())
}

pub fn set(exe: &Path, on: bool) -> Result<()> {
    let name = name();
    let exe = exe.to_string_lossy().into_owned();
    if !on {
        if task().is_some() {
            unsafe { folder()?.DeleteTask(&BSTR::from(&name), 0)? };
        }
        return remove_from_run_list();
    }
    // Always a new task. Updating one that an antivirus program took apart can leave it looking
    // fine while it never runs.
    let none = VARIANT::default();
    let added = folder().and_then(|f| unsafe {
        if task().is_some() {
            f.DeleteTask(&BSTR::from(&name), 0)?;
        }
        f.RegisterTask(
            &BSTR::from(&name),
            &BSTR::from(task_xml(&exe)),
            TASK_CREATE.0,
            &none,
            &none,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &none,
        )
    });
    if let Err(e) = added {
        crate::log!("autostart: no logon task ({e}), only the Run list");
    }
    add_to_run_list(&exe)
}

/// Points the entries at this exe if the one they name is gone, and adds the backup that versions
/// before 1.2.2 didn't have. That also gives them a new task.
pub fn repair() {
    let wrong = current().is_some_and(|exe| !exe.exists());
    let half = task().is_some() && run_entry().is_none();
    if (wrong || half)
        && let Err(e) = set(&std::env::current_exe().unwrap_or_default(), true)
    {
        crate::log!("autostart: couldn't update: {e}");
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn task_xml(exe: &str) -> String {
    let var = |k| std::env::var(k).unwrap_or_default();
    let user = escape(&format!("{}\\{}", var("USERDOMAIN"), var("USERNAME")));
    let exe = escape(exe);
    // Tasks run below normal priority and stop after three days unless told otherwise.
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts Eternal Voice when you sign in.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--background</Arguments></Exec></Actions>
</Task>"#
    )
}

fn run_entry() -> Option<String> {
    let name = HSTRING::from(name());
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let into = Some(text.as_mut_ptr().cast());
    let found = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, RUN, &name, RRF_RT_REG_SZ, None, into, Some(&mut size))
    };
    let len = (size as usize / 2).saturating_sub(1);
    (found == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&text[..len]))
}

fn add_to_run_list(exe: &str) -> Result<()> {
    let name = HSTRING::from(name());
    let value = HSTRING::from(format!("\"{exe}\" --background --backup"));
    let bytes = (value.len() as u32 + 1) * 2;
    unsafe {
        let data = Some(value.as_ptr() as *const _);
        RegSetKeyValueW(HKEY_CURRENT_USER, RUN, &name, REG_SZ.0, data, bytes).ok()
    }
}

fn remove_from_run_list() -> Result<()> {
    let name = HSTRING::from(name());
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, &name) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        other => other.ok(),
    }
}
