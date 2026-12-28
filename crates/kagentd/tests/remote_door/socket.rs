//! The sockets of a phone.

use futures::StreamExt;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use super::*;

#[tokio::test]
async fn a_socket_belongs_to_its_device_and_closes_with_the_key() {
    let d = start_with_remote().await;
    let key = d.issue().await;
    let bearer = format!("Bearer {key}");
    let ticket = |device: &'static str, socket: &'static str| {
        let (d, bearer) = (&d, &bearer);
        async move {
            let out = d.send(Method::POST, "/api/socket-ticket", &[("authorization", bearer), ("x-kagent-device", device)], json!({"socket": socket})).await.1;
            out["ticket"].as_str().unwrap().to_string()
        }
    };
    let open = |path: String, device: Option<&'static str>| {
        let mut req = format!("ws://127.0.0.1:{}{path}", d.port).into_client_request().unwrap();
        if let Some(device) = device {
            req.headers_mut().insert("authorization", bearer.parse().unwrap());
            req.headers_mut().insert("x-kagent-device", device.parse().unwrap());
        }
        async move {
            match tokio_tungstenite::connect_async(req).await {
                Ok((ws, _)) => Ok(ws),
                Err(tokio_tungstenite::tungstenite::Error::Http(res)) => Err(res.status().as_u16()),
                Err(e) => panic!("{e}"),
            }
        }
    };
    let events = |t: &str| format!("/ws?ticket={t}");
    assert_eq!(open(events(&ticket(PHONE, "events").await), Some(OTHER)).await.err(), Some(401), "another device's ticket");
    assert_eq!(open(events(&ticket(PHONE, "events").await), None).await.err(), Some(401), "a phone's ticket at the machine");
    let own = d.window(Method::POST, "/api/socket-ticket", json!({"socket": "events"})).await.1["ticket"].as_str().unwrap().to_string();
    assert_eq!(open(events(&own), Some(PHONE)).await.err(), Some(401), "the window's ticket through the Gateway");
    let live = |t: &str| format!("/live?ticket={t}");
    assert_eq!(open(live(&ticket(PHONE, "live").await), Some(OTHER)).await.err(), Some(401), "another device's ticket for voice");
    assert_eq!(open(live(&ticket(PHONE, "live").await), None).await.err(), Some(401), "a phone's ticket for voice at the machine");
    assert!(open(live(&ticket(PHONE, "live").await), Some(PHONE)).await.is_ok(), "voice opens; the broker takes no spoken yes where a Step-up is needed");

    let mut phone = open(events(&ticket(PHONE, "events").await), Some(PHONE)).await.expect("its own ticket opens it");
    let own = d.window(Method::POST, "/api/socket-ticket", json!({"socket": "events"})).await.1["ticket"].as_str().unwrap().to_string();
    let mut window = open(events(&own), None).await.expect("the window's socket");
    assert_eq!(d.window(Method::DELETE, "/api/remote/key", json!({})).await.0, 200);
    let closed = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match phone.next().await {
                Some(Ok(Message::Close(Some(frame)))) => return u16::from(frame.code),
                Some(Ok(_)) => {}
                other => panic!("closed without a code: {other:?}"),
            }
        }
    });
    assert_eq!(closed.await.expect("the phone's socket closes"), 4003);
    let heard = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(Ok(m)) = window.next().await {
            if m.to_text().is_ok_and(|t| t.contains("remoteChanged")) {
                return true;
            }
        }
        false
    });
    assert!(heard.await.expect("the window hears of the change"), "the window's own socket stays open");
}
