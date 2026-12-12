//! Failures in words for the person using the overlay. [`friendly`] is pure:
//! it maps a raw error (an HTTP status, an io error, a parse issue) to a short
//! title and one hint. The raw text is only shown behind the card's
//! "Details" toggle, and always goes to the log.

/// What the error card says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Friendly {
    pub title: &'static str,
    pub hint: &'static str,
}

const fn f(title: &'static str, hint: &'static str) -> Friendly {
    Friendly { title, hint }
}

/// The friendly title and hint for `raw`.
pub fn friendly(raw: &str) -> Friendly {
    let lower = raw.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
    if has(&["http 401", "http 403"]) {
        return f("Model key rejected", "Check the API key the overlay uses for the model.");
    }
    if has(&["http 429"]) {
        return f("The model is busy", "Too many requests right now. Wait a moment and retry.");
    }
    if has(&["http 5"]) {
        return f("The model server had a problem", "It is usually temporary. Retry in a moment.");
    }
    if has(&["timed out", "timeout"]) {
        return f("The model took too long", "Retry, or ask something shorter.");
    }
    if has(&[
        "connection refused",
        "unreachable",
        "no route to host",
        "failed to lookup",
        "dns",
        "name or service not known",
        "connection reset",
        "host not found",
        "connect",
    ]) {
        return f("Can't reach the model", "Check that the model server is running.");
    }
    let drawing = ["openui lang", "mid-statement", "holds no ui", "not drawable", "mutation(", "query(", " = "];
    if has(&drawing) {
        return f("Couldn't draw that answer", "The answer came back in a shape the overlay can't show. Retry usually works.");
    }
    if has(&["empty reply"]) {
        return f("The model sent nothing back", "Retry usually works.");
    }
    if has(&["capture", "screenshot"]) {
        return f("Couldn't see the screen", "The screen capture failed.");
    }
    f("Something went wrong", "Retry usually works.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreachable_model_says_so_with_a_hint() {
        for raw in [
            "http://127.0.0.1:8080/v1/chat/completions: io: Connection refused (os error 111)",
            "http://x/v1: io: Network is unreachable (os error 101)",
            "https://nope.invalid/v1: host not found",
        ] {
            let e = friendly(raw);
            assert_eq!(e.title, "Can't reach the model", "{raw}");
            assert_eq!(e.hint, "Check that the model server is running.");
        }
    }

    #[test]
    fn auth_failures_are_a_rejected_key() {
        assert_eq!(friendly("https://a/v1: HTTP 401 Unauthorized: {\"error\":1}").title, "Model key rejected");
        assert_eq!(friendly("https://a/v1: HTTP 403 Forbidden: no").title, "Model key rejected");
    }

    #[test]
    fn timeouts_say_the_model_took_too_long() {
        assert_eq!(friendly("https://a/v1: timeout: global").title, "The model took too long");
        assert_eq!(friendly("reading the model stream failed: operation timed out").title, "The model took too long");
    }

    #[test]
    fn everything_else_gets_a_short_generic_title_and_hides_raw_text() {
        let raw = r#"{"error":{"message":"rate limited"}}"#;
        let e = friendly(raw);
        assert_eq!(e.title, "Something went wrong");
        assert!(!e.hint.contains("rate"), "raw text stays behind Details");
        assert_eq!(friendly("the reply is not valid OpenUI Lang: x").title, "Couldn't draw that answer");
        assert_eq!(friendly("HTTP 429 Too Many Requests").title, "The model is busy");
        assert_eq!(friendly("HTTP 502 Bad Gateway").title, "The model server had a problem");
    }
}
