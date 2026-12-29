//! Finding audio devices and telling real microphones apart from virtual ones.

use serde::{Deserialize, Serialize};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_FriendlyName, PKEY_DeviceInterface_FriendlyName,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
};
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR, Result};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    /// What Windows shows, e.g. "Microphone (USBMIC1)".
    pub name: String,
    /// The adapter alone, e.g. "USBMIC1". Both ends of a virtual cable share it.
    pub adapter: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceList {
    pub inputs: Vec<Device>,
    pub outputs: Vec<Device>,
    pub default_input: Option<String>,
    pub default_output: Option<String>,
}

/// A device that's remembered while it isn't connected.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownDevice {
    pub id: String,
    pub name: String,
}

impl KnownDevice {
    /// Finds it among the connected devices. Windows can give it a new id when it's plugged in
    /// again, so its name counts as well.
    pub fn find<'a>(&self, devices: &'a [Device]) -> Option<&'a Device> {
        let same_id = devices.iter().find(|d| d.id == self.id);
        same_id.or_else(|| devices.iter().find(|d| d.name == self.name)).or_else(|| {
            let bare = without_numbers(&self.name);
            let mut alike = devices.iter().filter(|d| without_numbers(&d.name) == bare);
            // With two of the same kind, there's no telling which one was meant.
            alike.next().filter(|_| alike.next().is_none())
        })
    }
}

impl From<&Device> for KnownDevice {
    fn from(d: &Device) -> Self {
        Self { id: d.id.clone(), name: d.name.clone() }
    }
}

/// Takes out the numbers that depend on where a device is plugged in. Windows turns "Headset (Index)"
/// into "Headset (2- Index)" on another USB port, and AMD's driver counts screens: "3 - Index HMD".
fn without_numbers(name: &str) -> String {
    let strip = |s: &str, mark: &str| {
        let rest = s.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.strip_prefix(mark).filter(|_| rest.len() < s.len()).unwrap_or(s).to_string()
    };
    let name = strip(name, " - ");
    match name.split_once('(') {
        Some((what, adapter)) => format!("{what}({}", strip(adapter, "- ")),
        None => name,
    }
}

/// Adapters that loop their output back as a microphone, best choice first.
const CABLES: &[&str] = &[
    "VB-Audio Virtual Cable",
    "VB-Audio Cable",
    "VB-Audio Point",
    "Virtual Audio Cable",
    "Voicemod Virtual Audio Device",
    "VB-Audio Voicemeeter",
];

/// Virtual microphones that aren't cables, but still aren't somebody's actual voice.
const NOT_A_REAL_MIC: &[&str] = &[
    "Oculus Virtual",
    "Steam Streaming",
    "SteelSeries Sonar",
    "NVIDIA Broadcast",
    "Stereo Mix",
    "Hands-Free",
];

fn cable_rank(adapter: &str) -> Option<usize> {
    CABLES.iter().position(|c| adapter.contains(c))
}

impl Device {
    pub fn is_cable(&self) -> bool {
        cable_rank(&self.adapter).is_some()
    }

    /// Voicemod turns off both ends of its cable whenever it closes, although the driver still works.
    fn goes_to_sleep(&self) -> bool {
        self.adapter.contains("Voicemod Virtual Audio Device")
    }
}

impl DeviceList {
    /// The playback end of the virtual cable to send the mix to.
    pub fn resolve_cable(&self, chosen: Option<&str>) -> Option<&Device> {
        match chosen {
            Some(id) => self.outputs.iter().find(|d| d.id == id),
            None => self
                .outputs
                .iter()
                .filter_map(|d| cable_rank(&d.adapter).map(|r| (r, d)))
                // VB-CABLE has a second playback end, "CABLE In 16ch", next to its normal one.
                .min_by_key(|(r, d)| (*r, d.name.contains("16")))
                .map(|(_, d)| d),
        }
    }

    /// The recording end of that cable, which other apps pick as their microphone.
    pub fn cable_mic(&self, cable: &Device) -> Option<&Device> {
        self.inputs.iter().find(|d| d.adapter == cable.adapter)
    }

    fn has_whole_cable(&self, chosen: Option<&str>) -> bool {
        self.resolve_cable(chosen).is_some_and(|c| self.cable_mic(c).is_some())
    }

    /// What should be Windows' default instead of a cable: what it was before, or else a real device.
    fn stand_in(&self, flow: EDataFlow, before: Option<&str>) -> Option<&Device> {
        let all = if flow == eRender { &self.outputs } else { &self.inputs };
        let real = |d: &&Device| !d.is_cable();
        all.iter().filter(real).find(|d| Some(d.id.as_str()) == before).or_else(|| {
            let pretend = |d: &&Device| NOT_A_REAL_MIC.iter().any(|n| d.name.contains(n));
            all.iter().filter(real).min_by_key(pretend)
        })
    }

    /// Both ends of the cable that Eternal Voice plays into, if it's one that goes to sleep.
    pub fn sleepy_cable(&self, cable: &str) -> Vec<Device> {
        let line = self.outputs.iter().find(|d| d.id == cable && d.goes_to_sleep());
        let mic = line.and_then(|c| self.cable_mic(c));
        line.into_iter().chain(mic).cloned().collect()
    }

    /// The devices in `off` that Eternal Voice has to turn on before it has a virtual microphone.
    /// It only ever names Voicemod's. Whoever turned off another device did it on purpose.
    fn asleep<'a>(&self, off: &'a DeviceList, chosen: Option<&str>) -> Vec<&'a Device> {
        let cable = match chosen {
            Some(_) => self.resolve_cable(chosen).or_else(|| off.resolve_cable(chosen)),
            None => self
                .resolve_cable(None)
                .or_else(|| off.outputs.iter().find(|d| d.goes_to_sleep())),
        };
        if self.has_whole_cable(chosen) || !cable.is_some_and(Device::goes_to_sleep) {
            return Vec::new();
        }
        off.outputs.iter().chain(&off.inputs).filter(|d| d.goes_to_sleep()).collect()
    }

    /// The microphone to pass through. It is never the virtual one, because that would feed back.
    pub fn resolve_mic(&self, chosen: Option<&str>, cable: Option<&Device>) -> Option<&Device> {
        let usable = |d: &&Device| !d.is_cable() && cable.is_none_or(|c| c.adapter != d.adapter);
        if let Some(id) = chosen {
            return self.inputs.iter().filter(usable).find(|d| d.id == id);
        }
        let default = self.default_input.as_deref();
        self.inputs
            .iter()
            .filter(usable)
            .find(|d| Some(d.id.as_str()) == default)
            .or_else(|| {
                self.inputs
                    .iter()
                    .filter(usable)
                    .min_by_key(|d| NOT_A_REAL_MIC.iter().any(|n| d.name.contains(n)))
            })
    }

    /// Where the user hears sounds. It is never the cable, because others would hear them twice.
    pub fn resolve_monitor(&self, chosen: Option<&str>, cable: Option<&Device>) -> Option<&Device> {
        let usable = |d: &&Device| !d.is_cable() && cable.is_none_or(|c| c.id != d.id);
        let wanted = chosen.or(self.default_output.as_deref());
        self.outputs.iter().filter(usable).find(|d| Some(d.id.as_str()) == wanted)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, name: &str, adapter: &str) -> Device {
        Device { id: id.into(), name: name.into(), adapter: adapter.into() }
    }

    fn rig() -> DeviceList {
        DeviceList {
            inputs: vec![
                dev("vm-mic", "Microphone (Voicemod Virtual Audio Device (WDM))", "Voicemod Virtual Audio Device (WDM)"),
                dev("oculus", "Headset Microphone (Oculus Virtual Audio Device)", "Oculus Virtual Audio Device"),
                dev("usb", "Microphone (USBMIC1)", "USBMIC1"),
            ],
            outputs: vec![
                dev("vm-line", "Line (Voicemod Virtual Audio Device (WDM))", "Voicemod Virtual Audio Device (WDM)"),
                dev("spk", "Speakers (Realtek)", "Realtek"),
            ],
            default_input: Some("vm-mic".into()),
            default_output: Some("spk".into()),
        }
    }

    #[test]
    fn finds_both_ends_of_the_cable() {
        let l = rig();
        let cable = l.resolve_cable(None).unwrap();
        assert_eq!(cable.id, "vm-line");
        assert_eq!(l.cable_mic(cable).unwrap().id, "vm-mic");
    }

    #[test]
    fn prefers_vb_cable_over_voicemod() {
        let mut l = rig();
        l.outputs.push(dev("vb", "CABLE Input (VB-Audio Virtual Cable)", "VB-Audio Virtual Cable"));
        assert_eq!(l.resolve_cable(None).unwrap().id, "vb");
    }

    #[test]
    fn never_uses_the_virtual_mic_as_the_real_one() {
        let l = rig();
        let cable = l.resolve_cable(None);
        // Windows' default is the virtual mic here, and the first spare is a VR headset.
        assert_eq!(l.resolve_mic(None, cable).unwrap().id, "usb");
        assert!(l.resolve_mic(Some("vm-mic"), cable).is_none());
    }

    #[test]
    fn prefers_the_normal_end_of_vb_cable() {
        let mut l = rig();
        l.outputs.insert(0, dev("16", "CABLE In 16 Ch (VB-Audio Virtual Cable)", "VB-Audio Virtual Cable"));
        assert_eq!(l.resolve_cable(None).unwrap().id, "16");
        // Windows calls it "Speakers" until VB-CABLE's setup has renamed it.
        l.outputs.push(dev("vb", "Speakers (VB-Audio Virtual Cable)", "VB-Audio Virtual Cable"));
        assert_eq!(l.resolve_cable(None).unwrap().id, "vb");
    }

    /// Splits the rig into what's on and what's off.
    fn with_off(off: &[&str]) -> (DeviceList, DeviceList) {
        let part = |on: bool| {
            let mut l = rig();
            l.inputs.retain(|d| off.contains(&d.id.as_str()) != on);
            l.outputs.retain(|d| off.contains(&d.id.as_str()) != on);
            l
        };
        (part(true), part(false))
    }

    #[test]
    fn wakes_the_cable_that_voicemod_turned_off() {
        let wake = |off: &[&str], chosen: Option<&str>| {
            let (on, off) = with_off(off);
            on.asleep(&off, chosen).iter().map(|d| d.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(wake(&["vm-line", "vm-mic"], None), ["vm-line", "vm-mic"]);
        assert_eq!(wake(&["vm-line", "vm-mic"], Some("vm-line")), ["vm-line", "vm-mic"]);
        // Voicemod turns them off one after the other.
        assert_eq!(wake(&["vm-line"], None), ["vm-line"]);
        assert_eq!(wake(&["vm-mic"], None), ["vm-mic"]);
        assert!(wake(&[], None).is_empty());
        // The user sends the sound somewhere else, so Voicemod's cable isn't needed.
        assert!(wake(&["vm-line", "vm-mic"], Some("spk")).is_empty());
        assert!(wake(&["spk", "usb"], None).is_empty());
    }

    #[test]
    fn keeps_cables_from_being_the_default() {
        let mut l = rig();
        l.outputs.insert(0, dev("vb", "CABLE Input (VB-Audio Virtual Cable)", "VB-Audio Virtual Cable"));
        l.inputs.insert(0, dev("vb-mic", "CABLE Output (VB-Audio Virtual Cable)", "VB-Audio Virtual Cable"));
        let pick = |flow, before| l.stand_in(flow, before).unwrap().id.as_str();
        assert_eq!(pick(eRender, Some("spk")), "spk");
        assert_eq!(pick(eRender, Some("gone")), "spk");
        assert_eq!(pick(eCapture, Some("oculus")), "oculus");
        // Voicemod's was the default before, but it's about to be turned off.
        assert_eq!(pick(eCapture, Some("vm-mic")), "usb");
        assert_eq!(pick(eCapture, None), "usb");
    }

    #[test]
    fn puts_only_voicemods_cable_to_sleep() {
        let ids = |cable| rig().sleepy_cable(cable).into_iter().map(|d| d.id).collect::<Vec<_>>();
        assert_eq!(ids("vm-line"), ["vm-line", "vm-mic"]);
        assert!(ids("spk").is_empty());
        assert!(ids("gone").is_empty());
    }

    #[test]
    fn leaves_other_cables_the_way_they_are() {
        let (mut on, mut off) = with_off(&["vm-line", "vm-mic"]);
        let ends = [
            dev("vb", "CABLE Input (VB-Audio Virtual Cable)", "VB-Audio Virtual Cable"),
            dev("vb-mic", "CABLE Output (VB-Audio Virtual Cable)", "VB-Audio Virtual Cable"),
        ];
        // One that works makes Voicemod's unnecessary.
        on.outputs.push(ends[0].clone());
        on.inputs.push(ends[1].clone());
        assert!(on.asleep(&off, None).is_empty());
        // One that the user disabled stays off, even when it's the one they chose.
        on.outputs.pop();
        on.inputs.pop();
        off.outputs.insert(0, ends[0].clone());
        off.inputs.insert(0, ends[1].clone());
        assert!(on.asleep(&off, Some("vb")).is_empty());
        let woken: Vec<&str> = on.asleep(&off, None).iter().map(|d| d.id.as_str()).collect();
        assert_eq!(woken, ["vm-line", "vm-mic"]);
    }

    #[test]
    fn finds_a_device_again_after_it_was_plugged_in_elsewhere() {
        let known = |id: &str, name: &str| KnownDevice { id: id.into(), name: name.into() };
        let find = |k: KnownDevice, all: &[Device]| k.find(all).map(|d| d.id.clone());
        let all = [
            dev("a", "Headset (2- Index)", "2- Index"),
            dev("b", "3 - Index HMD (AMD Audio)", "AMD Audio"),
            dev("c", "Speakers (Realtek)", "Realtek"),
        ];
        // The id wins, even after the user renamed it.
        assert_eq!(find(known("c", "Headset (2- Index)"), &all).unwrap(), "c");
        assert_eq!(find(known("old", "Speakers (Realtek)"), &all).unwrap(), "c");
        assert_eq!(find(known("old", "Headset (Index)"), &all).unwrap(), "a");
        assert_eq!(find(known("old", "Headset (5- Index)"), &all).unwrap(), "a");
        assert_eq!(find(known("old", "1 - Index HMD (AMD Audio)"), &all).unwrap(), "b");
        assert_eq!(find(known("old", "Headset (Quest)"), &all), None);
        assert_eq!(find(known("old", "Speakers (Realtek)"), &[]), None);
        // Two of the same kind: only the exact name will do.
        let twins = [dev("x", "Mic (2- Blue)", "2- Blue"), dev("y", "Mic (3- Blue)", "3- Blue")];
        assert_eq!(find(known("old", "Mic (3- Blue)"), &twins).unwrap(), "y");
        assert_eq!(find(known("old", "Mic (Blue)"), &twins), None);
    }

    #[test]
    fn leaves_numbers_that_belong_to_the_name() {
        for name in ["Speakers (7.1 Surround)", "1080 Mic (4K Capture)", "- odd (- odd)", "", "(", "12"] {
            assert_eq!(without_numbers(name), name);
        }
    }

    #[test]
    fn never_monitors_into_the_cable() {
        let mut l = rig();
        l.default_output = Some("vm-line".into());
        let cable = l.resolve_cable(None).cloned();
        assert!(l.resolve_monitor(None, cable.as_ref()).is_none());
        assert_eq!(l.resolve_monitor(Some("spk"), cable.as_ref()).unwrap().id, "spk");
    }
}
