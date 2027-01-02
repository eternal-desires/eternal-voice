//! A connection to the sound server, by way of PulseAudio's library. PipeWire understands it too,
//! so this covers both.

use super::stream::Event;
use libpulse_binding as pulse;
use pulse::callbacks::ListResult;
use pulse::context::introspect::Introspector;
use pulse::context::{Context, FlagSet, State};
use pulse::mainloop::threaded::Mainloop;
use pulse::operation::Operation;
use pulse::proplist::{Proplist, properties};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What went wrong, in words.
#[derive(Clone, Debug)]
pub struct Error(String);

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self(e.to_string())
    }
}

impl From<pulse::error::PAErr> for Error {
    fn from(e: pulse::error::PAErr) -> Self {
        Self(e.to_string().unwrap_or_else(|| format!("The sound server answered with error {}", e.0)))
    }
}

/// How long the sound server gets to answer.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// The library does its work on a thread of its own. Everything of the library's may only be
/// touched while that thread is held up, which is what `with` is for.
pub struct Server {
    /// Only empty while this is being dropped.
    context: Option<Context>,
    mainloop: Mainloop,
}

impl Server {
    pub fn connect() -> Result<Self> {
        let failed = || Error::new("Can't reach the sound server");
        let mut mainloop = Mainloop::new().ok_or_else(failed)?;
        let mut about = Proplist::new().ok_or_else(failed)?;
        let _ = about.set_str(properties::APPLICATION_ID, crate::install::APP_ID);
        let _ = about.set_str(properties::APPLICATION_ICON_NAME, crate::install::APP_ID);
        let mut context = Context::new_with_proplist(&mainloop, "Eternal Voice", &about).ok_or_else(failed)?;
        let changed = Arc::new(Event::new()?);
        let news = changed.clone();
        context.set_state_callback(Some(Box::new(move || news.set())));
        context.connect(None, FlagSet::NOAUTOSPAWN, None)?;
        mainloop.start()?;
        let mut server = Self { context: Some(context), mainloop };
        let start = Instant::now();
        loop {
            match server.with(|c| (c.get_state(), c.errno())) {
                (State::Ready, _) => return Ok(server),
                (State::Failed | State::Terminated, why) => return Err(why.into()),
                _ if start.elapsed() > PATIENCE => return Err(failed()),
                _ => changed.wait(100),
            };
        }
    }

    /// Lets `f` use the library.
    pub fn with<T>(&mut self, f: impl FnOnce(&mut Context) -> T) -> T {
        self.mainloop.lock();
        let result = f(self.context.as_mut().expect("it's only empty at the very end"));
        self.mainloop.unlock();
        result
    }

    /// Asks the sound server for something and waits until the answer is complete.
    fn ask<T: Default + Send + 'static, C: ?Sized>(
        &mut self,
        start: impl FnOnce(&mut Introspector, Answer<T>) -> Operation<C>,
    ) -> Result<T> {
        let answer = Answer { done: Arc::new(Event::new()?), result: Arc::default() };
        let theirs = Answer { done: answer.done.clone(), result: answer.result.clone() };
        self.with(|c| {
            // Asking on a broken connection would end the whole program.
            if c.get_state() != State::Ready {
                return Err(c.errno().into());
            }
            start(&mut c.introspect(), theirs);
            Ok::<_, Error>(())
        })?;
        let begun = Instant::now();
        while !answer.done.wait(100) {
            if self.with(|c| c.get_state()) != State::Ready || begun.elapsed() > PATIENCE {
                return Err(Error::new("The sound server doesn't answer"));
            }
        }
        let (result, fine) = std::mem::take(&mut *answer.result.lock().unwrap());
        if fine { Ok(result) } else { Err(self.with(|c| c.errno()).into()) }
    }

    /// Collects one kind of thing from the sound server.
    pub fn list<T: Send + 'static, C: ?Sized>(
        &mut self,
        start: impl FnOnce(&mut Introspector, Each<T>) -> Operation<C>,
    ) -> Result<Vec<T>> {
        self.ask(|i, answer| start(i, Each(answer)))
    }

    /// The names of the default speakers and microphone.
    pub fn defaults(&mut self) -> Result<(Option<String>, Option<String>)> {
        self.ask(|i, answer: Answer<(Option<String>, Option<String>)>| {
            i.get_server_info(move |info| {
                let name = |n: &Option<std::borrow::Cow<str>>| n.as_ref().map(|n| n.to_string());
                answer.result.lock().unwrap().0 = (name(&info.default_sink_name), name(&info.default_source_name));
                answer.finish(true);
            })
        })
    }

    pub fn load_module(&mut self, name: &str, arguments: &str) -> Result<u32> {
        self.ask(|i, answer: Answer<u32>| {
            i.load_module(name, arguments, move |index| {
                answer.result.lock().unwrap().0 = index;
                answer.finish(index != pulse::def::INVALID_INDEX);
            })
        })
    }

    pub fn unload_module(&mut self, index: u32) -> Result<()> {
        self.ask(|i, answer: Answer<()>| i.unload_module(index, move |fine| answer.finish(fine)))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.mainloop.lock();
        if let Some(mut context) = self.context.take() {
            context.set_state_callback(None);
            context.set_subscribe_callback(None);
            context.disconnect();
        }
        self.mainloop.unlock();
        self.mainloop.stop();
    }
}

/// Takes the parts of a list as they arrive.
pub struct Each<T>(Answer<Vec<T>>);

impl<T> Each<T> {
    /// `pick` copies what matters of it, or leaves it out.
    pub fn add<I>(&self, item: ListResult<&I>, pick: impl FnOnce(&I) -> Option<T>) {
        match item {
            ListResult::Item(item) => self.0.result.lock().unwrap().0.extend(pick(item)),
            ListResult::End => self.0.finish(true),
            ListResult::Error => self.0.finish(false),
        }
    }
}

/// What the library's thread has found out so far, and whether that worked.
struct Answer<T> {
    done: Arc<Event>,
    result: Arc<Mutex<(T, bool)>>,
}

impl<T> Answer<T> {
    fn finish(&self, fine: bool) {
        self.result.lock().unwrap().1 = fine;
        self.done.set();
    }
}
