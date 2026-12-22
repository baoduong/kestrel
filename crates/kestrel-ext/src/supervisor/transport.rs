use super::Report;
use crate::protocol::{Message, Protocol, Request};
use bytes::BytesMut;
use futures_util::StreamExt;
use std::{collections::HashMap, io, time::Duration};
use tokio::{
    io::AsyncWriteExt,
    process::{ChildStdin, ChildStdout},
    sync::{mpsc, oneshot},
    time,
};
use tokio_util::codec::{Encoder, FramedRead};

pub struct Process {
    pub(super) send: mpsc::Sender<Call>,
    pub(super) report: oneshot::Receiver<io::Result<Report>>,
}

pub(super) struct Call {
    frame: BytesMut,
    id: Option<i64>,
    duration: Duration,
    replies: mpsc::Sender<Message>,
}

impl Process {
    /// The receiver streams partial results followed by the matching response. For a
    /// notification it closes when the write completes. `wait` carries the terminal reason.
    ///
    /// # Errors
    /// Returns a framing error or a closed supervisor channel.
    pub async fn request(
        &self,
        request: Request<'_>,
        duration: Duration,
    ) -> io::Result<mpsc::Receiver<Message>> {
        let id = request.id();
        let mut frame = BytesMut::new();
        Protocol::default()
            .encode(request, &mut frame)
            .map_err(io::Error::other)?;
        let (replies, recv) = mpsc::channel(4);
        self.send
            .send(Call {
                frame,
                id,
                duration,
                replies,
            })
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(recv)
    }

    /// # Errors
    /// Reports spawn, pipe, watchdog or process-control failures.
    pub async fn wait(self) -> io::Result<Report> {
        self.report.await.map_err(io::Error::other)?
    }
}

pub(super) enum Stop {
    Exited,
    Eof,
    Invalid,
    Closed,
    Timeout(Duration),
    Memory(u64),
}

pub(super) async fn serve(
    input: &mut ChildStdin,
    output: ChildStdout,
    mut calls: mpsc::Receiver<Call>,
) -> io::Result<Stop> {
    let mut output = FramedRead::new(output, Protocol::default());
    let mut pending: HashMap<i64, (mpsc::Sender<Message>, time::Instant, Duration)> =
        HashMap::new();
    // Only one write may be active, but stdout must make progress even when stdin is full.
    let mut writing: Option<(Call, usize, time::Instant)> = None;
    loop {
        let deadline = pending
            .values()
            .map(|(_, deadline, duration)| (*deadline, *duration))
            .chain(writing.as_ref().map(|(call, _, end)| (*end, call.duration)))
            .min();
        let progress = async {
            tokio::select! {
                biased;
                result = async { let (call, offset, _) = writing.as_ref()?; Some(input.write(&call.frame[*offset..]).await) }, if writing.is_some() => {
                    if let (Some(result), Some((call, offset, _))) = (result, &mut writing) {
                        let n = result?;
                        if n == 0 { return Err(io::Error::from(io::ErrorKind::WriteZero)); }
                        *offset += n;
                        if *offset == call.frame.len() { writing = None; }
                    }
                },
                frame = output.next() => {
                    let message = match frame { Some(Ok(msg)) => msg, Some(Err(_)) => return Ok(Some(Stop::Invalid)), None => return Ok(Some(Stop::Eof)) };
                    let sender: Option<&mpsc::Sender<Message>> = match &message {
                        Message::Partial {id, ..} | Message::Response {id, ..} => pending.get(id).map(|(tx, _, _)| tx),
                    };
                    let Some(sender) = sender else {return Ok(Some(Stop::Invalid))};
                    let finished = match &message { Message::Response {id, ..} => Some(*id), Message::Partial {..} => None };
                    // Reserve one slot for the final response when the UI falls behind on partials.
                    if finished.is_none() && sender.capacity() <= 1 { return Ok(None); }
                    if let Err(mpsc::error::TrySendError::Full(_)) = sender.try_send(message) {
                        return Ok(Some(Stop::Invalid));
                    }
                    if let Some(id) = finished {pending.remove(&id);}
                },
                call = calls.recv(), if writing.is_none() => {
                    let Some(call) = call else { return Ok(Some(Stop::Closed)) };
                    let end = time::Instant::now() + call.duration;
                    if let Some(id) = call.id && pending.insert(id, (call.replies.clone(), end, call.duration)).is_some() {
                        return Ok(Some(Stop::Invalid));
                    }
                    writing = Some((call, 0, end));
                }
            };
            Ok(None)
        };
        let event = if let Some((end, duration)) = deadline {
            let remaining = end.saturating_duration_since(time::Instant::now());
            if remaining.is_zero() {
                return Ok(Stop::Timeout(duration));
            }
            match time::timeout(remaining, progress).await {
                Ok(event) => event?,
                Err(_) => return Ok(Stop::Timeout(duration)),
            }
        } else {
            progress.await?
        };
        if let Some(stop) = event {
            return Ok(stop);
        }
    }
}
