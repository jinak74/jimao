use std::{io, mem};

use jimao_jol_protocol::{WireError, checked_length, decode_payload, encode_payload};
use serde::{Serialize, de::DeserializeOwned};

const HEADER_BYTES: usize = 4;

pub struct Stream {
    reader: Reader,
    writer: Writer,
}

impl Stream {
    pub(crate) fn new(send: quinn::SendStream, recv: quinn::RecvStream) -> Self {
        Self::wrap(SendStream::Native(send), RecvStream::Native(recv))
    }

    pub(crate) fn web(send: wtransport::SendStream, recv: wtransport::RecvStream) -> Self {
        Self::wrap(SendStream::Web(send), RecvStream::Web(recv))
    }

    fn wrap(send: SendStream, recv: RecvStream) -> Self {
        Self {
            reader: Reader {
                stream: recv,
                header: [0; HEADER_BYTES],
                header_read: 0,
                payload: Vec::new(),
                payload_read: 0,
            },
            writer: Writer {
                stream: send,
                poisoned: false,
            },
        }
    }

    pub fn split(self) -> (Reader, Writer) {
        (self.reader, self.writer)
    }

    pub async fn receive<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        self.reader.receive().await
    }

    pub async fn send<T: Serialize>(&mut self, message: &T) -> io::Result<()> {
        self.writer.send(message).await
    }
}

pub struct Reader {
    stream: RecvStream,
    header: [u8; HEADER_BYTES],
    header_read: usize,
    payload: Vec<u8>,
    payload_read: usize,
}

impl Reader {
    pub async fn receive<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let Some(payload) = self.receive_bytes().await? else {
            return Ok(None);
        };
        decode_payload(&payload).map(Some).map_err(io::Error::other)
    }

    async fn receive_bytes(&mut self) -> io::Result<Option<Vec<u8>>> {
        while self.header_read < HEADER_BYTES {
            let received = self
                .stream
                .quic()
                .read(&mut self.header[self.header_read..])
                .await
                .map_err(io::Error::other)?;
            match received {
                Some(count) => self.header_read += count,
                None if self.header_read == 0 => return Ok(None),
                None => return Err(truncated_message()),
            }
        }
        if self.payload.is_empty() {
            let length = checked_length(self.header)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            self.payload.resize(length, 0);
        }
        while self.payload_read < self.payload.len() {
            let received = self
                .stream
                .quic()
                .read(&mut self.payload[self.payload_read..])
                .await
                .map_err(io::Error::other)?;
            self.payload_read += received.ok_or_else(truncated_message)?;
        }
        self.header_read = 0;
        self.payload_read = 0;
        Ok(Some(mem::take(&mut self.payload)))
    }
}

fn truncated_message() -> io::Error {
    io::Error::new(io::ErrorKind::UnexpectedEof, "truncated JOL message")
}

pub(crate) struct EncodedMessage {
    header: [u8; HEADER_BYTES],
    payload: Vec<u8>,
}

impl EncodedMessage {
    pub(crate) fn new<T: Serialize>(message: &T) -> Result<Self, WireError> {
        let payload = encode_payload(message)?;
        let length = u32::try_from(payload.len()).expect("JOL payload length is bounded");
        Ok(Self {
            header: length.to_be_bytes(),
            payload,
        })
    }

    #[cfg(test)]
    pub(crate) fn decode<T: DeserializeOwned>(&self) -> Result<T, WireError> {
        decode_payload(&self.payload)
    }
}

pub struct Writer {
    stream: SendStream,
    poisoned: bool,
}

impl Writer {
    pub async fn send<T: Serialize>(&mut self, message: &T) -> io::Result<()> {
        self.check_open()?;
        let message = EncodedMessage::new(message).map_err(io::Error::other)?;
        self.send_encoded(&message).await
    }

    pub(crate) async fn send_encoded(&mut self, message: &EncodedMessage) -> io::Result<()> {
        self.check_open()?;
        // 전송이 취소되면 스트림에 남은 메시지 조각 뒤에 새 메시지를 보내지 않는다.
        self.poisoned = true;
        self.stream
            .quic()
            .write_all(&message.header)
            .await
            .map_err(io::Error::other)?;
        self.stream
            .quic()
            .write_all(&message.payload)
            .await
            .map_err(io::Error::other)?;
        self.poisoned = false;
        Ok(())
    }

    fn check_open(&self) -> io::Result<()> {
        if self.poisoned {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "previous JOL write did not complete",
            ));
        }
        Ok(())
    }

    pub async fn finish(&mut self) -> io::Result<()> {
        self.check_open()?;
        self.stream.quic().finish().map_err(io::Error::other)?;
        let stopped = self
            .stream
            .quic()
            .stopped()
            .await
            .map_err(io::Error::other)?;
        if stopped.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "peer stopped the JOL stream",
            ));
        }
        Ok(())
    }
}

enum RecvStream {
    Native(quinn::RecvStream),
    Web(wtransport::RecvStream),
}

impl RecvStream {
    fn quic(&mut self) -> &mut quinn::RecvStream {
        match self {
            Self::Native(stream) => stream,
            Self::Web(stream) => stream.quic_stream_mut(),
        }
    }
}

enum SendStream {
    Native(quinn::SendStream),
    Web(wtransport::SendStream),
}

impl SendStream {
    fn quic(&mut self) -> &mut quinn::SendStream {
        match self {
            Self::Native(stream) => stream,
            Self::Web(stream) => stream.quic_stream_mut(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_frame_carries_payload_length_and_confirmed_inputs() {
        let message = jimao_jol_protocol::GameOut::Frame {
            frame: jimao_jol_protocol::Frame {
                tick: 17,
                departed: vec![1],
                inputs: vec![jimao_jol_protocol::SeatInput {
                    seat: 0,
                    serial: 2,
                    commands: vec!["Destruct".into()],
                }],
            },
        };
        let encoded = EncodedMessage::new(&message).unwrap();
        let payload = br#"{"message":"frame","frame":{"tick":17,"departed":[1],"inputs":[{"seat":0,"serial":2,"commands":["Destruct"]}]}}"#;
        assert_eq!(encoded.payload, payload);
        assert_eq!(checked_length(encoded.header).unwrap(), payload.len());
    }
}
