use std::sync::Arc;

use backend::{
    application::ports::clients::container::HasNotification,
    infras::{
        dash::DashHttp,
        ec2::PlapEc2,
        notifications::discord::Discord,
        platforms::{dash::DashPlatform, ec2::Ec2Platform},
    },
};

use crate::env::ReaperEnv;

/// Both platforms' clients are built here; a run only uses the one its event names.
pub struct ReaperClients {
    env: ReaperEnv,
}

impl ReaperClients {
    pub fn arc(_env: ReaperEnv) -> Arc<Self> {
        todo!("reaper: Arc::new(Self::new(..))")
    }

    pub fn new(_env: ReaperEnv) -> Self {
        todo!("reaper: keep the env; build the http clients with env.call_timeout_secs")
    }

    pub fn ec2(&self) -> Ec2Platform<PlapEc2> {
        todo!("reaper: PlapEc2::new(..) with the reaper's own wallet (ec2_privkey, ec2_address), wrapped")
    }

    pub fn dash(&self) -> DashPlatform<DashHttp> {
        todo!("reaper: DashHttp::new(..), wrapped")
    }
}

impl HasNotification for ReaperClients {
    type Notification = Discord;
    fn notification(&self) -> Self::Notification {
        todo!("reaper: Discord::new(client, env.discord_name, env.discord_webhook_url)")
    }
}
