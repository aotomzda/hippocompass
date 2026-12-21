//! Host-local generic JSON configuration store and live file watcher.
//!
//! The host does not interpret configuration keys: it loads a JSON document from
//! `Paths::config` (default `config.json` at the repository root, overridable with
//! `HIPPOCOMPASS_CONFIG`), exposes the current snapshot through `@app/config`, and
//! notifies mounted content on changes. Missing or invalid files never fail startup:
//! the store falls back to `{}` (and keeps the last good value on later bad edits),
//! logging each bad snapshot once until the file changes again.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Map, Value};

/// Shared host log buffer (UI-thread only). Script `console` output and host warnings and
/// errors both land here so tests and diagnostics can inspect them.
pub type LogBuffer = Rc<RefCell<Vec<String>>>;

/// Create an empty shared host log buffer.
pub fn new_log_buffer() -> LogBuffer {
    Rc::new(RefCell::new(Vec::new()))
}

/// Result of one config file scan.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigChange {
    /// File text is unchanged from the last attempted snapshot (or never changed).
    Unchanged,
    /// New valid JSON was loaded into the shared snapshot.
    Valid(Value),
    /// The file changed to invalid JSON or became unreadable; the previous value is kept.
    Invalid,
}

/// Shared generic config snapshot plus last-attempted text tracking.
pub struct ConfigStore {
    path: PathBuf,
    value: RefCell<Value>,
    last_text: RefCell<Option<String>>,
    logs: LogBuffer,
}

impl std::fmt::Debug for ConfigStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigStore")
            .field("path", &self.path)
            .field("value", &self.value.borrow())
            .finish()
    }
}

impl ConfigStore {
    /// Load `path` tolerantly at startup. Missing or invalid content logs a warning and
    /// starts from an empty JSON object; a valid file becomes the initial snapshot.
    pub fn load(path: PathBuf, logs: LogBuffer) -> Rc<Self> {
        let store = Rc::new(Self {
            path,
            value: RefCell::new(Value::Object(Map::new())),
            last_text: RefCell::new(None),
            logs,
        });
        store.load_initial();
        store
    }

    /// Config file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Current config snapshot.
    pub fn get(&self) -> Value {
        self.value.borrow().clone()
    }

    /// Scan the file and return whether a new valid document was loaded. Invalid or
    /// unreadable snapshots are logged once per distinct file text and keep the last good
    /// value; an unchanged file does no work beyond reading its text.
    pub fn scan(&self) -> ConfigChange {
        let (attempted, text) = match fs::read_to_string(&self.path) {
            Ok(text) => (Some(text.clone()), Ok(text)),
            Err(error) => (None, Err(error)),
        };
        if *self.last_text.borrow() == attempted {
            return ConfigChange::Unchanged;
        }
        *self.last_text.borrow_mut() = attempted;
        match text {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(value) => {
                    *self.value.borrow_mut() = value.clone();
                    ConfigChange::Valid(value)
                }
                Err(error) => {
                    self.log(format!(
                        "hippocompass-host: invalid config at {}: {error}",
                        self.path.display()
                    ));
                    ConfigChange::Invalid
                }
            },
            Err(error) => {
                self.log(format!(
                    "hippocompass-host: config unreadable at {}: {error}; keeping previous config",
                    self.path.display()
                ));
                ConfigChange::Invalid
            }
        }
    }

    fn load_initial(&self) {
        match fs::read_to_string(&self.path) {
            Ok(text) => {
                *self.last_text.borrow_mut() = Some(text.clone());
                match serde_json::from_str::<Value>(&text) {
                    Ok(value) => *self.value.borrow_mut() = value,
                    Err(error) => self.log(format!(
                        "hippocompass-host: invalid config at {}: {error}; using empty config",
                        self.path.display()
                    )),
                }
            }
            Err(error) => self.log(format!(
                "hippocompass-host: config missing or unreadable at {}: {error}; using empty config",
                self.path.display()
            )),
        }
    }

    fn log(&self, message: String) {
        self.logs.borrow_mut().push(message);
    }
}
