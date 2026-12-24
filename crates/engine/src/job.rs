//! Simulations beside the caller: a [`Job`] runs one analysis command on a
//! copy of the session in a thread of its own, so that a window goes on
//! drawing and taking input meanwhile. The caller looks in with
//! [`Job::finish`], reads [`Job::progress`] and may [`Job::stop`] it.
//!
//! The command and its result are those of [`Registry::call`]. Where there
//! are no threads (the browser) the command runs inside [`Job::finish`],
//! on the second call, so that the caller can say so on the screen first.

use crate::{Registry, Result, RunControl, Session};
use cc_doc::Document;
use cc_spice_core::SpiceError;
use serde_json::Value;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

/// Commands that only calculate, for as long as the circuit takes.
const RUNS: [&str; 9] = [
    "sim.measure",
    "sim.monte_carlo",
    "sim.run_ac",
    "sim.run_dc",
    "sim.run_fourier",
    "sim.run_noise",
    "sim.run_op",
    "sim.run_tran",
    "sim.step",
];

/// Stack of the thread, as much as a main thread usually has.
const STACK: usize = 8 << 20;

/// Whether command `id` may run as a [`Job`].
pub fn runs_aside(id: &str) -> bool {
    RUNS.contains(&id)
}

/// All a run needs; it shares nothing with the caller's session.
#[derive(Clone)]
struct Work {
    registry: Arc<Registry>,
    session: Session,
    id: String,
    params: Value,
}

struct Done {
    out: Result<Value>,
    session: Session,
}

impl Work {
    fn run(mut self) -> Box<Done> {
        let out = self
            .registry
            .call(&mut self.session, &self.id, &self.params);
        Box::new(Done {
            out,
            session: self.session,
        })
    }
}

enum State {
    Thread(Receiver<Box<Done>>),
    /// No thread: the work, and whether the caller has looked in once.
    Here(Box<Work>, bool),
    Over,
}

/// One analysis command under way. Dropping it stops the run.
pub struct Job {
    id: String,
    params: Value,
    control: RunControl,
    state: State,
    /// The document the run works on, and the revision last compared.
    doc: Document,
    revision: u64,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.control.stop();
    }
}

impl Job {
    /// Starts command `id` (one that [`runs_aside`]) on the session as it
    /// is now.
    pub fn start(registry: &Arc<Registry>, session: &Session, id: &str, params: &Value) -> Self {
        Self::start_in(registry, session, id, params, cfg!(target_arch = "wasm32"))
    }

    /// [`Job::start`], without a thread if `here`.
    pub fn start_in(
        registry: &Arc<Registry>,
        session: &Session,
        id: &str,
        params: &Value,
        here: bool,
    ) -> Self {
        let mut copy = Session::new();
        copy.doc = session.doc.clone();
        copy.control = RunControl::new();
        if id == crate::commands::measure::ID {
            // Its statements may read the last results.
            copy.last_op.clone_from(&session.last_op);
            copy.last_tran.clone_from(&session.last_tran);
            copy.last_dc.clone_from(&session.last_dc);
            copy.last_ac.clone_from(&session.last_ac);
            copy.last_noise.clone_from(&session.last_noise);
            copy.last_fourier.clone_from(&session.last_fourier);
        }
        let control = copy.control.clone();
        let work = Work {
            registry: registry.clone(),
            session: copy,
            id: id.to_owned(),
            params: params.clone(),
        };
        let state = if here {
            State::Here(Box::new(work), false)
        } else {
            let (send, receive) = channel();
            let copy = work.clone();
            let thread = std::thread::Builder::new()
                .name("simulation".into())
                .stack_size(STACK)
                // Nobody listens any more: the result has no use.
                .spawn(move || drop(send.send(copy.run())));
            match thread {
                Ok(_) => State::Thread(receive),
                Err(_) => State::Here(Box::new(work), false),
            }
        };
        Self {
            id: id.to_owned(),
            params: params.clone(),
            control,
            state,
            doc: session.doc.clone(),
            revision: session.revision,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn params(&self) -> &Value {
        &self.params
    }

    /// Whether the run holds up the caller while it works (no threads), so
    /// that it cannot be stopped either.
    pub fn holds_up(&self) -> bool {
        matches!(self.state, State::Here(..))
    }

    /// The finished fraction, 0..=1; 0 while it is not known.
    pub fn progress(&self) -> f64 {
        self.control.progress()
    }

    /// Asks the run to end; [`Job::finish`] then gives the error
    /// `the simulation was stopped`.
    pub fn stop(&self) {
        self.control.stop();
    }

    /// Whether the session's circuit is still the one the run works on.
    /// Moving parts on the board changes nothing here, as with the results
    /// a session keeps.
    pub fn fits(&mut self, session: &Session) -> bool {
        if self.revision == session.revision {
            return true;
        }
        let same = self.doc.schematic == session.doc.schematic
            && self.doc.parameters == session.doc.parameters;
        if same {
            self.revision = session.revision;
        }
        same
    }

    /// The command's result once it is there, waiting at most `wait` for
    /// it. The session then holds what the command keeps for the plots,
    /// unless its circuit has changed: that run counts as stopped. `None`
    /// while the run goes on, and after its result was given.
    pub fn finish(&mut self, session: &mut Session, wait: Duration) -> Option<Result<Value>> {
        let done = match std::mem::replace(&mut self.state, State::Over) {
            State::Over => return None,
            State::Here(work, false) => {
                self.state = State::Here(work, true);
                return None;
            }
            State::Here(work, true) => work.run(),
            State::Thread(receive) => match receive.recv_timeout(wait) {
                Ok(done) => done,
                Err(RecvTimeoutError::Timeout) => {
                    self.state = State::Thread(receive);
                    return None;
                }
                // The thread ended without a word, as it does when it runs
                // out of memory for the result.
                Err(RecvTimeoutError::Disconnected) => {
                    return Some(Err(crate::EngineError::Io(
                        "the simulation ended without a result".into(),
                    )));
                }
            },
        };
        if !self.fits(session) {
            return Some(Err(SpiceError::Stopped.into()));
        }
        let Done { out, session: run } = *done;
        if out.is_ok() {
            session.take_results(run);
        }
        Some(out)
    }
}

impl Session {
    /// Takes over the results another session calculated.
    fn take_results(&mut self, run: Session) {
        fn put<T>(slot: &mut Option<T>, new: Option<T>) {
            if new.is_some() {
                *slot = new;
            }
        }
        put(&mut self.last_op, run.last_op);
        put(&mut self.last_tran, run.last_tran);
        put(&mut self.last_dc, run.last_dc);
        put(&mut self.last_ac, run.last_ac);
        put(&mut self.last_noise, run.last_noise);
        put(&mut self.last_fourier, run.last_fourier);
        put(&mut self.last_measure, run.last_measure);
        put(&mut self.last_monte_carlo, run.last_monte_carlo);
    }
}
