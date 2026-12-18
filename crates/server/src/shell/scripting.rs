//! Embedded Psychoscript runtime shell. This executes the confined VM; the
//! smoke check keeps the dependency exercised for future card templates.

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
