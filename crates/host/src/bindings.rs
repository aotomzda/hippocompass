//! Config-reserved click bindings under `input.bindings`.
//!
//! The host reserves only the top-level `input.bindings` namespace; all other config keys
//! remain opaque and the full raw configuration still reaches scripts through `@app/config`
//! and `config-changed`. The schema recognizes only mouse-button `click` bindings:
//!
//! ```json
//! {
//!   "input": {
//!     "bindings": {
//!       "primary": { "click": "select" },
//!       "secondary": { "click": "none" },
//!       "middle": { "click": "none" }
//!     }
//!   }
//! }
//! ```
//!
//! Bindable buttons are `primary`, `secondary`, and `middle`. Under `click` the only accepted
//! operations are `select` and `none`; `drag` entries and a `draw` operation are not part of
//! this scope and invalidate the section. When `input.bindings` is absent the built-in defaults
//! apply (primary click selects; secondary and middle clicks do nothing). When present, the map
//! replaces defaults in full: omitted buttons or omitted `click` values mean `none`, and an
//! empty map unbinds all clicks. Removing `input.bindings` restores defaults.
//!
//! Invalid binding sections (unknown buttons/operations/keys, wrong JSON types, or invalid
//! operations) are rejected wholesale without changing the last accepted bindings. Rejection
//! logs one bounded diagnostic per distinct invalid config snapshot and never blocks the raw
//! valid config from reaching scripts/content.

use std::collections::HashSet;
use std::fmt;

use serde_json::Value;

use rune::PointerButton;

use crate::config::LogBuffer;
use crate::content::bounded_element_diagnostic;

/// Top-level config key containing the reserved input namespace.
pub const INPUT_CONFIG_KEY: &str = "input";
/// Input-namespace key holding click bindings.
pub const BINDINGS_CONFIG_KEY: &str = "bindings";
/// Binding-entry gesture key recognized by this scope.
pub const CLICK_CONFIG_KEY: &str = "click";
/// Operation name that runs host click selection.
pub const SELECT_OPERATION: &str = "select";
/// Operation name that leaves click unbound.
pub const NONE_OPERATION: &str = "none";
/// Maximum distinct invalid config snapshots that emit a binding diagnostic (bounds memory).
pub const MAX_LOGGED_INVALID_BINDINGS: usize = 64;

/// Mouse buttons addressable by `input.bindings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BindingButton {
    Primary,
    Secondary,
    Middle,
}

impl BindingButton {
    /// All bindable buttons in schema order.
    pub const ALL: [Self; 3] = [Self::Primary, Self::Secondary, Self::Middle];

    /// Config key for this button.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Middle => "middle",
        }
    }

    /// Parse a config button name.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "primary" => Some(Self::Primary),
            "secondary" => Some(Self::Secondary),
            "middle" => Some(Self::Middle),
            _ => None,
        }
    }

    /// Map a Rune pointer button to a bindable button; non-mouse-button extras are not bindable.
    pub fn from_pointer(button: PointerButton) -> Option<Self> {
        match button {
            PointerButton::Primary => Some(Self::Primary),
            PointerButton::Secondary => Some(Self::Secondary),
            PointerButton::Middle => Some(Self::Middle),
            _ => None,
        }
    }
}

impl fmt::Display for BindingButton {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Accepted `click` operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickAction {
    Select,
    None,
}

impl ClickAction {
    /// Parse a config operation name.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            SELECT_OPERATION => Some(Self::Select),
            NONE_OPERATION => Some(Self::None),
            _ => None,
        }
    }

    /// Config name for this operation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Select => SELECT_OPERATION,
            Self::None => NONE_OPERATION,
        }
    }
}

/// Resolved click bindings for the three bindable mouse buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClickBindings {
    primary: ClickAction,
    secondary: ClickAction,
    middle: ClickAction,
}

impl Default for ClickBindings {
    fn default() -> Self {
        Self {
            primary: ClickAction::Select,
            secondary: ClickAction::None,
            middle: ClickAction::None,
        }
    }
}

impl ClickBindings {
    /// Bindings with every button's click unbound (`none`).
    pub const fn all_none() -> Self {
        Self {
            primary: ClickAction::None,
            secondary: ClickAction::None,
            middle: ClickAction::None,
        }
    }

    /// Operation bound to `button`'s click.
    pub const fn action(self, button: BindingButton) -> ClickAction {
        match button {
            BindingButton::Primary => self.primary,
            BindingButton::Secondary => self.secondary,
            BindingButton::Middle => self.middle,
        }
    }

    /// Operation bound to a Rune pointer button's click, or `None` for non-bindable buttons.
    pub fn action_for_pointer(self, button: PointerButton) -> Option<ClickAction> {
        BindingButton::from_pointer(button).map(|button| self.action(button))
    }

    /// Whether a click with `button` selects.
    pub fn selects_on_click(self, button: PointerButton) -> bool {
        self.action_for_pointer(button) == Some(ClickAction::Select)
    }

    fn set(&mut self, button: BindingButton, action: ClickAction) {
        match button {
            BindingButton::Primary => self.primary = action,
            BindingButton::Secondary => self.secondary = action,
            BindingButton::Middle => self.middle = action,
        }
    }
}

/// Parse the reserved `input.bindings` section from a valid config snapshot.
///
/// Absent `input.bindings` returns the built-in defaults; a present section replaces defaults
/// in full. Any unknown key/button/operation or wrong JSON type rejects the whole section.
pub fn parse_click_bindings(config: &Value) -> Result<ClickBindings, String> {
    let Some(input) = config.get(INPUT_CONFIG_KEY) else {
        return Ok(ClickBindings::default());
    };
    let Some(input) = input.as_object() else {
        return Err("input must be an object".to_owned());
    };
    let Some(bindings) = input.get(BINDINGS_CONFIG_KEY) else {
        return Ok(ClickBindings::default());
    };
    interpret_bindings(bindings)
}

fn interpret_bindings(bindings: &Value) -> Result<ClickBindings, String> {
    let Some(map) = bindings.as_object() else {
        return Err("input.bindings must be an object".to_owned());
    };
    let mut parsed = ClickBindings::all_none();
    for (key, entry) in map {
        let button = BindingButton::parse(key)
            .ok_or_else(|| format!("unknown button `{key}` in input.bindings"))?;
        let Some(entry) = entry.as_object() else {
            return Err(format!(
                "input.bindings.{button} must be an object with a `click` operation"
            ));
        };
        for (field, value) in entry {
            if field != CLICK_CONFIG_KEY {
                return Err(format!(
                    "unsupported binding key `{field}` in input.bindings.{button}"
                ));
            }
            let Some(operation) = value.as_str() else {
                return Err(format!(
                    "input.bindings.{button}.click must be a string operation"
                ));
            };
            let action = ClickAction::parse(operation)
                .ok_or_else(|| format!("unknown click operation `{operation}`"))?;
            parsed.set(button, action);
        }
    }
    Ok(parsed)
}

/// Live click-binding state: last accepted bindings plus bounded invalid-snapshot diagnostics.
#[derive(Debug)]
pub struct ClickBindingsState {
    current: ClickBindings,
    logged_invalid: HashSet<String>,
}

impl Default for ClickBindingsState {
    fn default() -> Self {
        Self::new()
    }
}

impl ClickBindingsState {
    /// Start with built-in defaults and no recorded invalid snapshots.
    pub fn new() -> Self {
        Self {
            current: ClickBindings::default(),
            logged_invalid: HashSet::new(),
        }
    }

    /// Last accepted click bindings (built-in defaults until an accepted config arrives).
    pub fn current(&self) -> ClickBindings {
        self.current
    }

    /// Apply a valid config snapshot. Valid bindings replace `current` and return whether the
    /// accepted bindings changed. An invalid binding section is rejected wholesale, keeps the
    /// last accepted bindings, and logs one bounded diagnostic per distinct invalid snapshot.
    pub fn apply_config(&mut self, config: &Value, logs: &LogBuffer) -> bool {
        match parse_click_bindings(config) {
            Ok(next) => {
                let changed = next != self.current;
                self.current = next;
                changed
            }
            Err(error) => {
                let snapshot = serde_json::to_string(config).unwrap_or_default();
                let accept_diagnostic = self.logged_invalid.len() < MAX_LOGGED_INVALID_BINDINGS
                    && self.logged_invalid.insert(snapshot);
                if accept_diagnostic {
                    logs.borrow_mut().push(bounded_element_diagnostic(&format!(
                        "invalid input.bindings: {error}; keeping previous click bindings"
                    )));
                }
                false
            }
        }
    }
}
