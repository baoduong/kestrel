use super::{Message, Response, RpcVersion};
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, io, path::PathBuf};

#[derive(Serialize)]
pub struct Host {
    pub name: String,
    pub version: String,
}
#[derive(Serialize)]
pub struct Extension {
    pub id: String,
    pub data_dir: PathBuf,
}

#[derive(Serialize)]
pub struct Request<'a> {
    jsonrpc: RpcVersion,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<i64>,
    #[serde(flatten)]
    method: Method<'a>,
}

impl Request<'_> {
    #[must_use]
    pub fn id(&self) -> Option<i64> {
        self.id
    }
}

#[derive(Serialize)]
#[serde(tag = "method", content = "params")]
enum Method<'a> {
    #[serde(rename = "initialize")]
    Initialize {
        protocol_version: i64,
        host: &'a Host,
        extension: &'a Extension,
        preferences: &'a BTreeMap<String, Value>,
    },
    #[serde(rename = "command.run")]
    Command {
        command: &'a str,
        query: &'a str,
        arguments: &'a BTreeMap<String, Value>,
    },
    #[serde(rename = "action.run")]
    Action {
        command: &'a str,
        item: &'a str,
        action: &'a str,
    },
    #[serde(rename = "$/cancel")]
    Cancel { id: i64 },
    #[serde(rename = "shutdown")]
    Shutdown {},
}

#[must_use]
pub fn initialize<'a>(
    host: &'a Host,
    extension: &'a Extension,
    preferences: &'a BTreeMap<String, Value>,
) -> Request<'a> {
    Request {
        jsonrpc: RpcVersion::Two,
        id: Some(0),
        method: Method::Initialize {
            protocol_version: 1,
            host,
            extension,
            preferences,
        },
    }
}

#[derive(Debug)]
pub struct Session {
    pub commands: Vec<String>,
    last_id: i64,
}

impl Session {
    /// # Errors
    /// A session is available only after a matching v1 initialize response.
    pub fn negotiate(message: Message) -> io::Result<Self> {
        match message {
            Message::Response {
                id: 0,
                response:
                    Response::Initialized {
                        protocol_version: 1,
                        commands,
                    },
            } => Ok(Self {
                commands,
                last_id: 0,
            }),
            Message::Response {
                id: 0,
                response:
                    Response::Initialized {
                        protocol_version, ..
                    },
            } => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("protocol_version {protocol_version}: supported range is 1..=1"),
            )),
            Message::Response {
                id: 0,
                response: Response::Error(error),
            } => Err(io::Error::other(error.message)),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected initialize response for id 0",
            )),
        }
    }

    fn request<'a>(&mut self, method: Method<'a>) -> io::Result<Request<'a>> {
        self.last_id = self
            .last_id
            .checked_add(1)
            .ok_or_else(|| io::Error::other("request IDs exhausted"))?;
        Ok(Request {
            jsonrpc: RpcVersion::Two,
            id: Some(self.last_id),
            method,
        })
    }

    /// # Errors
    /// Returns an error if this process has exhausted its request IDs.
    pub fn command<'a>(
        &mut self,
        command: &'a str,
        query: &'a str,
        arguments: &'a BTreeMap<String, Value>,
    ) -> io::Result<Request<'a>> {
        self.request(Method::Command {
            command,
            query,
            arguments,
        })
    }

    /// # Errors
    /// Returns an error if this process has exhausted its request IDs.
    pub fn action<'a>(
        &mut self,
        command: &'a str,
        item: &'a str,
        action: &'a str,
    ) -> io::Result<Request<'a>> {
        self.request(Method::Action {
            command,
            item,
            action,
        })
    }

    #[must_use]
    pub fn cancel(&self, id: i64) -> Request<'static> {
        Request {
            jsonrpc: RpcVersion::Two,
            id: None,
            method: Method::Cancel { id },
        }
    }

    /// # Errors
    /// Returns an error if this process has exhausted its request IDs.
    pub fn shutdown(mut self) -> io::Result<Request<'static>> {
        self.request(Method::Shutdown {})
    }
}
