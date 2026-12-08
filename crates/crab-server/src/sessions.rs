//! Guest session storage for the browser demo server.
//!
//! Each visitor gets an isolated in-memory [`Session`] keyed by an HttpOnly cookie.
//! Idle sessions are reaped on a timer and least-recently-active sessions are evicted
//! when `max_sessions` is reached so the server stays comfortably inside a 1 GB VPS.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crab_app::newproject;
use crab_app::settings::EditorSettings;
use crab_app::sim::SimHandle;
use crab_app::state::{AppState, EditLock};
use crab_core::Library;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use uuid::Uuid;

pub const SESSION_COOKIE: &str = "crab_demo_session";
const DEFAULT_EXAMPLE: &str = "pump";
const WS_CHANNEL_CAPACITY: usize = 64;

/// RAII token holding one global active-simulation slot.
pub struct SimSlotToken {
    counter: Arc<AtomicUsize>,
}

impl Drop for SimSlotToken {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Active simulation of one guest session; dropping it stops the simulation thread,
/// unlocks editing on the session's `AppState` and frees the global simulation slot.
pub struct SimLease {
    handle: SimHandle,
    edit_lock: Arc<EditLock>,
    _slot: SimSlotToken,
}

impl SimLease {
    pub fn new(handle: SimHandle, edit_lock: Arc<EditLock>, slot: SimSlotToken) -> Self {
        Self {
            handle,
            edit_lock,
            _slot: slot,
        }
    }

    pub fn handle(&self) -> &SimHandle {
        &self.handle
    }
}

impl Drop for SimLease {
    fn drop(&mut self) {
        self.edit_lock.set_sim(false);
    }
}

/// Isolated in-memory workspace of one browser demo visitor.
pub struct Session {
    pub state: Arc<Mutex<AppState>>,
    pub edit_lock: Arc<EditLock>,
    pub sim: Mutex<Option<SimLease>>,
    pub settings: Mutex<EditorSettings>,
    pub events: broadcast::Sender<String>,
    last_active: Mutex<Instant>,
}

impl Session {
    fn new(library_dir: PathBuf, library: Library, examples_dir: &Path) -> Self {
        let mut app = AppState::new_with_library(library_dir, library);
        // Load a ready-to-play example so visitors see a working schematic right away.
        if let Ok(project) = newproject::load_example(examples_dir, DEFAULT_EXAMPLE).or_else(|_| {
            newproject::examples_in(examples_dir)
                .into_iter()
                .next()
                .ok_or_else(|| "no examples".to_owned())
                .and_then(|first| newproject::load_example(examples_dir, &first.id))
        }) {
            let _ = app.open_project_obj(project);
        }
        let edit_lock = app.edit_lock();
        let (events, _) = broadcast::channel(WS_CHANNEL_CAPACITY);
        let settings = EditorSettings {
            autosave_minutes: 0,
            wamrc_path: String::new(),
            language: "ru".to_owned(),
        };
        Self {
            state: Arc::new(Mutex::new(app)),
            edit_lock,
            sim: Mutex::new(None),
            settings: Mutex::new(settings),
            events,
            last_active: Mutex::new(Instant::now()),
        }
    }

    pub fn touch(&self) {
        if let Ok(mut ts) = self.last_active.lock() {
            *ts = Instant::now();
        }
    }

    pub fn last_active(&self) -> Instant {
        self.last_active
            .lock()
            .map(|t| *t)
            .unwrap_or_else(|_| Instant::now())
    }

    pub fn lock_state(&self) -> Result<MutexGuard<'_, AppState>, String> {
        self.state
            .lock()
            .map_err(|_| "Внутренняя ошибка сессии: обновите страницу".to_owned())
    }

    /// Stops any running simulation in this session and unlocks schema editing.
    pub fn stop_sim(&self) {
        if let Ok(mut slot) = self.sim.lock() {
            slot.take();
        }
        self.edit_lock.set_sim(false);
    }

    /// Broadcasts a JSON event frame to all WebSockets attached to this session.
    pub fn emit(&self, event: &str, payload: Value) {
        let msg = json!({ "event": event, "payload": payload }).to_string();
        let _ = self.events.send(msg);
    }
}

/// Shared store of all guest sessions and resource caps.
pub struct SessionStore {
    library_dir: PathBuf,
    base_library: Library,
    examples_dir: PathBuf,
    max_sessions: usize,
    session_ttl: Duration,
    max_sims: usize,
    active_sims: Arc<AtomicUsize>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
}

impl SessionStore {
    pub fn new(
        library_dir: PathBuf,
        examples_dir: PathBuf,
        max_sessions: usize,
        session_ttl: Duration,
        max_sims: usize,
    ) -> Self {
        let base_library = Library::load(&library_dir)
            .map(|(l, _)| l)
            .unwrap_or_default();
        Self {
            library_dir,
            base_library,
            examples_dir,
            max_sessions: max_sessions.max(1),
            session_ttl,
            max_sims: max_sims.max(1),
            active_sims: Arc::new(AtomicUsize::new(0)),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub fn examples_dir(&self) -> &Path {
        &self.examples_dir
    }

    pub fn session_count(&self) -> usize {
        self.sessions.lock().map(|m| m.len()).unwrap_or(0)
    }

    pub fn active_sims(&self) -> usize {
        self.active_sims.load(Ordering::Acquire)
    }

    /// Looks up an existing session by id, or creates a new guest session.
    /// Returns `(session_id, created_new, session)`.
    pub fn get_or_create(&self, id: Option<&str>) -> (String, bool, Arc<Session>) {
        let mut map = self
            .sessions
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(existing_id) = id {
            if let Some(session) = map.get(existing_id) {
                session.touch();
                return (existing_id.to_owned(), false, Arc::clone(session));
            }
        }
        // Evict expired sessions first, then least-recently-active if still at capacity.
        let now = Instant::now();
        map.retain(|_, s| now.saturating_duration_since(s.last_active()) < self.session_ttl);
        while map.len() >= self.max_sessions {
            let oldest = map
                .iter()
                .min_by_key(|(_, s)| s.last_active())
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => {
                    if let Some(evicted) = map.remove(&k) {
                        evicted.stop_sim();
                    }
                }
                None => break,
            }
        }
        let new_id = Uuid::new_v4().simple().to_string();
        let session = Arc::new(Session::new(
            self.library_dir.clone(),
            self.base_library.clone(),
            &self.examples_dir,
        ));
        map.insert(new_id.clone(), Arc::clone(&session));
        (new_id, true, session)
    }

    /// Removes sessions idle longer than `session_ttl`; returns how many were removed.
    pub fn reap_expired(&self) -> usize {
        let mut map = self
            .sessions
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let now = Instant::now();
        let before = map.len();
        let mut expired = Vec::new();
        map.retain(|_, s| {
            let keep = now.saturating_duration_since(s.last_active()) < self.session_ttl;
            if !keep {
                expired.push(Arc::clone(s));
            }
            keep
        });
        drop(map);
        for s in expired {
            s.stop_sim();
        }
        before - self.session_count()
    }

    /// Acquires one global simulation slot, failing with a friendly message if all slots are busy.
    pub fn try_acquire_sim_slot(&self) -> Result<SimSlotToken, String> {
        let mut cur = self.active_sims.load(Ordering::Acquire);
        loop {
            if cur >= self.max_sims {
                return Err(format!(
                    "Сейчас заняты все слоты симуляции ({}). Попробуйте через минуту.",
                    self.max_sims
                ));
            }
            match self.active_sims.compare_exchange_weak(
                cur,
                cur + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Ok(SimSlotToken {
                        counter: Arc::clone(&self.active_sims),
                    });
                }
                Err(actual) => cur = actual,
            }
        }
    }
}
