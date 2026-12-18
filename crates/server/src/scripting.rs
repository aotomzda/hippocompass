//! Embedded Psychoscript runtime for the server.
//!
//! The Rust `psychoscript` crate provides the confined VM used for card
//! templates, user automation scripts, scheduling/study rules, and hooks.
//! For now this module only carries a smoke evaluation so the dependency is
//! exercised; host bindings and the script store arrive with the core loop.

/// Evaluate a tiny program to verify the embedded VM is compiled in.
pub fn eval_smoke() -> Result<serde_json::Value, String> {
    let runtime = psychoscript::Runtime::make();
    let outcome = runtime.execute("return 21 * 2;");
    outcome.json().map_err(|err| format!("{err:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn psychoscript_runtime_runs_embedded() {
        assert_eq!(eval_smoke().unwrap(), serde_json::json!(42));
    }
}
