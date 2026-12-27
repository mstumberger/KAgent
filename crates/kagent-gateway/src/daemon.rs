//! The real control connection (remote.md section 6.3): a WebSocket to the daemon on loopback, opened with the Gateway key. It stands from
//! the first device list on; an error, a message that is none of the table or 10 s of silence end it.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::header::{AUTHORIZATION, CONTENT_TYPE, HOST};
use hyper::{Request, StatusCode};
use hyper_util::rt::TokioIo;
use kagent_core::remote::pair::SOURCE_HEADER;
use kagent_core::remote::wire::{DeviceList, Hello, ToDaemon, ToGateway, MOST, PING, SILENCE};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{interval, sleep_until, timeout, Instant};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{client_async_with_config, WebSocketStream};

use crate::control::{Control, ControlError, GatewayKey, Link};

/// The daemon has this long for each step of the beginning.
const STEP: Duration = Duration::from_secs(10);

/// The most bytes of an answer to a pairing.
const MOST_ANSWER: usize = 16 * 1024;

/// The daemon on this machine.
pub struct Daemon {
    pub port: u16,
}

type Socket = WebSocketStream<TcpStream>;

impl Daemon {
    async fn open(&self, key: &GatewayKey) -> Result<Socket, ControlError> {
        let gone = |_| ControlError::Unreachable;
        let mut request = format!("ws://127.0.0.1:{}/api/gateway/control", self.port).into_client_request().map_err(|_| ControlError::Unreachable)?;
        let bearer = format!("Bearer {}", key.expose()).parse().map_err(|_| ControlError::KeyRefused)?;
        request.headers_mut().insert(AUTHORIZATION, bearer);
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).await.map_err(gone)?;
        tcp.set_nodelay(true).map_err(gone)?;
        let config = WebSocketConfig::default().max_message_size(Some(MOST)).max_frame_size(Some(MOST));
        match client_async_with_config(request, tcp, Some(config)).await {
            Ok((socket, _)) => Ok(socket),
            // 401 is said of the key alone. Any other answer (403 `remote_off`: the settings are changing) is asked again.
            Err(Error::Http(answer)) if answer.status() == StatusCode::UNAUTHORIZED => Err(ControlError::KeyRefused),
            Err(_) => Err(ControlError::Unreachable),
        }
    }

    /// One request on a connection of its own. `None`: no whole answer came.
    async fn post(&self, key: &GatewayKey, body: Bytes, source: IpAddr) -> Option<(StatusCode, Bytes)> {
        let request = Request::post("/api/gateway/pair")
            .header(HOST, format!("127.0.0.1:{}", self.port))
            .header(AUTHORIZATION, format!("Bearer {}", key.expose()))
            .header(CONTENT_TYPE, "application/json")
            .header(SOURCE_HEADER, source.to_string())
            .body(Full::new(body))
            .ok()?;
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).await.ok()?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tcp)).await.ok()?;
        // Ends with this call, whatever comes.
        let mut running = JoinSet::new();
        running.spawn(connection);
        let answer = sender.send_request(request).await.ok()?;
        let status = answer.status();
        Some((status, Limited::new(answer.into_body(), MOST_ANSWER).collect().await.ok()?.to_bytes()))
    }
}

/// The next message of the daemon; `None`: the connection is over. Pings and pongs are skipped.
async fn next(socket: &mut Socket) -> Option<ToGateway> {
    loop {
        match socket.next().await?.ok()? {
            Message::Text(text) => return serde_json::from_str(&text).ok(),
            Message::Ping(_) | Message::Pong(_) => {}
            _ => return None,
        }
    }
}

async fn send(socket: &mut Socket, message: &ToDaemon) -> Option<()> {
    let text = serde_json::to_string(message).ok()?;
    timeout(STEP, socket.send(Message::text(text))).await.ok()?.ok()
}

#[async_trait]
impl Control for Daemon {
    async fn connect(&self, key: &GatewayKey, hello: &Hello) -> Result<Link, ControlError> {
        let mut socket = timeout(STEP, self.open(key)).await.map_err(|_| ControlError::Unreachable)??;
        send(&mut socket, &ToDaemon::Hello(hello.clone())).await.ok_or(ControlError::Unreachable)?;
        // Nothing stands before the list is there. A daemon that does not take the hello closes instead.
        let Ok(Some(ToGateway::Devices(list))) = timeout(STEP, next(&mut socket)).await else { return Err(ControlError::Unreachable) };
        let (list_tx, devices) = watch::channel(list);
        let (order, orders) = mpsc::unbounded_channel();
        let (say, said) = mpsc::unbounded_channel();
        let (stands, lost) = oneshot::channel();
        tokio::spawn(async move {
            carry(socket, list_tx, order, said).await;
            drop(stands);
        });
        Ok(Link { devices, orders, say, lost })
    }

    async fn pair(&self, key: &GatewayKey, body: Bytes, source: IpAddr) -> Result<(StatusCode, Bytes), ControlError> {
        timeout(STEP, self.post(key, body, source)).await.ok().flatten().ok_or(ControlError::Unreachable)
    }
}

/// Carry messages both ways for as long as the connection stands and the Gateway holds its `Link`.
async fn carry(mut socket: Socket, devices: watch::Sender<DeviceList>, orders: mpsc::UnboundedSender<ToGateway>, mut said: mpsc::UnboundedReceiver<ToDaemon>) {
    let mut ping = interval(PING);
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            message = said.recv() => {
                let Some(message) = message else { break };
                if send(&mut socket, &message).await.is_none() {
                    return;
                }
            }
            _ = ping.tick() => {
                if !matches!(timeout(STEP, socket.send(Message::Ping(Default::default()))).await, Ok(Ok(()))) {
                    return;
                }
            }
            _ = sleep_until(heard + SILENCE) => return,
            frame = socket.next() => {
                heard = Instant::now();
                match frame {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
                        Ok(ToGateway::Devices(list)) => drop(devices.send_replace(list)),
                        Ok(order) => drop(orders.send(order)),
                        Err(_) => return,
                    },
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    _ => return,
                }
            }
        }
    }
    // The Gateway let go: say goodbye, the connection ends either way.
    let _ = timeout(Duration::from_secs(1), socket.close(None)).await;
}
