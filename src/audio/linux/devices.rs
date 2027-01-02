//! The sound server's devices, and the virtual microphone that Eternal Voice makes there.
//!
//! Linux needs no driver for a virtual cable. The sound server can make a pair of speakers that
//! aren't there, and a microphone that carries what's played into them.

use super::*;
use crate::audio::Result;
use crate::audio::server::Server;
use libpulse_binding::context::introspect::ModuleInfo;
use libpulse_binding::proplist::Proplist;
use std::borrow::Cow;

/// Windows wants this on every thread that touches audio. Linux doesn't.
pub fn init_com() {}

/// What the sound server calls the two ends of our cable, the speakers first.
fn own_ends() -> (String, String) {
    let speakers = format!("eternal_voice{}", crate::instance().replace('-', "_"));
    let mic = format!("{speakers}_mic");
    (speakers, mic)
}

pub fn list(server: &mut Server) -> Result<DeviceList> {
    let (speakers, mic) = own_ends();
    let own = move |id: &str| id == speakers || id == mic;
    // Another copy's cable is none of our business.
    let theirs = |id: &str| id.starts_with("eternal_voice");
    let device = move |id: &Option<Cow<str>>, name: &Option<Cow<str>>, about: &Proplist| {
        let id = id.as_ref()?.to_string();
        let name = name.as_ref().map_or_else(|| id.clone(), |n| n.to_string());
        let adapter = match own(&id) {
            true => OWN_CABLE.into(),
            false if theirs(&id) => return None,
            false => ["device.product.name", "alsa.card_name"]
                .iter()
                .find_map(|key| about.get_str(key).filter(|v| !v.is_empty()))
                .unwrap_or_else(|| name.clone()),
        };
        Some(Device { id, name, adapter })
    };
    let output = device.clone();
    let (default_output, default_input) = server.defaults()?;
    Ok(DeviceList {
        outputs: server.list(|i, each| {
            i.get_sink_info_list(move |s| each.add(s, |s| output(&s.name, &s.description, &s.proplist)))
        })?,
        inputs: server.list(|i, each| {
            i.get_source_info_list(move |s| {
                // Every pair of speakers comes with a "monitor" that records what it plays.
                each.add(s, |s| match s.monitor_of_sink {
                    Some(_) => None,
                    None => device(&s.name, &s.description, &s.proplist),
                })
            })
        })?,
        default_input,
        default_output,
    })
}

/// The parts of the sound server that make up our cable: which module, and how to recognise it.
fn parts() -> [(&'static str, String, String); 2] {
    let (speakers, mic) = own_ends();
    let about = |name: &str| format!("device.description='{name}' device.icon_name='audio-input-microphone'");
    [
        (
            "module-null-sink",
            format!("sink_name={speakers}"),
            format!("rate=48000 channels=2 sink_properties=\"{}\"", about("Eternal Voice")),
        ),
        (
            "module-remap-source",
            format!("source_name={mic}"),
            format!("master={speakers}.monitor source_properties=\"{}\"", about("Eternal Voice Microphone")),
        ),
    ]
}

/// Finds the parts that are there already, such as those of a copy that crashed.
fn existing(server: &mut Server) -> Result<[Vec<u32>; 2]> {
    let all = server.list(|i, each| {
        let about = |m: &ModuleInfo| Some((m.index, m.name.as_ref()?.to_string(), m.argument.as_ref()?.to_string()));
        i.get_module_info_list(move |m| each.add(m, about))
    })?;
    Ok(parts().map(|(module, mark, _)| {
        let ours = all.iter().filter(|(_, name, argument)| {
            name == module && argument.split_whitespace().any(|word| word == mark)
        });
        ours.map(|m| m.0).collect()
    }))
}

/// Makes the virtual microphone, unless it's there. Returns whether it had to.
pub fn make_cable(server: &mut Server) -> Result<bool> {
    let found = existing(server)?;
    if found.iter().all(|part| part.len() == 1) {
        return Ok(false);
    }
    // Half a cable is no use, and its other half wouldn't find it.
    remove(server, found)?;
    for (module, mark, arguments) in parts() {
        if let Err(e) = server.load_module(module, &format!("{mark} {arguments}")) {
            let _ = remove_cable(server);
            return Err(e);
        }
    }
    Ok(true)
}

/// Takes it away again. Without Eternal Voice, it would be silent.
pub fn remove_cable(server: &mut Server) -> Result<()> {
    let found = existing(server)?;
    remove(server, found)
}

fn remove(server: &mut Server, [speakers, mic]: [Vec<u32>; 2]) -> Result<()> {
    for index in mic.into_iter().chain(speakers) {
        server.unload_module(index)?;
    }
    Ok(())
}
