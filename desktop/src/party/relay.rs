//! Each WSS relay owns its socket and retry schedule. No transport can delay a peer
//! update from another relay or block the window thread.
use super::{mqtt, wire};
use futures_util::{SinkExt, StreamExt};
use std::future::Future;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::{mpsc, watch},
    time::{self, Duration, Instant},
};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{
        client::IntoClientRequest, handshake::client::Request, protocol::WebSocketConfig, Message,
    },
    MaybeTlsStream, WebSocketStream,
};

pub(super) const URLS: [&str; 3] = [
    "wss://broker.emqx.io:8084/mqtt",
    "wss://broker.hivemq.com:8884/mqtt",
    "wss://test.mosquitto.org:8081",
];

const CONNECT: Duration = Duration::from_secs(15);
const CHECK: Duration = Duration::from_secs(5);
const PING: Duration = Duration::from_secs(20);
const DEAD: Duration = Duration::from_secs(45);
const RETRY_SECS: [u64; 6] = [1, 2, 4, 8, 15, 30];
const BUSY_BYTES: usize = 16_384;

enum Check {
    Idle,
    Ping,
    Dead,
}

fn check(since_rx: Duration, since_tx: Duration) -> Check {
    if since_rx > DEAD {
        Check::Dead
    } else if since_tx > PING {
        Check::Ping
    } else {
        Check::Idle
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum State {
    Connecting,
    Open,
    Closed,
}

pub(super) enum Event {
    Link(usize, State),
    Payload(Vec<u8>),
}

fn request(url: &str) -> Option<Request> {
    let mut request = url.into_client_request().ok()?;
    if request.uri().scheme_str() != Some("wss") {
        return None;
    }
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", "mqtt".parse().ok()?);
    Some(request)
}

async fn connect(url: &str) -> Option<WebSocketStream<MaybeTlsStream<TcpStream>>> {
    let config = WebSocketConfig::default()
        .read_buffer_size(4096)
        .write_buffer_size(0)
        .max_write_buffer_size(BUSY_BYTES)
        .max_frame_size(Some(4 * mqtt::MAX_PACKET))
        .max_message_size(Some(4 * mqtt::MAX_PACKET));
    // rustls verifies the relay against WebPKI roots. No redirect or plaintext fallback.
    let (ws, _) = connect_async_with_config(request(url)?, Some(config), true)
        .await
        .ok()?;
    Some(ws)
}

async fn write<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
    bytes: Vec<u8>,
) -> Option<()> {
    time::timeout(CHECK, socket.send(Message::binary(bytes)))
        .await
        .ok()?
        .ok()
}

pub(super) struct Relay {
    pub index: usize,
    pub topic: String,
    pub events: mpsc::Sender<Event>,
    pub outgoing: watch::Receiver<Option<Vec<u8>>>,
}

impl Relay {
    pub async fn run(self) {
        let url = URLS[self.index];
        self.connect_loop(|| connect(url)).await;
    }

    async fn report(&self, state: State) -> Option<()> {
        self.events.send(Event::Link(self.index, state)).await.ok()
    }

    async fn connect_loop<S, F>(mut self, dial: impl Fn() -> F)
    where
        S: AsyncRead + AsyncWrite + Unpin,
        F: Future<Output = Option<WebSocketStream<S>>>,
    {
        let mut attempt = 0;
        while self.report(State::Connecting).await.is_some() {
            let deadline = Instant::now() + CONNECT;
            let socket = tokio::select! {
                _ = self.events.closed() => return,
                result = time::timeout_at(deadline, dial()) => result.ok().flatten(),
            };
            if let Some(socket) = socket {
                if self.serve(socket, deadline, &mut attempt).await.is_some() {
                    return;
                }
            }
            if self.report(State::Closed).await.is_none() {
                return;
            }
            let delay = Duration::from_secs(RETRY_SECS[attempt]);
            attempt = (attempt + 1).min(RETRY_SECS.len() - 1);
            tokio::select! {
                _ = self.events.closed() => return,
                _ = time::sleep(delay) => {}
            }
        }
    }

    async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
        &mut self,
        mut socket: WebSocketStream<S>,
        deadline: Instant,
        attempt: &mut usize,
    ) -> Option<()> {
        let client_id = format!("tkmm{}", wire::random_id()?);
        write(&mut socket, mqtt::connect(&client_id)).await?;
        let mut reader = mqtt::Reader::default();
        let mut subscribed = false;
        let mut open = false;
        let mut last_rx = Instant::now();
        let mut last_tx = last_rx;
        let mut checks = time::interval(CHECK);
        checks.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                changed = self.outgoing.changed(), if open => {
                    // A final published goodbye is read before the watch channel closes.
                    if changed.is_err() {
                        write(&mut socket, mqtt::DISCONNECT.to_vec()).await?;
                        let _ = socket.close(None).await;
                        return Some(());
                    }
                    let data = self.outgoing.borrow_and_update().clone()?;
                    write(&mut socket, mqtt::publish(&self.topic, &data)).await?;
                    last_tx = Instant::now();
                }
                _ = self.events.closed(), if !open => return Some(()),
                _ = time::sleep_until(deadline), if !open => return None,
                _ = checks.tick(), if open => {
                    match check(last_rx.elapsed(), last_tx.elapsed()) {
                        Check::Dead => return None,
                        Check::Ping => {
                            write(&mut socket, mqtt::PING.to_vec()).await?;
                            last_tx = Instant::now();
                        }
                        Check::Idle => {}
                    }
                }
                message = socket.next() => {
                    let bytes = match message?.ok()? {
                        Message::Binary(bytes) => bytes,
                        Message::Close(_) => return None,
                        _ => continue,
                    };
                    last_rx = Instant::now();
                    for packet in reader.push(&bytes)? {
                        match packet.first >> 4 {
                            2 => {
                                if subscribed || packet.body.get(1) != Some(&0) {
                                    return None;
                                }
                                write(&mut socket, mqtt::subscribe(&self.topic)).await?;
                                last_tx = Instant::now();
                                subscribed = true;
                            }
                            9 => {
                                if !subscribed || open || !matches!(packet.body.as_slice(), [0, 1, 0..=2]) {
                                    return None;
                                }
                                // Discard any undelivered position from a failed connection.
                                self.outgoing.borrow_and_update();
                                *attempt = 0;
                                open = true;
                                self.report(State::Open).await?;
                            }
                            3 if open => {
                                if let Some(payload) = packet.payload(&self.topic) {
                                    let _ = self.events.send(Event::Payload(payload.to_vec())).await;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
