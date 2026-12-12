//! The X11 clipboard owner of this process, for inserting text and putting back what was on
//! the clipboard before.
//!
//! On X11 the clipboard holds no data: the application that owns the `CLIPBOARD` selection
//! hands its data to whoever asks, for as long as it stays the owner. So putting something on
//! the clipboard means owning it and answering requests on a thread. One such thread serves
//! the whole process: [`Owner::get`] starts it the first time and keeps it for the life of
//! the process, or until its connection to the X server breaks, when the next call starts a
//! new one.
//!
//! The thread offers one [`Offer`] at a time: the text being inserted, or a saved copy of the
//! clipboard (see [`Snapshot`](super::Snapshot)) put back afterwards, served target by target
//! exactly as its first owner sent it. It answers `TARGETS` and `TIMESTAMP` itself and sends
//! data larger than [`INCR_PART`] in parts, with the `INCR` protocol. When another
//! application takes the clipboard, as a copy in another application or the app's own
//! clipboard writer does, the thread receives `SelectionClear`, stops offering anything and
//! goes back to waiting; transfers already under way still finish.
//!
//! The thread holds the PRIMARY selection the same way, with offers of its own, for
//! applications that paste PRIMARY: xterm and urxvt paste it with Shift-Insert. Each
//! [`Selection`] has its current offer and its replaced ones; taking or losing one leaves
//! the other alone.
//!
//! Every ownership is taken with a real server timestamp. Those of the clipboard are
//! [marked](super::super::own) as this process's own so that the clipboard watcher skips
//! them. Offers that were replaced
//! stay around for [`LATE_REQUESTS`] to answer requests made while they were current: an
//! application that asks for the inserted text a moment after the clipboard was put back
//! still gets the text, as long as its request carries the time of its paste.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Property, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent,
    Timestamp, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;

use super::transfer::Data;
use super::{PASSWORD_HINT, front_window, intern, same_client, wait_readable, x11};
use crate::clipboard::own;
use crate::{Error, Result};

/// The largest part sent at once; larger data goes with the `INCR` protocol in parts of this
/// size. Toolkits use the same size, and every X server accepts requests this large.
pub(super) const INCR_PART: usize = 256 * 1024;

/// How long a replaced offer still answers requests made while it was current.
pub(super) const LATE_REQUESTS: Duration = Duration::from_secs(2);

/// How long an incremental transfer may wait for the requestor to take the next part.
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a caller waits for the owner thread to carry out a command.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(2);

/// The process's owner thread, see [`Owner::get`].
static OWNER: Mutex<Option<Arc<Owner>>> = Mutex::new(None);

/// A selection the owner can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Selection {
    /// `CLIPBOARD`, which applications paste with their paste shortcut.
    Clipboard,
    /// `PRIMARY`, the text selected last, which most applications paste with the middle
    /// mouse button and xterm and urxvt with Shift-Insert.
    Primary,
}

impl Selection {
    const ALL: [Self; 2] = [Self::Clipboard, Self::Primary];

    fn index(self) -> usize {
        match self {
            Self::Clipboard => 0,
            Self::Primary => 1,
        }
    }
}

/// What the owner offers: the data of each target. `TARGETS` and `TIMESTAMP` are answered
/// from it and never part of it.
#[derive(Debug, Default)]
pub(crate) struct Offer {
    pub(super) items: Vec<(Atom, Data)>,
}

impl Offer {
    /// Text, as every text target that applications ask for, marked with the password hint
    /// so that clipboard histories skip it: it is on the clipboard only for the paste.
    fn text(text: &str, atoms: &Atoms) -> Self {
        let utf8 = |kind: Atom| Data {
            kind,
            format: 8,
            bytes: text.as_bytes().to_vec(),
        };
        // STRING is Latin-1; characters beyond it cannot be sent that way.
        let latin1 = text
            .chars()
            .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
            .collect();
        let hint = Data {
            kind: atoms.password_hint,
            format: 8,
            bytes: b"secret".to_vec(),
        };
        Self {
            items: vec![
                (atoms.utf8, utf8(atoms.utf8)),
                (atoms.text_plain_utf8, utf8(atoms.text_plain_utf8)),
                (atoms.text_plain, utf8(atoms.text_plain)),
                (atoms.text, utf8(atoms.utf8)),
                (
                    AtomEnum::STRING.into(),
                    Data {
                        kind: AtomEnum::STRING.into(),
                        format: 8,
                        bytes: latin1,
                    },
                ),
                (atoms.password_hint, hint),
            ],
        }
    }

    fn get(&self, target: Atom) -> Option<&Data> {
        self.items
            .iter()
            .find(|(offered, _)| *offered == target)
            .map(|(_, data)| data)
    }
}

/// What the owner thread reports to an insertion about requests for its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Served {
    /// The application in front received data of a target, such as the text.
    Data,
    /// The application in front asked for something else, such as the targets.
    Other,
    /// Another application took one of the selections the text is offered on.
    Lost,
}

/// Requests that the owner thread answered for an offer of text, on every selection it is
/// offered on.
#[derive(Debug)]
pub(crate) struct PasteWatch {
    served: Receiver<Served>,
    /// The selections the text is offered on.
    selections: usize,
}

impl PasteWatch {
    /// Waits until the application in front has received the text, from whichever
    /// selection it asked, and then asked nothing more for `settle`; or until `timeout`
    /// passes, or other applications have taken every selection the text is offered on.
    /// Tells whether the text was received.
    pub(crate) fn wait(&self, timeout: Duration, settle: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut taken = 0;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.served.recv_timeout(left) {
                Ok(Served::Data) => break,
                Ok(Served::Other) => {}
                Ok(Served::Lost) => {
                    taken += 1;
                    if taken >= self.selections {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
        // Applications may ask for more than one target, such as rich text next to plain.
        let last = deadline + settle;
        loop {
            let left = settle.min(last.saturating_duration_since(Instant::now()));
            if left.is_zero() {
                return true;
            }
            match self.served.recv_timeout(left) {
                Ok(Served::Data | Served::Other) => {}
                Ok(Served::Lost) | Err(_) => return true,
            }
        }
    }
}

/// The atoms the owner works with. Atoms are the same for every client of a display.
#[derive(Debug, Clone, Copy)]
struct Atoms {
    clipboard: Atom,
    primary: Atom,
    targets: Atom,
    timestamp: Atom,
    incr: Atom,
    utf8: Atom,
    text: Atom,
    text_plain: Atom,
    text_plain_utf8: Atom,
    password_hint: Atom,
    active_window: Atom,
    /// A property of the owner's window, changed to learn the server time.
    clock: Atom,
}

impl Atoms {
    fn intern(conn: &RustConnection) -> Result<Self> {
        Ok(Self {
            clipboard: intern(conn, b"CLIPBOARD")?,
            primary: AtomEnum::PRIMARY.into(),
            targets: intern(conn, b"TARGETS")?,
            timestamp: intern(conn, b"TIMESTAMP")?,
            incr: intern(conn, b"INCR")?,
            utf8: intern(conn, b"UTF8_STRING")?,
            text: intern(conn, b"TEXT")?,
            text_plain: intern(conn, b"text/plain")?,
            text_plain_utf8: intern(conn, b"text/plain;charset=utf-8")?,
            password_hint: intern(conn, PASSWORD_HINT)?,
            active_window: intern(conn, b"_NET_ACTIVE_WINDOW")?,
            clock: intern(conn, b"SPELLBAR_CLOCK")?,
        })
    }

    fn selection(&self, selection: Selection) -> Atom {
        match selection {
            Selection::Clipboard => self.clipboard,
            Selection::Primary => self.primary,
        }
    }

    /// The selection named by `atom`, if the owner holds such selections.
    fn selection_named(&self, atom: Atom) -> Option<Selection> {
        Selection::ALL
            .into_iter()
            .find(|&selection| self.selection(selection) == atom)
    }
}

/// What a caller asks of the owner thread.
enum Command {
    /// Take the selection and offer this. With `paste`, report requests from the application
    /// in front.
    Own {
        selection: Selection,
        offer: Arc<Offer>,
        paste: Option<Sender<Served>>,
        done: Sender<Result<()>>,
    },
    /// Give up the selection, unless another application took it already.
    Release {
        selection: Selection,
        done: Sender<Result<()>>,
    },
}

/// A handle to the owner thread.
pub(crate) struct Owner {
    commands: Sender<Command>,
    /// Written to after each command, to wake the thread from waiting for X events.
    wake: UnixStream,
    thread: JoinHandle<()>,
    atoms: Atoms,
}

impl std::fmt::Debug for Owner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Owner").finish_non_exhaustive()
    }
}

impl Owner {
    /// The owner thread of the process, started on first use.
    pub(crate) fn get() -> Result<Arc<Self>> {
        let mut slot = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(owner) = slot.as_ref()
            && !owner.thread.is_finished()
        {
            return Ok(Arc::clone(owner));
        }
        let owner = Arc::new(Self::start()?);
        *slot = Some(Arc::clone(&owner));
        Ok(owner)
    }

    fn start() -> Result<Self> {
        let (wake, woken) = UnixStream::pair().map_err(|err| x11("start the owner", err))?;
        woken
            .set_nonblocking(true)
            .map_err(|err| x11("start the owner", err))?;
        let (commands, received) = mpsc::channel();
        let (started, start) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("clipboard-owner".into())
            .spawn(move || match Server::connect(woken, received) {
                Ok(mut server) => {
                    let _ = started.send(Ok(server.atoms));
                    if let Err(err) = server.run() {
                        log::warn!("the clipboard owner stopped: {err}");
                    }
                }
                Err(err) => {
                    let _ = started.send(Err(err));
                }
            })
            .map_err(|err| Error::os("start the clipboard owner", err))?;
        let atoms = start
            .recv()
            .map_err(|_| Error::os("start the clipboard owner", "the thread ended"))??;
        Ok(Self {
            commands,
            wake,
            thread,
            atoms,
        })
    }

    /// Takes each of `selections` and offers `text` on it, see [`Offer::text`]. The
    /// returned watch reports requests for it from the application in front, on any of
    /// them. Fails when any selection could not be taken; those taken before stay taken.
    pub(crate) fn own_text(&self, text: &str, selections: &[Selection]) -> Result<PasteWatch> {
        let (paste, served) = mpsc::channel();
        let offer = Arc::new(Offer::text(text, &self.atoms));
        for &selection in selections {
            self.run(|done| Command::Own {
                selection,
                offer: Arc::clone(&offer),
                paste: Some(paste.clone()),
                done,
            })?;
        }
        Ok(PasteWatch {
            served,
            selections: selections.len(),
        })
    }

    /// Takes `selection` and offers `offer` on it.
    pub(crate) fn own(&self, selection: Selection, offer: Arc<Offer>) -> Result<()> {
        self.run(|done| Command::Own {
            selection,
            offer,
            paste: None,
            done,
        })
    }

    /// Gives up `selection`, leaving it empty, unless another application took it already.
    pub(crate) fn release(&self, selection: Selection) -> Result<()> {
        self.run(|done| Command::Release { selection, done })
    }

    fn run(&self, command: impl FnOnce(Sender<Result<()>>) -> Command) -> Result<()> {
        let (done, result) = mpsc::channel();
        let stopped = || Error::os("X11", "the clipboard owner has stopped");
        self.commands.send(command(done)).map_err(|_| stopped())?;
        (&self.wake)
            .write_all(&[1])
            .map_err(|err| x11("wake the clipboard owner", err))?;
        match result.recv_timeout(COMMAND_TIMEOUT) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => Err(x11(
                "use the clipboard",
                "the clipboard owner did not answer",
            )),
            Err(RecvTimeoutError::Disconnected) => Err(stopped()),
        }
    }
}

/// An offer, and since when it is or was on its selection.
struct Owned {
    offer: Arc<Offer>,
    /// The timestamp the selection was taken with.
    since: Timestamp,
    /// When another offer replaced it, or the selection was given up or lost.
    replaced: Option<Instant>,
    paste: Option<Watch>,
}

/// Reports requests for an offer of text from the application in front.
struct Watch {
    /// A window of the application in front, `None` when unknown: then every requestor
    /// counts.
    front: Option<Window>,
    served: Sender<Served>,
}

/// A transfer of data in parts, with the `INCR` protocol.
struct Transfer {
    requestor: Window,
    property: Atom,
    offer: Arc<Offer>,
    target: Atom,
    /// Bytes sent so far.
    sent: usize,
    /// When the requestor must have taken the current part.
    deadline: Instant,
    /// Told once the last part is taken.
    served: Option<Sender<Served>>,
}

/// The owner thread's connection and state.
struct Server {
    conn: RustConnection,
    root: Window,
    window: Window,
    atoms: Atoms,
    woken: UnixStream,
    commands: Receiver<Command>,
    /// For each [`Selection`], by its index: the current offer last, with the replaced ones
    /// that still answer late requests.
    offers: [VecDeque<Owned>; 2],
    transfers: Vec<Transfer>,
    /// Events read while waiting for something else, handled next.
    deferred: VecDeque<Event>,
    /// The size of the parts of incremental transfers.
    part: usize,
}

impl Server {
    fn connect(woken: UnixStream, commands: Receiver<Command>) -> Result<Self> {
        let (conn, screen) = x11rb::connect(None).map_err(|err| {
            Error::unsupported(format!("owning the clipboard needs an X display: {err}"))
        })?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| x11("find the screen", "no such screen"))?
            .root;
        let window = conn
            .generate_id()
            .map_err(|err| x11("create a window", err))?;
        // Property changes on the window tell the server time.
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .map_err(|err| x11("create a window", err))?;
        let atoms = Atoms::intern(&conn)?;
        // Leave room for the request header.
        let part = INCR_PART.min(conn.maximum_request_bytes().saturating_sub(1024)) / 4 * 4;
        Ok(Self {
            conn,
            root,
            window,
            atoms,
            woken,
            commands,
            offers: [VecDeque::new(), VecDeque::new()],
            transfers: Vec::new(),
            deferred: VecDeque::new(),
            part,
        })
    }

    /// Serves until the connection breaks.
    fn run(&mut self) -> Result<()> {
        loop {
            loop {
                match self.commands.try_recv() {
                    Ok(command) => self.command(command),
                    Err(TryRecvError::Empty) => break,
                    // The handle is gone: the process no longer needs the owner.
                    Err(TryRecvError::Disconnected) => return Ok(()),
                }
            }
            while let Some(event) = self.pending_event()? {
                self.handle(event)?;
            }
            self.expire(Instant::now());
            self.conn
                .flush()
                .map_err(|err| x11("answer requests", err))?;
            let fds = [self.conn.stream().as_raw_fd(), self.woken.as_raw_fd()];
            wait_readable(&fds, self.next_deadline())?;
            self.drain_wake();
        }
    }

    /// An event read earlier or waiting on the connection, without blocking.
    fn pending_event(&mut self) -> Result<Option<Event>> {
        if let Some(event) = self.deferred.pop_front() {
            return Ok(Some(event));
        }
        self.conn
            .poll_for_event()
            .map_err(|err| x11("read events", err))
    }

    fn drain_wake(&mut self) {
        let mut buffer = [0; 64];
        loop {
            match self.woken.read(&mut buffer) {
                Ok(0) => return,
                Ok(_) => {}
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(_) => return,
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Own {
                selection,
                offer,
                paste,
                done,
            } => {
                let _ = done.send(self.own(selection, offer, paste));
            }
            Command::Release { selection, done } => {
                let _ = done.send(self.release(selection));
            }
        }
    }

    fn own(
        &mut self,
        selection: Selection,
        offer: Arc<Offer>,
        paste: Option<Sender<Served>>,
    ) -> Result<()> {
        let since = self.timestamp()?;
        if selection == Selection::Clipboard {
            // Before the watcher can hear of the change.
            own::mark(u64::from(since));
        }
        self.conn
            .set_selection_owner(self.window, self.atoms.selection(selection), since)
            .map_err(|err| x11(taking(selection), err))?;
        if !self.owns(selection)? {
            return Err(x11(
                taking(selection),
                "another application took it at the same time",
            ));
        }
        let front = paste
            .as_ref()
            .and_then(|_| front_window(&self.conn, self.root, self.atoms.active_window));
        self.replace_all(selection);
        self.offers[selection.index()].push_back(Owned {
            offer,
            since,
            replaced: None,
            paste: paste.map(|served| Watch { front, served }),
        });
        Ok(())
    }

    fn release(&mut self, selection: Selection) -> Result<()> {
        let current = self.offers[selection.index()]
            .back()
            .filter(|owned| owned.replaced.is_none());
        if let Some(current) = current {
            // With the time it was taken, this has no effect when another application has
            // taken the selection since.
            self.conn
                .set_selection_owner(x11rb::NONE, self.atoms.selection(selection), current.since)
                .map_err(|err| x11("give up a selection", err))?;
            self.conn
                .flush()
                .map_err(|err| x11("give up a selection", err))?;
        }
        self.replace_all(selection);
        Ok(())
    }

    /// Marks every offer of `selection` as replaced, from now on.
    fn replace_all(&mut self, selection: Selection) {
        let now = Instant::now();
        for owned in &mut self.offers[selection.index()] {
            owned.replaced.get_or_insert(now);
        }
    }

    fn owns(&self, selection: Selection) -> Result<bool> {
        let owner = self
            .conn
            .get_selection_owner(self.atoms.selection(selection))
            .map_err(|err| x11("find the owner of a selection", err))?
            .reply()
            .map_err(|err| x11("find the owner of a selection", err))?
            .owner;
        Ok(owner == self.window)
    }

    /// The server's current time: appending nothing to a property of our window still
    /// reports a change, with the time.
    fn timestamp(&mut self) -> Result<Timestamp> {
        self.conn
            .change_property(
                PropMode::APPEND,
                self.window,
                self.atoms.clock,
                AtomEnum::INTEGER,
                32,
                0,
                &[],
            )
            .map_err(|err| x11("read the server time", err))?;
        self.conn
            .flush()
            .map_err(|err| x11("read the server time", err))?;
        let deadline = Instant::now() + COMMAND_TIMEOUT;
        let mut other = Vec::new();
        let time = loop {
            let Some(event) = super::next_event(&self.conn, deadline)? else {
                break None;
            };
            match event {
                Event::PropertyNotify(notify)
                    if notify.window == self.window && notify.atom == self.atoms.clock =>
                {
                    break Some(notify.time);
                }
                event => other.push(event),
            }
        };
        self.deferred.extend(other);
        time.ok_or_else(|| x11("read the server time", "the server did not answer"))
    }

    fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::SelectionRequest(request) => self.answer(&request),
            Event::SelectionClear(clear) => {
                let Some(selection) = self.atoms.selection_named(clear.selection) else {
                    return Ok(());
                };
                // A clear can be older than taking the selection again with the same window.
                if !self.owns(selection)? {
                    self.lost(selection);
                }
                Ok(())
            }
            Event::PropertyNotify(notify) if notify.state == Property::DELETE => {
                self.next_part(notify.window, notify.atom)
            }
            Event::Error(err) => {
                // Usually a requestor that went away during a transfer.
                log::debug!("the clipboard owner got an X error: {err:?}");
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Another application took `selection`.
    fn lost(&mut self, selection: Selection) {
        for owned in &mut self.offers[selection.index()] {
            if owned.replaced.is_none()
                && let Some(watch) = &owned.paste
            {
                let _ = watch.served.send(Served::Lost);
            }
        }
        self.replace_all(selection);
    }

    fn answer(&mut self, request: &SelectionRequestEvent) -> Result<()> {
        // Obsolete clients name no property: the target is the property then.
        let property = if request.property == x11rb::NONE {
            request.target
        } else {
            request.property
        };
        let offers = self
            .atoms
            .selection_named(request.selection)
            .map(|selection| &self.offers[selection.index()]);
        let owned = offers.and_then(|offers| Some(&offers[offer_at(offers, request.time)?]));
        let Some(owned) = owned else {
            return self.notify(request, x11rb::NONE);
        };
        let offer = Arc::clone(&owned.offer);
        let since = owned.since;
        let mask = self.conn.setup().resource_id_mask;
        let served = owned.paste.as_ref().and_then(|watch| {
            let front = watch
                .front
                .is_none_or(|front| same_client(request.requestor, front, mask));
            front.then(|| watch.served.clone())
        });
        let write = |kind: Atom, format: u8, bytes: &[u8]| {
            put(&self.conn, request.requestor, property, kind, format, bytes)
        };
        if request.target == self.atoms.targets {
            let mut targets = vec![self.atoms.targets, self.atoms.timestamp];
            targets.extend(offer.items.iter().map(|(target, _)| *target));
            write(AtomEnum::ATOM.into(), 32, &words(&targets))?;
            report(served.as_ref(), Served::Other);
        } else if request.target == self.atoms.timestamp {
            write(AtomEnum::INTEGER.into(), 32, &words(&[since]))?;
            report(served.as_ref(), Served::Other);
        } else if let Some(data) = offer.get(request.target) {
            if data.bytes.len() > self.part {
                return self.start_transfer(request, property, offer.clone(), served);
            }
            write(data.kind, data.format, &data.bytes)?;
            report(served.as_ref(), Served::Data);
        } else {
            return self.notify(request, x11rb::NONE);
        }
        self.notify(request, property)
    }

    /// Announces a transfer in parts; the requestor asks for each part by deleting the
    /// property, see [`Self::next_part`].
    fn start_transfer(
        &mut self,
        request: &SelectionRequestEvent,
        property: Atom,
        offer: Arc<Offer>,
        served: Option<Sender<Served>>,
    ) -> Result<()> {
        let size = offer.get(request.target).map_or(0, |data| {
            u32::try_from(data.bytes.len()).unwrap_or(u32::MAX)
        });
        self.conn
            .change_window_attributes(
                request.requestor,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
            )
            .map_err(|err| x11("start a transfer", err))?;
        put(
            &self.conn,
            request.requestor,
            property,
            self.atoms.incr,
            32,
            &words(&[size]),
        )?;
        self.transfers.push(Transfer {
            requestor: request.requestor,
            property,
            offer,
            target: request.target,
            sent: 0,
            deadline: Instant::now() + TRANSFER_TIMEOUT,
            served,
        });
        self.notify(request, property)
    }

    /// Sends the next part of the transfer to `window` in `property`, once the requestor has
    /// deleted the previous one; an empty part ends the transfer.
    fn next_part(&mut self, window: Window, property: Atom) -> Result<()> {
        let Some(index) = self
            .transfers
            .iter()
            .position(|t| t.requestor == window && t.property == property)
        else {
            return Ok(());
        };
        let transfer = &mut self.transfers[index];
        let Some(data) = transfer.offer.get(transfer.target) else {
            return Ok(());
        };
        let end = data.bytes.len().min(transfer.sent + self.part);
        let part = &data.bytes[transfer.sent..end];
        put(&self.conn, window, property, data.kind, data.format, part)?;
        transfer.deadline = Instant::now() + TRANSFER_TIMEOUT;
        if part.is_empty() {
            let transfer = self.transfers.swap_remove(index);
            report(transfer.served.as_ref(), Served::Data);
            self.forget_requestor(window);
        } else {
            transfer.sent = end;
        }
        Ok(())
    }

    /// Stops listening to the requestor's property changes once no transfer to it is left.
    fn forget_requestor(&self, window: Window) {
        if self.transfers.iter().all(|t| t.requestor != window) {
            // The window may be gone already, which only causes an error event.
            let _ = self.conn.change_window_attributes(
                window,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT),
            );
        }
    }

    fn notify(&self, request: &SelectionRequestEvent, property: Atom) -> Result<()> {
        let event = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property,
        };
        self.conn
            .send_event(false, request.requestor, EventMask::NO_EVENT, event)
            .map_err(|err| x11("answer a request", err))?;
        Ok(())
    }

    /// Drops transfers whose requestor stopped taking parts, and replaced offers that are
    /// too old for late requests.
    fn expire(&mut self, now: Instant) {
        let (expired, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.transfers)
            .into_iter()
            .partition(|t| t.deadline <= now);
        self.transfers = kept;
        for transfer in expired {
            log::debug!("a clipboard transfer stopped halfway");
            self.forget_requestor(transfer.requestor);
        }
        for offers in &mut self.offers {
            offers.retain(|owned| owned.replaced.is_none_or(|at| now < at + LATE_REQUESTS));
        }
    }

    /// When something next expires.
    fn next_deadline(&self) -> Option<Instant> {
        let transfers = self.transfers.iter().map(|t| t.deadline);
        let offers = self
            .offers
            .iter()
            .flatten()
            .filter_map(|owned| owned.replaced.map(|at| at + LATE_REQUESTS));
        transfers.chain(offers).min()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.window);
        let _ = self.conn.flush();
    }
}

/// Which offer answers a request made at `time`: the newest one taken at or before it. A
/// request without a time (`CurrentTime`) gets the newest offer, and one older than every
/// offer gets the oldest: such stale times come from applications that reuse the time of an
/// earlier event.
fn offer_at(offers: &VecDeque<Owned>, time: Timestamp) -> Option<usize> {
    let since: Vec<Timestamp> = offers.iter().map(|owned| owned.since).collect();
    pick(&since, time)
}

fn pick(since: &[Timestamp], time: Timestamp) -> Option<usize> {
    if since.is_empty() {
        return None;
    }
    if time == x11rb::CURRENT_TIME {
        return Some(since.len() - 1);
    }
    Some(since.iter().rposition(|&taken| taken <= time).unwrap_or(0))
}

/// What failed when `selection` could not be taken.
fn taking(selection: Selection) -> &'static str {
    match selection {
        Selection::Clipboard => "take the clipboard",
        Selection::Primary => "take the primary selection",
    }
}

fn report(served: Option<&Sender<Served>>, what: Served) {
    if let Some(served) = served {
        // The insertion may have stopped listening already.
        let _ = served.send(what);
    }
}

/// Puts `bytes`, items of `format` bits, into a property of the requestor.
fn put(
    conn: &RustConnection,
    window: Window,
    property: Atom,
    kind: Atom,
    format: u8,
    bytes: &[u8],
) -> Result<()> {
    let format = if matches!(format, 16 | 32) { format } else { 8 };
    let items = bytes.len() / usize::from(format / 8);
    let items = u32::try_from(items).map_err(|_| x11("answer a request", "too much data"))?;
    conn.change_property(
        PropMode::REPLACE,
        window,
        property,
        kind,
        format,
        items,
        bytes,
    )
    .map_err(|err| x11("answer a request", err))?;
    Ok(())
}

/// 32-bit items in this client's byte order.
fn words(items: &[u32]) -> Vec<u8> {
    items.iter().flat_map(|item| item.to_ne_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_get_the_offer_current_at_their_time() {
        assert_eq!(pick(&[], 5), None);
        let since = [100, 200];
        assert_eq!(pick(&since, x11rb::CURRENT_TIME), Some(1));
        assert_eq!(pick(&since, 250), Some(1));
        assert_eq!(pick(&since, 200), Some(1));
        // Asked while the first offer was current, answered after the second replaced it.
        assert_eq!(pick(&since, 150), Some(0));
        // A stale time from before both.
        assert_eq!(pick(&since, 50), Some(0));
    }

    #[test]
    fn items_are_sent_in_the_byte_order_of_this_client() {
        assert_eq!(
            words(&[1, 0x0102_0304]),
            [1u32.to_ne_bytes(), 0x0102_0304u32.to_ne_bytes()].concat()
        );
    }
}
