//! Finding audio devices and telling real microphones apart from virtual ones.

#[cfg(target_os = "linux")]
#[path = "linux/devices.rs"]
mod pulse;
#[cfg(windows)]
mod wasapi;

use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
pub use pulse::*;
#[cfg(windows)]
pub use wasapi::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    /// What the system shows, e.g. "Microphone (USBMIC1)".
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

/// The adapter that both ends of the cable name that Eternal Voice makes itself, on Linux.
const OWN_CABLE: &str = "Eternal Voice Virtual Cable";

/// Adapters that loop their output back as a microphone, best choice first.
const CABLES: &[&str] = &[
    OWN_CABLE,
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
    #[cfg_attr(not(windows), allow(dead_code))]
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

    #[cfg_attr(not(windows), allow(dead_code))]
    fn has_whole_cable(&self, chosen: Option<&str>) -> bool {
        self.resolve_cable(chosen).is_some_and(|c| self.cable_mic(c).is_some())
    }

    /// Both ends of the cable that Eternal Voice plays into, if it's one that goes to sleep.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn sleepy_cable(&self, cable: &str) -> Vec<Device> {
        let line = self.outputs.iter().find(|d| d.id == cable && d.goes_to_sleep());
        let mic = line.and_then(|c| self.cable_mic(c));
        line.into_iter().chain(mic).cloned().collect()
    }

    /// The devices in `off` that Eternal Voice has to turn on before it has a virtual microphone.
    /// It only ever names Voicemod's. Whoever turned off another device did it on purpose.
    #[cfg_attr(not(windows), allow(dead_code))]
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
    #[cfg(windows)]
    fn keeps_cables_from_being_the_default() {
        use windows::Win32::Media::Audio::{eCapture, eRender};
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
