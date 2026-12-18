use serde_json::{Value, json};

use super::{Activity, ipc};

const APPLICATION_ID: &str = "1536569303653154996";
const MAX_PAYLOAD: usize = 65_528;
const DEADLINE_TICKS: u8 = 4;

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Status {
    Waiting,
    Connecting,
    Connected,
    Publishing,
    ClientError,
}

#[derive(Default)]
pub(super) struct Presence {
    connection: Option<Connection>,
    backoff: u8,
    wait: u8,
    failed: bool,
}

struct Connection<T = ipc::Desktop> {
    channel: T,
    buffer: Vec<u8>,
    ready: bool,
    last: Option<Activity>,
    pending: Option<Pending>,
    nonce: u64,
    waiting_ticks: u8,
}

struct Pending {
    nonce: String,
    activity: Option<Activity>,
}

impl Presence {
    pub(super) fn status(&self) -> Status {
        match &self.connection {
            None if self.failed => Status::ClientError,
            None => Status::Waiting,
            Some(connection) if !connection.ready => Status::Connecting,
            Some(connection) if connection.last.is_some() => Status::Publishing,
            Some(_) => Status::Connected,
        }
    }

    pub(super) fn tick(&mut self, activity: Option<&Activity>) {
        if let Some(mut connection) = self.connection.take() {
            if connection.tick(activity).is_ok() {
                if connection.ready {
                    self.backoff = 0;
                }
                self.connection = Some(connection);
                return;
            }
            self.failed = true;
            self.delay();
            return;
        }
        if activity.is_none() {
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        match Connection::connect() {
            Ok(connection) => {
                self.connection = Some(connection);
                self.failed = false;
            }
            Err(error) => {
                self.failed = !matches!(error, ipc::Error::Unavailable | ipc::Error::TimedOut);
                self.delay();
            }
        }
    }

    fn delay(&mut self) {
        self.wait = 1 << self.backoff;
        self.backoff = (self.backoff + 1).min(4);
    }

    pub(super) fn clear_and_close(&mut self) -> bool {
        let Some(mut connection) = self.connection.take() else {
            return true;
        };
        if connection.ready && (connection.last.is_some() || connection.pending.is_some()) {
            connection
                .set_activity(None)
                .and_then(|()| {
                    for _ in 0..2 {
                        connection.read()?;
                        if connection.pending.is_none() {
                            return Ok(());
                        }
                    }
                    Err(ipc::Error::TimedOut)
                })
                .is_ok()
        } else {
            true
        }
    }
}

impl Connection {
    fn connect() -> Result<Self, ipc::Error> {
        let channel = ipc::Desktop::connect()?;
        let connection = Self {
            channel,
            buffer: Vec::new(),
            ready: false,
            last: None,
            pending: None,
            nonce: 0,
            waiting_ticks: 0,
        };
        connection.send_json(0, &json!({"v": 1, "client_id": APPLICATION_ID}))?;
        Ok(connection)
    }

    fn tick(&mut self, activity: Option<&Activity>) -> Result<(), ipc::Error> {
        if self.ready && self.pending.is_none() && self.last.as_ref() != activity {
            return self.set_activity(activity);
        }
        self.read()?;
        if !self.ready || self.pending.is_some() {
            self.waiting_ticks += 1;
            if self.waiting_ticks >= DEADLINE_TICKS {
                return Err(ipc::Error::TimedOut);
            }
        }
        Ok(())
    }

    fn set_activity(&mut self, activity: Option<&Activity>) -> Result<(), ipc::Error> {
        self.nonce = self.nonce.checked_add(1).ok_or(ipc::Error::ResourceLimit)?;
        let nonce = format!("presence-{}", self.nonce);
        self.send_json(
            1,
            &json!({
                "cmd": "SET_ACTIVITY", "nonce": nonce,
                "args": { "pid": std::process::id(), "activity": activity },
            }),
        )?;
        self.pending = Some(Pending {
            nonce,
            activity: activity.cloned(),
        });
        self.waiting_ticks = 0;
        Ok(())
    }

    fn send_json(&self, opcode: u32, payload: &Value) -> Result<(), ipc::Error> {
        let payload = serde_json::to_vec(payload).map_err(|_| ipc::Error::InvalidArgument)?;
        self.channel.write(&frame(opcode, &payload)?)
    }

    fn read(&mut self) -> Result<(), ipc::Error> {
        let mut buffer = [0_u8; 4096];
        match self.channel.read(&mut buffer) {
            Ok(count) => {
                let bytes = &buffer[..count];
                if self.buffer.len() + bytes.len() > MAX_PAYLOAD + 8 + 4096 {
                    return Err(ipc::Error::ResourceLimit);
                }
                self.buffer.extend(bytes);
            }
            Err(ipc::Error::TimedOut) => return Ok(()),
            Err(error) => return Err(error),
        }
        while let Some(DecodedFrame {
            opcode,
            payload,
            consumed,
        }) = next_frame(&self.buffer)?
        {
            match opcode {
                1 => {
                    let response =
                        serde_json::from_slice(payload).map_err(|_| ipc::Error::InvalidArgument)?;
                    self.accept_response(&response)?;
                }
                2 => return Err(ipc::Error::PeerClosed),
                3 => self.channel.write(&frame(4, payload)?)?,
                4 => {}
                _ => return Err(ipc::Error::InvalidArgument),
            }
            self.buffer.drain(..consumed);
        }
        Ok(())
    }
}

impl<T> Connection<T> {
    fn accept_response(&mut self, response: &Value) -> Result<(), ipc::Error> {
        if response["evt"].as_str() == Some("READY") {
            self.ready = true;
            self.waiting_ticks = 0;
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| response["nonce"].as_str() == Some(&pending.nonce))
        {
            if response["evt"].as_str() == Some("ERROR")
                || response["cmd"].as_str() != Some("SET_ACTIVITY")
            {
                return Err(ipc::Error::Unavailable);
            }
            self.last = self.pending.take().and_then(|pending| pending.activity);
            self.waiting_ticks = 0;
        }
        Ok(())
    }
}

fn frame(opcode: u32, payload: &[u8]) -> Result<Vec<u8>, ipc::Error> {
    if payload.len() > MAX_PAYLOAD {
        return Err(ipc::Error::ResourceLimit);
    }
    let mut message = Vec::with_capacity(payload.len() + 8);
    message.extend(opcode.to_le_bytes());
    message.extend((payload.len() as u32).to_le_bytes());
    message.extend(payload);
    Ok(message)
}

struct DecodedFrame<'a> {
    opcode: u32,
    payload: &'a [u8],
    consumed: usize,
}

fn next_frame(bytes: &[u8]) -> Result<Option<DecodedFrame<'_>>, ipc::Error> {
    let Some(header) = bytes.first_chunk::<8>() else {
        return Ok(None);
    };
    let [a, b, c, d, e, f, g, h] = *header;
    let opcode = u32::from_le_bytes([a, b, c, d]);
    let length = u32::from_le_bytes([e, f, g, h]) as usize;
    if length > MAX_PAYLOAD {
        return Err(ipc::Error::ResourceLimit);
    }
    let end = 8 + length;
    Ok(bytes.get(8..end).map(|payload| DecodedFrame {
        opcode,
        payload,
        consumed: end,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_decoder_preserves_partial_and_coalesced_messages() {
        let mut bytes = frame(1, b"one").expect("frame");
        assert!(next_frame(&bytes[..10]).expect("partial").is_none());
        bytes.extend(frame(3, b"two").expect("frame"));
        let DecodedFrame {
            opcode,
            payload,
            consumed,
        } = next_frame(&bytes).expect("valid").expect("complete");
        assert_eq!((opcode, payload), (1, b"one".as_slice()));
        assert_eq!(
            next_frame(&bytes[consumed..])
                .expect("valid")
                .expect("complete")
                .payload,
            b"two"
        );
        let invalid = [1, 0, 0, 0, 255, 255, 255, 255];
        assert!(matches!(
            next_frame(&invalid),
            Err(ipc::Error::ResourceLimit)
        ));
    }

    #[test]
    fn presence_and_clear_require_an_acknowledgement_for_the_exact_request() {
        let mut connection = Connection {
            channel: (),
            buffer: Vec::new(),
            ready: false,
            last: None,
            pending: None,
            nonce: 1,
            waiting_ticks: 0,
        };
        connection
            .accept_response(&json!({"cmd":"DISPATCH","evt":"READY"}))
            .expect("ready");
        let activity = Activity {
            kind: 0,
            details: "Editing in Unity".into(),
            state: None,
        };
        connection.pending = Some(Pending {
            nonce: "presence-1".into(),
            activity: Some(activity.clone()),
        });
        connection
            .accept_response(&json!({"cmd":"SET_ACTIVITY","nonce":"incorrect"}))
            .expect("unrelated response");
        assert!(connection.last.is_none() && connection.pending.is_some());
        connection
            .accept_response(&json!({"cmd":"SET_ACTIVITY","nonce":"presence-1"}))
            .expect("publish acknowledgement");
        assert_eq!(connection.last, Some(activity));
        connection.pending = Some(Pending {
            nonce: "presence-2".into(),
            activity: None,
        });
        assert!(
            connection
                .accept_response(&json!({"cmd":"SET_ACTIVITY","evt":"ERROR","nonce":"presence-2"}))
                .is_err()
        );
        assert!(connection.last.is_some());
        connection
            .accept_response(&json!({"cmd":"SET_ACTIVITY","nonce":"presence-2"}))
            .expect("clear acknowledgement");
        assert!(connection.last.is_none() && connection.pending.is_none());
    }
}
