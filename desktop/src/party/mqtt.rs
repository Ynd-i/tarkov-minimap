//! MQTT 3.1.1 clean sessions, a single QoS 0 subscription per relay.
pub(super) const MAX_PACKET: usize = 64 * 1024;
pub(super) const PING: [u8; 2] = [0xc0, 0];
pub(super) const DISCONNECT: [u8; 2] = [0xe0, 0];

fn string(body: &mut Vec<u8>, text: &str) {
    body.extend_from_slice(&(text.len() as u16).to_be_bytes());
    body.extend_from_slice(text.as_bytes());
}

fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(body.len() + 5);
    result.push(first);
    let mut left = body.len();
    while left >= 128 {
        result.push((left as u8 & 0x7f) | 0x80);
        left >>= 7;
    }
    result.push(left as u8);
    result.extend_from_slice(body);
    result
}

pub(super) fn connect(id: &str) -> Vec<u8> {
    let mut body = Vec::new();
    string(&mut body, "MQTT");
    body.extend_from_slice(&[4, 2, 0, 30]);
    string(&mut body, id);
    packet(0x10, &body)
}

pub(super) fn subscribe(topic: &str) -> Vec<u8> {
    let mut body = vec![0, 1]; // subscription packet id
    string(&mut body, topic);
    body.push(0);
    packet(0x82, &body)
}

pub(super) fn publish(topic: &str, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(2 + topic.len() + data.len());
    string(&mut body, topic);
    body.extend_from_slice(data);
    packet(0x30, &body)
}

pub(super) struct Packet {
    pub first: u8,
    pub body: Vec<u8>,
}

impl Packet {
    pub fn payload(&self, topic: &str) -> Option<&[u8]> {
        let n = u16::from_be_bytes(self.body.get(..2)?.try_into().ok()?) as usize;
        if self.body.get(2..2 + n)? != topic.as_bytes() {
            return None;
        }
        let packet_id_bytes = if self.first & 6 == 0 { 0 } else { 2 };
        self.body.get(2 + n + packet_id_bytes..)
    }
}

#[derive(Default)]
pub(super) struct Reader(Vec<u8>);

impl Reader {
    // WebSocket frames can span multiple MQTT packets or end within a length field.
    // None indicates a malformed stream. Discard the connection and this reader.
    pub fn push(&mut self, bytes: &[u8]) -> Option<Vec<Packet>> {
        self.0.extend_from_slice(bytes);
        let mut packets = vec![];
        let mut start = 0;
        'packet: while start + 1 < self.0.len() {
            let mut size = 0;
            let mut body = start + 1;
            for shift in [0, 7, 14, 21] {
                let Some(&next) = self.0.get(body) else {
                    break 'packet;
                };
                size |= ((next & 0x7f) as usize) << shift;
                body += 1;
                if next & 0x80 == 0 {
                    if size > MAX_PACKET {
                        return None;
                    }
                    let Some(content) = self.0.get(body..body + size) else {
                        break 'packet;
                    };
                    packets.push(Packet {
                        first: self.0[start],
                        body: content.to_vec(),
                    });
                    start = body + size;
                    continue 'packet;
                }
            }
            return None;
        }
        self.0.drain(..start);
        Some(packets)
    }
}
