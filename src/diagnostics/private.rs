//! What a log line must not keep: messages quote the address of the user's Worker and the names of
//! Cloudflare accounts, which contain an e-mail address by default.

/// `message` without the words that hold an e-mail address or a Worker address.
pub(super) fn masked(message: &str) -> String {
    message
        .split_inclusive(char::is_whitespace)
        .map(|word| {
            let text = word.trim_end();
            if text.contains('@') || text.to_ascii_lowercase().contains(".workers.dev") {
                word.replacen(text, "[private]", 1)
            } else {
                word.to_owned()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_do_not_reach_the_log() {
        for (message, logged) in [
            (
                "This computer's Worker (isolmass-share-1a.someone.workers.dev) is not in the accounts (someone@example.com's Account, Work).",
                "This computer's Worker [private] is not in the accounts [private] Account, Work).",
            ),
            (
                "GET https://Isolmass-Share-1A.Someone.Workers.Dev/health\nfailed",
                "GET [private]\nfailed",
            ),
        ] {
            assert_eq!(masked(message), logged);
        }
    }

    #[test]
    fn other_messages_stay_as_they_are() {
        for message in [
            "",
            "  Could not open api.cloudflare.com: HTTP 503  (attempt 2) ",
            "The workers.dev address is not enabled.",
        ] {
            assert_eq!(masked(message), message);
        }
    }
}
