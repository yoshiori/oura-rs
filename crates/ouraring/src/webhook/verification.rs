/// Answers Oura's verification request to a callback URL.
///
/// When a subscription is created, Oura sends
/// `GET <callback_url>?verification_token=...&challenge=...`. Pass the
/// verification token you chose as `expected_token` and the two query
/// parameters as received. If the tokens match, this returns the JSON body to
/// answer with (`{"challenge":"..."}`, send it with
/// `Content-Type: application/json` and status 200); otherwise `None`, and
/// Oura's documentation answers with HTTP 401.
///
/// An empty `expected_token` never matches. The comparison takes the same
/// time for every token of a given length.
///
/// ```
/// use ouraring::webhook::challenge_response;
///
/// let body = challenge_response("my-secret-token", "my-secret-token", "abc123");
/// assert_eq!(body.as_deref(), Some(r#"{"challenge":"abc123"}"#));
/// assert_eq!(challenge_response("my-secret-token", "guess", "abc123"), None);
/// ```
pub fn challenge_response(
    expected_token: &str,
    verification_token: &str,
    challenge: &str,
) -> Option<String> {
    if expected_token.is_empty()
        || !constant_time_eq(expected_token.as_bytes(), verification_token.as_bytes())
    {
        return None;
    }
    Some(serde_json::json!({ "challenge": challenge }).to_string())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_token_echoes_the_challenge_as_json() {
        let body = challenge_response("secret", "secret", "random \"string\"").unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            parsed,
            serde_json::json!({"challenge": "random \"string\""})
        );
    }

    #[test]
    fn other_tokens_are_rejected() {
        for received in ["", "secreT", "secret ", "secre", "x"] {
            assert_eq!(
                challenge_response("secret", received, "c"),
                None,
                "{received:?}"
            );
        }
        assert_eq!(challenge_response("", "", "c"), None);
    }
}
