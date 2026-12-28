//! The address of a request (remote.md section 8.2): which are forwarded, which are answered here, and which are no address at all. The
//! path is judged as it came and also decoded, once, as the daemon does; it is forwarded as it came. The daemon's class of the matched
//! route decides (section 6.4): this is the second wall.

use hyper::http::uri::PathAndQuery;

use crate::answer::Refused;

/// Where a request goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// To the daemon's API.
    Api,
    /// The two WebSockets.
    Events,
    Live,
    /// Answered here.
    Own,
    /// 404: the daemon is not asked.
    Nowhere,
}

/// Never forwarded, with everything under them: they have doors of their own, for others than a phone.
const CLOSED: [&str; 5] = ["/api/agent", "/api/capture", "/api/gateway", "/api/ticket", "/api/calendar/oauth"];

/// A request target that is an address in one reading only.
pub fn judge(target: &str) -> Result<(), Refused> {
    if !target.starts_with('/') {
        return Err(Refused::bad("the address begins with a slash"));
    }
    if !target.bytes().all(|b| matches!(b, 0x21..=0x7e)) || target.contains(['\\', '#']) {
        return Err(Refused::bad("the address holds a character that is none of an address"));
    }
    let path = path_of(target);
    if path.contains("//") {
        return Err(Refused::bad("the address holds an empty part"));
    }
    let plain = decoded(path).ok_or(Refused::bad("the address is wrongly encoded"))?;
    if plain.iter().any(|b| b.is_ascii_control() || *b == b'\\') {
        return Err(Refused::bad("the address holds a character that is none of an address"));
    }
    if plain.split(|b| *b == b'/').any(|part| part == b"." || part == b"..") {
        return Err(Refused::bad("the address goes up or stays"));
    }
    // The library must read the same text.
    match PathAndQuery::try_from(target) {
        Ok(read) if read.as_str() == target => Ok(()),
        _ => Err(Refused::bad("the address holds a character that is none of an address")),
    }
}

fn path_of(target: &str) -> &str {
    target.split('?').next().unwrap_or_default()
}

/// `%41` as `A`, once. `None`: a percent sign without two hex digits.
fn decoded(path: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();
    let hex = |b: Option<u8>| b.and_then(|b| char::from(b).to_digit(16)).map(|d| d as u8);
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => hex(bytes.next())? << 4 | hex(bytes.next())?,
            b => b,
        });
    }
    Some(out)
}

/// Where the path of a judged target goes.
pub fn way(path: &str) -> Way {
    match path {
        "/ws" => return Way::Events,
        "/live" => return Way::Live,
        _ if path.starts_with("/gateway/") => return Way::Own,
        _ => {}
    }
    let Some(plain) = decoded(path).and_then(|p| String::from_utf8(p).ok()) else { return Way::Nowhere };
    let closed = CLOSED.iter().any(|c| plain.strip_prefix(c).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')));
    if path.starts_with("/api/") && !closed {
        Way::Api
    } else {
        Way::Nowhere
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_that_can_be_read_in_two_ways_is_refused() {
        for bad in [
            "",
            "*",
            "api/state",
            "http://127.0.0.1/api/state",
            "HTTP://127.0.0.1/api/state",
            "127.0.0.1:7878",
            "//api/state",
            "/api//state",
            "/api/state//",
            "/api/./state",
            "/api/../x",
            "/api/x/..",
            "/api/%2e%2e/x",
            "/api/%2E./x",
            "/api/x/%2e",
            "/api/a%2f..%2fagent/status",
            "/api/x/..%2Fagent",
            "/api\\agent",
            "/api/%5cagent",
            "/api/%00",
            "/api/%0d%0aX: y",
            "/api/%7f",
            "/api/x y",
            "/api/\u{e9}",
            "/api/%",
            "/api/%4",
            "/api/%zz",
            "/api/%+1",
            "/api/state#x",
            "/api/x?a#b",
        ] {
            assert_eq!(judge(bad).unwrap_err().status, 400, "{bad:?}");
        }
        for good in ["/", "/api/state", "/api/sessions/s_1/messages?limit=5&q=a%0Ab//..", "/api/providers/a%2Fb%3A%3Ac", "/api/memory/%C5%BE", "/api/...", "/api/%252e%252e/x", "/ws?ticket=0a"] {
            assert_eq!(judge(good), Ok(()), "{good}");
        }
    }

    #[test]
    fn only_the_api_and_the_sockets_are_forwarded() {
        for path in ["/api/state", "/api/agents", "/api/agent-tokens", "/api/tickets", "/api/tickets/KA-1", "/api/calendar", "/api/captures", "/api/", "/api/%252e", "/api/sessions/a%2Fb"] {
            assert_eq!(way(path), Way::Api, "{path}");
        }
        assert_eq!((way("/ws"), way("/live"), way("/gateway/health"), way("/gateway/x")), (Way::Events, Way::Live, Way::Own, Way::Own));
        for path in [
            "/",
            "/index.html",
            "/assets/x.js",
            "/api",
            "/API/state",
            "/%61pi/state",
            "/ws/",
            "/live/x",
            "/%77s",
            "/api/agent",
            "/api/agent/",
            "/api/agent/status",
            "/api/%61gent/status",
            "/api/agent%2Fstatus",
            "/api%2Fagent/status",
            "/api/capture",
            "/api/capture/x",
            "/api/gateway/control",
            "/api/gateway/pair",
            "/api/gatewa%79/pair",
            "/api/ticket/redeem",
            "/api/calendar/oauth/callback",
            "/api/calendar%2foauth",
            "/api/%ff",
            "/gateway",
            "/settings",
        ] {
            assert_eq!(way(path), Way::Nowhere, "{path}");
        }
    }
}
