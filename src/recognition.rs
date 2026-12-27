use crate::steam::Client;
use pricelens::{Frame, OcrReport, OcrSession, Offer};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

static LOADED: AtomicBool = AtomicBool::new(false);

pub fn loaded() -> bool {
    LOADED.load(Ordering::Relaxed)
}

pub struct Request {
    pub frame: Frame,
    pub diagnostics: Option<std::sync::Arc<AtomicBool>>,
}

pub enum Event {
    Completed(Option<Offer>, Option<OcrReport>),
    Unloaded,
}

pub fn start() -> (Sender<Request>, Receiver<Event>) {
    let (send, frames) = mpsc::channel();
    let (reply, results) = mpsc::channel();
    thread::spawn(move || {
        let mut session = OcrSession::default();
        let mut client: Option<Client> = None;
        loop {
            // Block indefinitely when cold. While loaded, poll only the
            // process handle, even if a modal dialog blocks the UI thread.
            let frame = if let Some(end) = session.deadline() {
                let wait = end.saturating_duration_since(Instant::now());
                match frames.recv_timeout(wait.min(Duration::from_millis(100))) {
                    Ok(frame) => Some(frame),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                let Ok(frame) = frames.recv() else { break };
                Some(frame)
            };
            let exited = client.as_ref().is_some_and(Client::exited);
            if exited {
                session.unload();
            }
            if exited || session.expire(Instant::now()) {
                LOADED.store(false, Ordering::Relaxed);
                client = None;
                let _ = reply.send(Event::Unloaded);
            }
            let Some(Request { frame, diagnostics }) = frame else {
                continue;
            };
            if client.is_none() {
                client = Client::open();
            }
            let (mut offer, mut report) = if let Some(active) = diagnostics {
                session.measure(&frame, active)
            } else {
                (session.offer(&frame), None)
            };
            if client.as_ref().is_some_and(Client::exited) {
                offer = None;
                report = None;
                client = None;
            }
            // Without a waitable Steam process, never retain a model.
            if client.is_none() {
                session.unload();
            }
            LOADED.store(session.deadline().is_some(), Ordering::Relaxed);
            if reply.send(Event::Completed(offer, report)).is_err() {
                break;
            }
        }
    });
    (send, results)
}
