//! Tickets in links: a `sluice://` link, a share-page URL or pasted text.

/// The website page a shared link opens. The ticket rides in the fragment, which a browser never
/// sends to the server.
pub const SHARE_PAGE: &str = "https://sluicedrop.com/r#";

/// The ticket in a `sluice://` link or a share-page URL: the fragment, or a `ticket` query value.
pub fn ticket_in_url(text: &str) -> Option<String> {
    let url = url::Url::parse(text.trim()).ok()?;
    let ticket = url.fragment().map(str::to_string).or_else(|| {
        url.query_pairs()
            .find(|(key, _)| key == "ticket")
            .map(|(_, value)| value.into_owned())
    })?;
    let ticket = ticket.trim();
    ticket.starts_with("sluice1").then(|| ticket.to_string())
}

/// The ticket in pasted text: the text itself, or the part after `#` of a shared link.
pub fn ticket_in(text: &str) -> &str {
    let trimmed = text.trim();
    match trimmed.find('#') {
        Some(at) => &trimmed[at + 1..],
        None => trimmed,
    }
}

/// Whether pasted text holds a ticket, before the engine checks it properly.
pub fn looks_like_ticket(text: &str) -> bool {
    let ticket = ticket_in(text);
    // `get` and not slicing: pasted text can hold a character that spans byte 7.
    ticket.len() >= 27
        && ticket
            .get(..7)
            .is_some_and(|head| head.eq_ignore_ascii_case("sluice1"))
        && ticket
            .get(7..)
            .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICKET: &str = "sluice1abcdefghijklmnopqrstuvwxyz0123";

    #[test]
    fn a_ticket_comes_from_the_fragment_or_the_query_and_nothing_else_is_one() {
        for url in [
            format!("sluice://receive#{TICKET}"),
            format!("sluice://receive?ticket={TICKET}"),
            format!("{SHARE_PAGE}{TICKET}"),
        ] {
            assert_eq!(ticket_in_url(&url).as_deref(), Some(TICKET), "{url}");
        }
        for url in [
            "sluice://receive",
            "sluice://receive#hello",
            "https://sluicedrop.com/r",
            "not a url",
        ] {
            assert_eq!(ticket_in_url(url), None, "{url}");
        }
    }

    #[test]
    fn pasted_text_is_a_ticket_or_a_link_to_one() {
        assert!(looks_like_ticket(TICKET));
        assert!(looks_like_ticket(&format!("  {SHARE_PAGE}{TICKET}\n")));
        assert!(!looks_like_ticket("sluice1short"));
        assert!(!looks_like_ticket("hello world, this is not a ticket"));
        assert!(!looks_like_ticket(""));
        assert_eq!(ticket_in(&format!("{SHARE_PAGE}{TICKET}")), TICKET);
    }

    #[test]
    fn text_in_any_script_is_refused_without_a_panic() {
        for text in [
            "Привет, это не билет, а просто текст",
            "这不是一张票这不是一张票这不是一张票",
            "🙂🙂🙂🙂🙂🙂🙂🙂🙂🙂🙂🙂🙂🙂🙂🙂",
            "sluicé1abcdefghijklmnopqrstuvwxyz",
            "sluice1абвгдежзийклмнопрстуфхцч",
            "sluice1abcdefghijklmnopqrstuvwxyz🙂",
            "https://sluicedrop.com/r#Привет, это не билет, а текст",
        ] {
            assert!(!looks_like_ticket(text), "{text}");
        }
    }
}
