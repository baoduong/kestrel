use bytes::BytesMut;
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use std::io;
use tokio_util::codec::{Decoder, Encoder, LinesCodec, LinesCodecError};

mod items;
mod session;
pub use items::{Action, Effect, Icon, Item, Items};
pub use session::{Extension, Host, Request, Session, initialize};

const MAX_LINE: usize = 4 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
enum RpcVersion {
    #[serde(rename = "2.0")]
    Two,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

#[derive(Debug)]
pub enum Response {
    Initialized {
        protocol_version: i64,
        commands: Vec<String>,
    },
    Items(Items),
    Effect(Effect),
    Shutdown,
    Error(RpcError),
}

#[derive(Debug)]
pub enum Message {
    Response { id: i64, response: Response },
    Partial { id: i64, items: Items },
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(rename = "jsonrpc")]
    _version: RpcVersion,
    #[serde(default, deserialize_with = "present")]
    id: Option<i64>,
    #[serde(default, deserialize_with = "present")]
    method: Option<String>,
    #[serde(borrow, default, deserialize_with = "present")]
    params: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "present")]
    result: Option<&'a RawValue>,
    #[serde(borrow, default, deserialize_with = "present")]
    error: Option<&'a RawValue>,
}

fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

impl Envelope<'_> {
    fn message(self) -> io::Result<Message> {
        match (
            self.id,
            self.method.as_deref(),
            self.params,
            self.result,
            self.error,
        ) {
            (None, Some("items.partial"), Some(params), None, None) => {
                #[derive(Deserialize)]
                struct Partial {
                    id: i64,
                    items: Items,
                }
                let Partial { id, items } = serde_json::from_str(params.get())?;
                Ok(Message::Partial { id, items })
            }
            (Some(id), None, None, Some(result), None) => {
                #[derive(Deserialize)]
                struct ResultFields {
                    #[serde(default, deserialize_with = "present")]
                    protocol_version: Option<i64>,
                    #[serde(default, deserialize_with = "present")]
                    commands: Option<Vec<String>>,
                    #[serde(default, deserialize_with = "present")]
                    items: Option<Items>,
                    #[serde(default, deserialize_with = "present")]
                    effect: Option<Effect>,
                }
                if !result.get().starts_with('{') {
                    return Err(invalid("expected result object"));
                }
                let f: ResultFields = serde_json::from_str(result.get())?;
                let response = match (f.protocol_version, f.commands, f.items, f.effect) {
                    (Some(protocol_version), Some(commands), None, None) => Response::Initialized {
                        protocol_version,
                        commands,
                    },
                    (None, None, Some(items), None) => Response::Items(items),
                    (None, None, None, Some(effect)) => Response::Effect(effect),
                    (None, None, None, None) => Response::Shutdown,
                    _ => return Err(invalid("ambiguous or incomplete response payload")),
                };
                Ok(Message::Response { id, response })
            }
            (Some(id), None, None, None, Some(error)) => Ok(Message::Response {
                id,
                response: Response::Error(serde_json::from_str(error.get())?),
            }),
            _ => Err(invalid(
                "expected response with exactly one result or error, or items.partial notification",
            )),
        }
    }
}

/// Use with `FramedRead` on stdout and `FramedWrite` on stdin. A frame-size error is fatal.
pub struct Protocol {
    lines: LinesCodec,
}

impl Default for Protocol {
    fn default() -> Self {
        Self {
            lines: LinesCodec::new_with_max_length(MAX_LINE),
        }
    }
}

impl Decoder for Protocol {
    type Item = Message;
    type Error = LinesCodecError;
    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Message>, Self::Error> {
        loop {
            match self.lines.decode(src) {
                Ok(Some(line)) if line.trim_start().starts_with('{') => {
                    match serde_json::from_str::<Envelope<'_>>(&line) {
                        Ok(envelope) => return Ok(Some(envelope.message()?)),
                        Err(_) => eprintln!("kestrel: skipped malformed extension stdout frame"),
                    }
                }
                Ok(Some(_)) => eprintln!("kestrel: skipped non-object extension stdout frame"),
                Err(LinesCodecError::Io(e)) if e.kind() == io::ErrorKind::InvalidData => {
                    eprintln!("kestrel: skipped non-UTF-8 extension stdout frame");
                }
                Ok(None) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
    }
}

impl Encoder<Request<'_>> for Protocol {
    type Error = LinesCodecError;
    fn encode(&mut self, request: Request<'_>, dst: &mut BytesMut) -> Result<(), Self::Error> {
        let line = serde_json::to_string(&request).map_err(io::Error::from)?;
        if line.len() > MAX_LINE {
            return Err(LinesCodecError::MaxLineLengthExceeded);
        }
        self.lines.encode(line, dst)
    }
}

#[cfg(test)]
mod tests;
