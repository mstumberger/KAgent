//! Who is told of a card that waits (secret-request.md section 4): the machine's own window only. The hello frame of `/ws` lists the
//! cards, so the way to that socket is pinned here: a ticket, and a ticket is given to the owner's token alone.

use std::collections::HashMap;
use std::time::Instant;

use axum::http::HeaderMap;
use axum::routing::any;
use axum::Router;

use crate::socket_ticket::{gate_for, Gate, Purpose, SocketTickets};

const OWNER: &str = "the-owners-token-of-this-test-0000";
const SERVER: &str = include_str!("../server.rs");

/// The routes a card is answered and listed by, and the one that gives a ticket, are in the owner's table: the walk of
/// `agent_api/tests_walk.rs` sends an agent token to every route of that table and gets 403.
#[test]
fn the_routes_of_a_card_and_of_a_ticket_are_in_the_owners_table() {
    let code = SERVER.split("#[cfg(test)]").next().unwrap();
    let table = &code[code.find("let api_routes = Router::new()").unwrap()..code.find(".fallback(api_not_found);").unwrap()];
    for route in ["/socket-ticket", "/secret-request/{id}", "/agent-secrets", "/agent-secrets/{name}"] {
        assert!(table.contains(&format!(".route(\"{route}\"")), "{route}");
    }
}

#[tokio::test]
async fn an_agent_token_and_a_capture_key_get_no_ticket_and_no_socket_without_one_tells_of_a_card() {
    let app: Router<()> = Router::new().route("/api/socket-ticket", any(|| async { "a ticket" }));
    let app = crate::server::guard_api(app, std::sync::Arc::new(OWNER.to_string()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api/socket-ticket", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    let agent = format!("at_{}", "ab".repeat(32));
    let capture = format!("kc_{}", "cd".repeat(32));
    for (bearer, status) in [(agent.as_str(), 403), (capture.as_str(), 401), ("", 401), (OWNER, 200)] {
        let res = client.post(&url).header("authorization", format!("Bearer {bearer}")).send().await.unwrap();
        assert_eq!(res.status().as_u16(), status, "{}", &bearer[..bearer.len().min(3)]);
        assert_eq!(res.text().await.unwrap().contains("a ticket"), status == 200);
    }
    // The socket itself: nothing but a ticket opens it, and the old way (a token in the address) is only told to load again, with no
    // first frame. Neither of the two credentials is a ticket.
    let (tickets, now) = (SocketTickets::default(), Instant::now());
    let gate = |query: &[(&str, &str)]| {
        let query: HashMap<String, String> = query.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        gate_for(&tickets, &HeaderMap::new(), &query, &Purpose::Events, None, 7999, now)
    };
    assert_eq!(gate(&[]), Gate::Refused);
    assert_eq!(gate(&[("ticket", &agent)]), Gate::Refused);
    assert_eq!(gate(&[("ticket", &capture)]), Gate::Refused);
    assert_eq!(gate(&[("token", &agent)]), Gate::OldPage);
}
