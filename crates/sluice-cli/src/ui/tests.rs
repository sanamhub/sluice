use std::net::SocketAddr;

use super::*;

#[test]
fn the_accept_loop_serves_only_a_loopback_peer() {
    assert!(allowed_peer("127.0.0.1:1".parse::<SocketAddr>().unwrap()));
    assert!(!allowed_peer(
        "192.168.0.9:1".parse::<SocketAddr>().unwrap()
    ));
    assert!(!allowed_peer(
        "[2001:db8::2]:1".parse::<SocketAddr>().unwrap()
    ));
}

#[test]
fn a_key_is_32_random_bytes_as_64_lower_case_hex_and_no_two_are_alike() {
    let (first, second) = (make_key().unwrap(), make_key().unwrap());
    for key in [&first, &second] {
        assert_eq!(key.len(), 64);
        assert!(
            key.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }
    assert_ne!(first, second);
}

#[test]
fn no_answer_carries_a_cors_header_and_every_answer_carries_the_four_it_must() {
    for response in [
        respond(200, "text/html", full("x")),
        error(403, "refused"),
        error(405, "preflight"),
    ] {
        let names: Vec<String> = response
            .headers()
            .keys()
            .map(|k| k.as_str().to_string())
            .collect();
        assert!(
            !names.iter().any(|n| n.starts_with("access-control")),
            "{names:?}"
        );
        for (name, value) in assets::HEADERS {
            assert_eq!(response.headers()[name], value, "{name}");
        }
    }
}

#[test]
fn the_policy_is_exactly_the_one_the_decision_states() {
    assert_eq!(
        assets::CONTENT_SECURITY_POLICY,
        "default-src 'self'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'; \
         base-uri 'none'; form-action 'none'"
    );
}

#[test]
fn the_page_is_embedded_loads_nothing_from_elsewhere_and_has_no_mock() {
    for path in ["/", "/app.css", "/app.js", "/favicon.svg"] {
        assert!(assets::find(path).is_some(), "{path}");
    }
    assert!(assets::find("/mock.js").is_none());
    let (_, html) = assets::find("/").unwrap();
    assert!(!html.contains("mock.js"));
    // The script names XML namespaces, and Svelte's error messages name the page that explains
    // them. Neither is loaded, and the policy would refuse it; anything else would be a request.
    for (_, _, text) in assets::ASSETS {
        for scheme in ["http://", "https://"] {
            for (at, _) in text.match_indices(scheme) {
                let rest = &text[at + scheme.len()..];
                assert!(
                    rest.starts_with("www.w3.org/") || rest.starts_with("svelte.dev/e/"),
                    "an outside address: {}",
                    &text[at..(at + 60).min(text.len())]
                );
            }
        }
    }
    let (_, html) = assets::find("/").unwrap();
    assert!(html.contains(r#"src="/app.js""#));
    assert!(html.contains(r#"href="/app.css""#));
}

/// The parts of ADR 0036 point 7 that the page's own text shows: one first-level heading among the
/// parts that are shown together, a landmark for the folder path, a status region, a name for every
/// control that has no text, progress with a role and a value, and no motion for a user who asks
/// for less.
#[test]
fn the_page_carries_what_a_keyboard_and_a_screen_reader_need() {
    let (_, html) = assets::find("/").unwrap();
    let (_, script) = assets::find("/app.js").unwrap();
    let (_, style) = assets::find("/app.css").unwrap();
    assert!(html.contains(r#"<html lang="en">"#));
    // The page is drawn by the script, so its markup is read from the script's templates.
    for needed in [
        "<main",
        r#"<h1 class="brand"#,
        r#"aria-label="Folder path""#,
        r#"role="status""#,
        r#"aria-live="polite""#,
        r#"role="alert""#,
        r#"for="ticket""#,
        r#"for="into""#,
        r#"aria-label="Switch between light and dark""#,
        r#"aria-label="QR code of the link""#,
        "<progress",
        "Open ",
        "Stop ",
    ] {
        // The build drops quotes an attribute does not need, so both sides are compared without.
        let needed = needed.replace('"', "");
        assert!(script.replace('"', "").contains(&needed), "{needed}");
    }
    // And the spaces a rule does not need.
    let style = style.replace(' ', "");
    assert!(style.contains(":focus-visible"));
    assert!(style.contains("prefers-reduced-motion:reduce"));
    assert!(style.contains("::placeholder{color:var(--mist)"));
}
