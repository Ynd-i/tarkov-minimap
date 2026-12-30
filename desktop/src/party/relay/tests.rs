use super::*;
use tokio::io::{duplex, DuplexStream};
use tokio_tungstenite::{
    accept_hdr_async, client_async,
    tungstenite::handshake::server::{Request as ServerRequest, Response},
};

const TOPIC: &str = "tkmm/test";
type Socket = WebSocketStream<DuplexStream>;

#[test]
fn encrypted_transport_only_and_idle_timeout_boundaries() {
    assert!(request("ws://example.invalid").is_none());
    for url in URLS {
        let req = request(url).unwrap();
        assert_eq!(req.uri().scheme_str(), Some("wss"));
        assert_eq!(req.headers()["Sec-WebSocket-Protocol"], "mqtt");
    }
    let one = Duration::from_millis(1);
    assert!(matches!(check(DEAD, PING), Check::Idle));
    assert!(matches!(check(DEAD, PING + one), Check::Ping));
    assert!(matches!(check(DEAD + one, PING + one), Check::Dead));
}

async fn read(socket: &mut Socket) -> Vec<u8> {
    let Message::Binary(bytes) = socket.next().await.unwrap().unwrap() else {
        panic!("MQTT requires a binary WebSocket frame");
    };
    bytes.to_vec()
}

async fn server(stream: DuplexStream) -> Socket {
    accept_hdr_async(stream, |request: &ServerRequest, mut response: Response| {
        assert_eq!(request.headers()["Sec-WebSocket-Protocol"], "mqtt");
        response
            .headers_mut()
            .insert("Sec-WebSocket-Protocol", "mqtt".parse().unwrap());
        Ok(response)
    })
    .await
    .unwrap()
}

async fn handshake(socket: &mut Socket) -> Vec<u8> {
    let connect = read(socket).await;
    assert_eq!(&connect[14..18], b"tkmm");
    assert_eq!(connect.len(), 34);
    socket.send(Message::text("unrelated")).await.unwrap();
    write(socket, vec![0x20, 2]).await.unwrap();
    write(socket, vec![0, 0]).await.unwrap();
    assert_eq!(read(socket).await, mqtt::subscribe(TOPIC));
    write(socket, vec![0x90, 3, 0, 1, 0]).await.unwrap();
    connect
}

#[tokio::test]
async fn mqtt_websocket_split_frames_reconnect_and_flush_on_leave() {
    time::timeout(Duration::from_secs(8), async {
        let (events, mut inbox) = mpsc::channel(16);
        let (writer, outgoing) = watch::channel(None);
        let relay = Relay {
            index: 0,
            topic: TOPIC.to_owned(),
            events,
            outgoing,
        };
        let (brokers, mut pending) = mpsc::unbounded_channel();
        let task = tokio::spawn(relay.connect_loop(move || {
            // Complete the WebSocket handshake entirely in memory. No TCP, DNS, or external broker.
            let (client, broker) = duplex(16_384);
            brokers.send(broker).unwrap();
            async move {
                let (socket, _) = client_async(request("wss://example.invalid/mqtt")?, client)
                    .await
                    .ok()?;
                Some(socket)
            }
        }));
        assert!(matches!(
            inbox.recv().await,
            Some(Event::Link(0, State::Connecting))
        ));
        let mut first = server(pending.recv().await.unwrap()).await;
        let id = handshake(&mut first).await;
        assert!(matches!(
            inbox.recv().await,
            Some(Event::Link(0, State::Open))
        ));
        writer.send(Some(vec![5, 6])).unwrap();
        assert_eq!(read(&mut first).await, mqtt::publish(TOPIC, &[5, 6]));
        let one = mqtt::publish(TOPIC, &[1; 200]);
        let two = mqtt::publish(TOPIC, &[2]);
        write(&mut first, mqtt::publish("other", &[3]))
            .await
            .unwrap();
        write(&mut first, one[..2].to_vec()).await.unwrap();
        write(&mut first, [&one[2..], &two].concat()).await.unwrap();
        assert!(matches!(inbox.recv().await,Some(Event::Payload(bytes)) if bytes == [1;200]));
        assert!(matches!(inbox.recv().await,Some(Event::Payload(bytes)) if bytes == [2]));
        drop(first);
        assert!(matches!(
            inbox.recv().await,
            Some(Event::Link(0, State::Closed))
        ));
        writer.send(Some(vec![7])).unwrap();
        assert!(matches!(
            inbox.recv().await,
            Some(Event::Link(0, State::Connecting))
        ));
        let mut second = server(pending.recv().await.unwrap()).await;
        assert_ne!(handshake(&mut second).await, id);
        assert!(matches!(
            inbox.recv().await,
            Some(Event::Link(0, State::Open))
        ));
        writer.send(Some(vec![8])).unwrap();
        drop(writer);
        assert_eq!(read(&mut second).await, mqtt::publish(TOPIC, &[8]));
        assert_eq!(read(&mut second).await, mqtt::DISCONNECT);
        assert!(matches!(second.next().await, Some(Ok(Message::Close(_)))));
        task.await.unwrap();
    })
    .await
    .expect("in-memory connection did not settle");
}

#[tokio::test]
async fn refusal_corruption_and_incomplete_connect_drop_the_socket() {
    use tokio_tungstenite::tungstenite::protocol::Role;
    time::timeout(Duration::from_secs(2), async {
        for action in ["refuse", "deny", "broken", "stall"] {
            let (events, mut inbox) = mpsc::channel(4);
            let (_writer, outgoing) = watch::channel(None);
            let mut relay = Relay {
                index: 0,
                topic: TOPIC.to_owned(),
                events,
                outgoing,
            };
            let (a, b) = duplex(4096);
            let client = Socket::from_raw_socket(a, Role::Client, None).await;
            let mut broker = Socket::from_raw_socket(b, Role::Server, None).await;
            let script = async {
                read(&mut broker).await;
                match action {
                    "refuse" => write(&mut broker, vec![0x20, 2, 0, 5]).await.unwrap(),
                    "deny" => {
                        write(&mut broker, vec![0x20, 2, 0, 0]).await.unwrap();
                        read(&mut broker).await;
                        write(&mut broker, vec![0x90, 3, 0, 1, 0x80]).await.unwrap();
                    }
                    "broken" => write(&mut broker, vec![0x30, 255, 255, 255, 255])
                        .await
                        .unwrap(),
                    _ => {}
                }
            };
            let mut attempt = 3;
            let deadline = Instant::now()
                + if action == "stall" {
                    Duration::ZERO
                } else {
                    CONNECT
                };
            let (state, ()) = tokio::join!(relay.serve(client, deadline, &mut attempt), script);
            assert!(state.is_none());
            assert_eq!(attempt, 3);
            assert!(inbox.try_recv().is_err());
        }
    })
    .await
    .expect("rejected handshake blocked");
}
