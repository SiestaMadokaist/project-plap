use std::{sync::Arc, time::Duration};

use backend::{
    application::ports::clients::container::HasNotification,
    infras::{ec2::PlapEc2, notifications::discord::Discord, platforms::ec2::Ec2Platform},
};

use crate::env::ReaperEnv;

/// The clients of the platforms the reaper runs for: only EC2 so far.
pub struct ReaperClients {
    pub(crate) env: ReaperEnv,
}

impl ReaperClients {
    pub fn arc(env: ReaperEnv) -> Arc<Self> {
        Arc::new(Self::new(env))
    }

    pub fn new(env: ReaperEnv) -> Self {
        Self { env }
    }

    /// a client whose every call is cut at the call timeout, a little over the usecase's own
    fn http(&self) -> reqwest::Client {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(self.env.call_timeout_secs))
            .build()
            .expect("the http client must build")
    }

    pub fn ec2(&self) -> Ec2Platform<PlapEc2> {
        let env = &self.env;
        let client = PlapEc2::new(
            self.http(),
            &env.ec2_url,
            &env.ec2_privkey,
            &env.ec2_address,
        )
        .expect("EC2_URL, REAPER_PRIVKEY and REAPER_ADDRESS must be valid");
        Ec2Platform::new(client)
    }
}

impl HasNotification for ReaperClients {
    type Notification = Discord;
    fn notification(&self) -> Self::Notification {
        Discord::new(
            self.http(),
            self.env.discord_name.clone(),
            self.env.discord_webhook_url.clone(),
        )
    }
}
