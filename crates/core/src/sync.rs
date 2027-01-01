//! The sync rules. The newest copy wins on every computer, and nothing old
//! overwrites a clipboard.
//!
//! Every copy gets a counter one higher than any seen so far. The higher counter
//! wins, and the device ID breaks a tie, so all computers pick the same clip.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::watch;

use crate::{Clipboard, ClipboardError, Devices, History, MAX_BYTES, Peer};

/// How often to look for a new copy.
const POLL: Duration = Duration::from_millis(250);
/// The same text again this soon is our own write or one copy noticed twice.
const ECHO: Duration = Duration::from_secs(2);

/// Everything that touches this computer's clipboard goes through here.
#[derive(Clone)]
pub struct ClipSync(Arc<Inner>);

struct Inner {
    /// How history names copies made on this computer.
    source: String,
    own_id: String,
    clipboard: Arc<dyn Clipboard>,
    devices: Arc<Devices>,
    history: Arc<History>,
    /// Held while a clip moves, so no two clips overtake each other.
    state: Mutex<State>,
    /// The latest copy made here. Computers that connect later never see it.
    local: watch::Sender<Option<Arc<LocalClip>>>,
    /// The highest counter so far, for computers that missed the copy itself.
    counter: watch::Sender<u64>,
    /// Open connections for each paired computer. Two can exist for a moment.
    links: Mutex<HashMap<String, Links>>,
}

struct State {
    /// The clipboard version that was last looked at.
    seen: i64,
    last: Option<(String, Instant)>,
    newest: Stamp,
}

#[derive(Default)]
struct Links {
    count: usize,
    /// Whether the other side has its switch for this computer on.
    on_there: bool,
}

/// Compared by counter first, then by device ID.
#[derive(PartialEq, PartialOrd)]
struct Stamp {
    counter: u64,
    device: String,
}

pub(crate) struct LocalClip {
    pub(crate) counter: u64,
    pub(crate) text: String,
}

impl ClipSync {
    pub fn new(
        source: &str,
        clipboard: Arc<dyn Clipboard>,
        devices: Arc<Devices>,
        history: Arc<History>,
    ) -> rusqlite::Result<Self> {
        let counter = devices.counter()?;
        let newest = Stamp {
            counter,
            device: String::new(),
        };
        let state = State {
            seen: clipboard.version(),
            last: None,
            newest,
        };
        Ok(Self(Arc::new(Inner {
            source: source.into(),
            own_id: devices.own_id()?,
            clipboard,
            devices,
            history,
            state: state.into(),
            local: watch::Sender::new(None),
            counter: watch::Sender::new(counter),
            links: Mutex::default(),
        })))
    }

    /// Notices everything copied on this computer from now on, unless paused.
    /// Never returns, so it needs its own thread.
    pub fn watch(&self) {
        loop {
            std::thread::sleep(POLL);
            self.notice(&mut self.state());
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// If the setting cannot be read, assume paused.
    pub(crate) fn paused(&self) -> bool {
        self.0.devices.paused().unwrap_or(true)
    }

    fn notice(&self, state: &mut State) {
        let version = self.0.clipboard.version();
        if version == state.seen {
            return;
        }
        if self.paused() {
            state.seen = version;
            return;
        }
        // On an error, such as another app using the clipboard, try again next time.
        let Ok(text) = self.0.clipboard.read() else {
            return;
        };
        state.seen = version;
        let Some(text) = text.filter(|t| !t.is_empty() && t.len() <= MAX_BYTES) else {
            return;
        };
        let last = state.last.as_ref();
        if !last.is_some_and(|(last, at)| *last == text && at.elapsed() < ECHO) {
            self.publish(state, &self.0.source, text);
        }
    }

    /// Makes this the newest clip and offers it to the connected computers.
    fn publish(&self, state: &mut State, source: &str, text: String) {
        let counter = state.newest.counter + 1;
        self.advance(state, counter, &self.0.own_id);
        // The clip itself did arrive, so a history problem is no reason to stop.
        let _ = self.0.history.add(source, &text);
        state.last = Some((text.clone(), Instant::now()));
        self.0
            .local
            .send_replace(Some(Arc::new(LocalClip { counter, text })));
    }

    fn advance(&self, state: &mut State, counter: u64, device: &str) {
        state.newest = Stamp {
            counter,
            device: device.into(),
        };
        // If this fails, the next connection brings the counter up to date.
        let _ = self.0.devices.set_counter(counter);
        self.0.counter.send_replace(counter);
    }

    pub(crate) fn read(&self) -> Result<Option<String>, ClipboardError> {
        self.0.clipboard.read()
    }

    /// Takes text from the iPhone, as if it was copied here.
    pub(crate) fn push(&self, source: &str, text: String) -> Result<(), ClipboardError> {
        let mut state = self.state();
        self.notice(&mut state);
        self.0.clipboard.write(&text)?;
        self.publish(&mut state, source, text);
        Ok(())
    }

    /// Takes a clip from a paired computer, if it is newer than everything here.
    pub(crate) fn receive(&self, from: &Peer, counter: u64, text: String) {
        let mut state = self.state();
        // A copy made here a moment ago has to take part in the comparison.
        self.notice(&mut state);
        let stamp = Stamp {
            counter,
            device: from.id.clone(),
        };
        if stamp <= state.newest {
            return;
        }
        // Counted even while paused, or later copies here would look old to others.
        self.advance(&mut state, counter, &from.id);
        if !self.paused() && self.0.clipboard.write(&text).is_ok() {
            let _ = self.0.history.add(&from.name, &text);
            state.last = Some((text, Instant::now()));
        }
    }

    pub(crate) fn counter(&self) -> u64 {
        self.state().newest.counter
    }

    /// Catches up with a computer that has seen more copies, without fetching them.
    pub(crate) fn catch_up(&self, counter: u64) {
        let mut state = self.state();
        if counter > state.newest.counter {
            self.advance(&mut state, counter, "");
        }
    }

    /// Copies made here from now on.
    pub(crate) fn local(&self) -> watch::Receiver<Option<Arc<LocalClip>>> {
        self.0.local.subscribe()
    }

    /// The highest counter from now on.
    pub(crate) fn counters(&self) -> watch::Receiver<u64> {
        self.0.counter.subscribe()
    }

    /// Whether a paired computer is connected right now.
    pub fn connected(&self, id: &str) -> bool {
        self.links().contains_key(id)
    }

    /// Whether a connected computer has turned off sync with this one.
    pub fn off_there(&self, id: &str) -> bool {
        self.links().get(id).is_some_and(|links| !links.on_there)
    }

    fn links(&self) -> MutexGuard<'_, HashMap<String, Links>> {
        self.0.links.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts a connection for as long as the result is kept.
    pub(crate) fn link(&self, id: &str, on_there: bool) -> Link {
        let mut links = self.links();
        let entry = links.entry(id.into()).or_default();
        entry.count += 1;
        entry.on_there = on_there;
        drop(links);
        Link(self.clone(), id.into())
    }
}

pub(crate) struct Link(ClipSync, String);

impl Drop for Link {
    fn drop(&mut self) {
        let mut links = self.0.links();
        if let Some(entry) = links.get_mut(&self.1) {
            entry.count -= 1;
            if entry.count == 0 {
                links.remove(&self.1);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[derive(Default)]
    pub(crate) struct TestClipboard(Mutex<(i64, Option<String>)>);

    impl Clipboard for TestClipboard {
        fn read(&self) -> Result<Option<String>, ClipboardError> {
            Ok(self.0.lock().unwrap().1.clone())
        }
        fn write(&self, text: &str) -> Result<(), ClipboardError> {
            let mut state = self.0.lock().unwrap();
            *state = (state.0 + 1, Some(text.into()));
            Ok(())
        }
        fn version(&self) -> i64 {
            self.0.lock().unwrap().0
        }
    }

    #[test]
    fn a_copy_made_a_moment_ago_still_counts_when_a_clip_arrives() {
        // Nothing is watching, so only the arriving clip can notice the copy. Both
        // then have counter 1, and IDs decide: "!" sorts before ours and "~" after.
        for (id, winner) in [("!", "local"), ("~", "remote")] {
            let clipboard = Arc::new(TestClipboard::default());
            let devices = Arc::new(Devices::open(":memory:".as_ref()).unwrap());
            let history = Arc::new(History::open(":memory:".as_ref()).unwrap());
            let sync = ClipSync::new("here", clipboard.clone(), devices, history).unwrap();
            let sent = sync.local();
            let peer = Peer {
                id: id.into(),
                name: "PC".into(),
            };
            clipboard.write("local").unwrap();
            sync.receive(&peer, 1, "remote".into());
            assert_eq!(clipboard.read().unwrap().as_deref(), Some(winner));
            assert!(
                sent.has_changed().unwrap(),
                "the other computer hears of it"
            );
        }
    }
}
