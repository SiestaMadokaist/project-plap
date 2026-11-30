use std::{
    cell::OnceCell,
    path::{Path, PathBuf},
};

use notify::{
    event::{AccessKind, AccessMode},
    Event, EventKind, INotifyWatcher, RecursiveMode, Watcher,
};
use tokio::sync::mpsc::{self, UnboundedReceiver};

use crate::application::usecases::agent::{
    save_output::SaveOutput,
    traits::{AgentClients, AgentRepos},
};
use pkg::types::time::TimestampMS;

pub struct NewOutputListener<'a, C: AgentClients, R: AgentRepos> {
    clients: &'a C,
    repos: &'a R,
    dir: String,
    watcher: OnceCell<INotifyWatcher>,
    blacklist_tags: &'a Vec<String>,
}

impl<'a, C: AgentClients, R: AgentRepos> NewOutputListener<'a, C, R> {
    pub fn new(clients: &'a C, repos: &'a R, dir: String, blacklist_tags: &'a Vec<String>) -> Self {
        Self {
            clients,
            repos,
            dir,
            watcher: OnceCell::new(),
            blacklist_tags,
        }
    }

    // filter if the change is something we care about.
    fn changed(&self, event: &Event) -> bool {
        matches!(
            event.kind,
            EventKind::Access(AccessKind::Close(AccessMode::Write))
        )
    }

    fn watchdir(&self) -> PathBuf {
        PathBuf::from(self.dir.clone())
    }

    async fn handle_change(&self, event: &Event) -> anyhow::Result<()> {
        let extensions = [".png", ".jpg", ".jpeg", ".mp4", ".webp"];
        let files = event
            .paths
            .iter()
            .filter(|x| extensions.iter().any(|e| x.to_string_lossy().ends_with(e)));
        for output_path in files {
            tracing::info!("detected change for: {}", output_path.display());
            let path = output_path.clone();
            let now = TimestampMS::now();
            let saveoutput = SaveOutput::new(
                self.clients,
                self.repos,
                self.watchdir(),
                path,
                now,
                self.blacklist_tags,
            );
            saveoutput.exec().await?;
        }
        Ok(())
    }

    async fn on_event(&self, event: &Event) -> anyhow::Result<()> {
        if !self.changed(event) {
            return Ok(());
        }
        self.handle_change(event).await
    }

    async fn init_watch(&self) -> anyhow::Result<UnboundedReceiver<notify::Result<Event>>> {
        // `notify::recommended_watcher` picks the OS-native backend — inotify on Linux,
        // no polling. The watcher must stay alive for as long as we want events, so it
        // lives in this stack frame for the duration of the loop below.
        let (tx, rx) = mpsc::unbounded_channel::<notify::Result<Event>>();
        let mut watcher = notify::recommended_watcher(move |res| {
            let _ = tx.send(res);
        })?;
        tracing::info!("listening to changes in: {}", &self.dir);
        watcher.watch(Path::new(&self.dir), RecursiveMode::Recursive)?;
        self.watcher.set(watcher).expect("should succeed");
        Ok(rx)
    }

    pub async fn run(&self) -> anyhow::Result<()> {
        tracing::info!("running listener");
        let mut rx = self.init_watch().await?;
        while let Some(res) = rx.recv().await {
            let event = res?;
            self.on_event(&event).await?;
        }
        Ok(())
    }
}
