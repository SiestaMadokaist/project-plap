//! A worker's queue, when it has no AWS keys: rung over the websocket, and polling besides.

use std::{path::PathBuf, time::Duration};

use pkg::macros::trait_clients;

use crate::{
    application::ports::clients::{
        container::{HasDownloader, HasWorkClient},
        doorbell::Doorbell,
    },
    trigger::output_listener::Stopped,
};

trait_clients!(WorkQClients, HasWorkClient, HasDownloader);

/// Asks for work on every ring, on every (re)connect, and every `poll` (10 s) besides, and keeps
/// asking until there is none. One download at a time.
///
/// While downloading it still calls `next` every few minutes and ignores the answer: that tells
/// the api the box is busy, so it is not reaped.
///
/// A download that fails is tried a few times (it resumes) and then reported to `finish`. A
/// `finish` that doesn't get through is not fatal: the job is handed out again, the file is found
/// in place, and `finish` is sent again.
///
/// It comes back only when the token is refused. An api or network error is logged and waited out.
#[allow(dead_code)] // skeleton: nothing reads the fields yet
pub struct WorkQ<'a, C: WorkQClients, D: Doorbell> {
    clients: &'a C,
    doorbell: D,
    /// ComfyUI's `models`
    models_dir: PathBuf,
    poll: Duration,
}

impl<'a, C: WorkQClients, D: Doorbell> WorkQ<'a, C, D> {
    pub fn new(clients: &'a C, doorbell: D, models_dir: PathBuf, poll: Duration) -> Self {
        Self {
            clients,
            doorbell,
            models_dir,
            poll,
        }
    }

    pub async fn run(&mut self) -> Stopped {
        todo!("workq: wait for ring or poll, then drain: next, download, finish")
    }
}
