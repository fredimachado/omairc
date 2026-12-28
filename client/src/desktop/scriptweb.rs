//! The web request a script may ask for. It runs in the window's process, on a thread, because
//! the script's own process has no network. The script gets text back and nothing else: no
//! cookies, no other headers, and no address on the local network.

use std::time::Duration;

use crate::scripting::link::WebReply;
use crate::scripting::permission::web_host;

use super::httpfetch::{get_following, FetchRequest, HttpFetch};

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: u64 = 64 * 1024;
const MAX_REDIRECTS: u32 = 3;

/// Gets `url` from `host`. A redirect to any other host is refused.
pub fn script_get(fetch: &dyn HttpFetch, url: &str, host: &str) -> WebReply {
    let allowed = |url: &url::Url| web_host(url.as_str()).as_deref() == Some(host);
    if !url::Url::parse(url).is_ok_and(|url| allowed(&url)) {
        return Err(format!("only https://{host}/ is allowed"));
    }
    let request = FetchRequest::get(url, TIMEOUT, MAX_BODY).header("User-Agent", "Omairc").public_addresses_only();
    let mut body = Vec::new();
    let fetched = get_following(fetch, request, MAX_REDIRECTS, &allowed, &mut |bytes| {
        body.extend_from_slice(bytes);
        true
    });
    let status = fetched.map_err(|error| error.to_string())?.status;
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::httpfetch::FakeFetch;

    #[test]
    fn a_script_reaches_only_the_host_it_named() {
        let web = FakeFetch::new();
        web.serve("https://wttr.in/Lisbon", 200, b"sunny");
        web.redirect("https://wttr.in/moved", 302, "/Lisbon");
        web.redirect("https://wttr.in/away", 302, "https://example.com/");
        web.redirect("https://wttr.in/plain", 302, "http://wttr.in/Lisbon");
        web.redirect("https://wttr.in/loop", 302, "/loop");
        web.serve("https://example.com/", 200, b"elsewhere");
        web.serve("https://wttr.in/big", 200, &vec![b'x'; MAX_BODY as usize + 1]);
        let get = |url: &str| script_get(&web, url, "wttr.in");
        assert_eq!(get("https://wttr.in/Lisbon"), Ok((200, "sunny".to_owned())));
        assert_eq!(get("https://wttr.in/moved"), Ok((200, "sunny".to_owned())));
        for refused in [
            "https://wttr.in/away",
            "https://wttr.in/plain",
            "https://wttr.in/loop",
            "https://wttr.in/big",
            "https://example.com/",
            "http://wttr.in/Lisbon",
            "https://wttr.in:8443/",
            "https://me:pw@wttr.in/",
            "file:///etc/passwd",
        ] {
            assert!(get(refused).is_err(), "{refused}");
        }
        let asked = web.requests();
        assert!(asked.iter().all(|request| request.public_addresses_only), "{asked:?}");
        assert!(asked.iter().all(|request| request.url.starts_with("https://wttr.in/")), "{asked:?}");
    }
}
