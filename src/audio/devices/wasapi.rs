//! Windows' audio devices, by way of WASAPI.

use super::*;
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_FriendlyName, PKEY_DeviceInterface_FriendlyName,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
};
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR, Result};

impl DeviceList {
    /// What should be Windows' default instead of a cable: what it was before, or else a real device.
    pub(super) fn stand_in(&self, flow: EDataFlow, before: Option<&str>) -> Option<&Device> {
        let all = if flow == eRender { &self.outputs } else { &self.inputs };
        let real = |d: &&Device| !d.is_cable();
        all.iter().filter(real).find(|d| Some(d.id.as_str()) == before).or_else(|| {
            let pretend = |d: &&Device| NOT_A_REAL_MIC.iter().any(|n| d.name.contains(n));
            all.iter().filter(real).min_by_key(pretend)
        })
    }
}

/// Joins the multithreaded COM apartment. Call it once on every thread that touches audio.
pub fn init_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

pub fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

pub fn open(e: &IMMDeviceEnumerator, id: &str) -> Result<IMMDevice> {
    unsafe { e.GetDevice(&HSTRING::from(id)) }
}

pub fn list(e: &IMMDeviceEnumerator) -> Result<DeviceList> {
    let default = |flow| default_id(e, flow, eConsole);
    Ok(DeviceList {
        inputs: endpoints(e, eCapture, DEVICE_STATE_ACTIVE)?,
        outputs: endpoints(e, eRender, DEVICE_STATE_ACTIVE)?,
        default_input: default(eCapture),
        default_output: default(eRender),
    })
}

/// Whether the PC has a cable that stays, even if it's disabled at the moment.
pub fn has_lasting_cable(e: &IMMDeviceEnumerator) -> Result<bool> {
    Ok(cables(e)?.iter().any(|d| !d.goes_to_sleep()))
}

pub fn has_any_cable(e: &IMMDeviceEnumerator) -> Result<bool> {
    Ok(!cables(e)?.is_empty())
}

fn cables(e: &IMMDeviceEnumerator) -> Result<Vec<Device>> {
    let there = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0);
    let mut all = endpoints(e, eRender, there)?;
    all.retain(Device::is_cable);
    Ok(all)
}

/// Windows' default devices, for every purpose that it keeps apart.
pub struct Defaults(Vec<(EDataFlow, ERole, Option<String>)>);

impl Defaults {
    pub fn read() -> Self {
        let Ok(e) = enumerator() else { return Self(Vec::new()) };
        let mut all = Vec::new();
        for flow in [eRender, eCapture] {
            for role in [eConsole, eMultimedia, eCommunications] {
                all.push((flow, role, default_id(&e, flow, role)));
            }
        }
        Self(all)
    }

    /// Puts them back wherever a cable has taken over.
    pub fn restore(&self) {
        let Ok(e) = enumerator() else { return };
        let Ok(list) = list(&e) else { return };
        for (flow, role, before) in &self.0 {
            let now = default_id(&e, *flow, *role);
            let taken = list.inputs.iter().chain(&list.outputs).any(|d| d.is_cable() && Some(&d.id) == now.as_ref());
            if let Some(d) = list.stand_in(*flow, before.as_deref()).filter(|_| taken) {
                let done = make_default(&d.id, *role);
                crate::log!("audio: made {:?} the default again: {done:?}", d.name);
            }
        }
    }
}

fn default_id(e: &IMMDeviceEnumerator, flow: EDataFlow, role: ERole) -> Option<String> {
    unsafe { e.GetDefaultAudioEndpoint(flow, role).and_then(|d| device_id(&d)).ok() }
}

/// Finds the ends of Voicemod's cable that are turned off and that Eternal Voice can't do without.
pub fn asleep(e: &IMMDeviceEnumerator, list: &DeviceList, chosen: Option<&str>) -> Result<Vec<Device>> {
    if list.has_whole_cable(chosen) {
        return Ok(Vec::new());
    }
    let off = DeviceList {
        inputs: endpoints(e, eCapture, DEVICE_STATE_DISABLED)?,
        outputs: endpoints(e, eRender, DEVICE_STATE_DISABLED)?,
        ..Default::default()
    };
    Ok(list.asleep(&off, chosen).into_iter().cloned().collect())
}

/// The part of Windows behind "Enable" and "Disable" in its sound settings. Microsoft doesn't
/// document it, but it has been the same since Windows 7. Only the last two methods are ever called.
/// The others hold their place.
#[allow(non_snake_case)]
mod policy {
    use windows::Win32::Media::Audio::ERole;
    use windows::core::{BOOL, HRESULT, IUnknown, PCWSTR, interface};

    #[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: IUnknown {
        unsafe fn GetMixFormat(&self) -> HRESULT;
        unsafe fn GetDeviceFormat(&self) -> HRESULT;
        unsafe fn ResetDeviceFormat(&self) -> HRESULT;
        unsafe fn SetDeviceFormat(&self) -> HRESULT;
        unsafe fn GetProcessingPeriod(&self) -> HRESULT;
        unsafe fn SetProcessingPeriod(&self) -> HRESULT;
        unsafe fn GetShareMode(&self) -> HRESULT;
        unsafe fn SetShareMode(&self) -> HRESULT;
        unsafe fn GetPropertyValue(&self) -> HRESULT;
        unsafe fn SetPropertyValue(&self) -> HRESULT;
        pub unsafe fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
        pub unsafe fn SetEndpointVisibility(&self, id: PCWSTR, visible: BOOL) -> HRESULT;
    }
}

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

fn policy_config() -> Result<policy::IPolicyConfig> {
    unsafe { CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL) }
}

fn make_default(id: &str, role: ERole) -> Result<()> {
    unsafe { policy_config()?.SetDefaultEndpoint(PCWSTR(HSTRING::from(id).as_ptr()), role).ok() }
}

/// Enables or disables a device, for every app.
pub fn turn(id: &str, on: bool) -> Result<()> {
    unsafe {
        let config = policy_config()?;
        config.SetEndpointVisibility(PCWSTR(HSTRING::from(id).as_ptr()), on.into()).ok()
    }
}

fn endpoints(e: &IMMDeviceEnumerator, flow: EDataFlow, state: DEVICE_STATE) -> Result<Vec<Device>> {
    unsafe {
        let all = e.EnumAudioEndpoints(flow, state)?;
        let mut out = Vec::new();
        for i in 0..all.GetCount()? {
            // A device can vanish halfway through the list. Skip it instead of losing the rest.
            let Ok(dev) = all.Item(i) else { continue };
            let (Ok(id), Ok(name)) = (device_id(&dev), property(&dev, &PKEY_Device_FriendlyName))
            else {
                continue;
            };
            let adapter = property(&dev, &PKEY_DeviceInterface_FriendlyName).unwrap_or_default();
            out.push(Device { id, name, adapter });
        }
        Ok(out)
    }
}

fn device_id(d: &IMMDevice) -> Result<String> {
    unsafe { Ok(take_pwstr(d.GetId()?)) }
}

fn property(d: &IMMDevice, key: &PROPERTYKEY) -> Result<String> {
    unsafe {
        let value = d.OpenPropertyStore(STGM_READ)?.GetValue(key)?;
        Ok(value.to_string())
    }
}

/// Copies a string that COM allocated, then frees the original.
pub fn take_pwstr(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}
