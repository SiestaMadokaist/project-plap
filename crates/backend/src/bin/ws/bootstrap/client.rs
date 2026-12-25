use backend::{
    application::ports::clients::container::{HasTokenValidator, HasWorkerTokenValidator},
    infras::authorizer::{session::JwtValidator, worker_token::WorkerJwt},
};

use crate::env::WsEnv;

pub struct WsClients {
    validator: JwtValidator,
    worker_tokens: WorkerJwt,
}

impl WsClients {
    pub fn new(env: &WsEnv) -> Self {
        Self {
            // the api signs both kinds of token with `AUTH_SECRET`
            worker_tokens: WorkerJwt::new(env.auth_secret.clone()),
            validator: JwtValidator::new(env.auth_secret.clone(), env.auth_min_iat),
        }
    }
}

impl HasTokenValidator for WsClients {
    type Validator = JwtValidator;
    fn token_validator(&self) -> &Self::Validator {
        &self.validator
    }
}

impl HasWorkerTokenValidator for WsClients {
    type WorkerValidator = WorkerJwt;
    fn worker_token_validator(&self) -> &Self::WorkerValidator {
        &self.worker_tokens
    }
}
