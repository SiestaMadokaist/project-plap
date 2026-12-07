use backend::{
    application::ports::clients::container::HasTokenValidator,
    infras::authorizer::session::JwtValidator,
};

use crate::env::WsEnv;

pub struct WsClients {
    validator: JwtValidator,
}

impl WsClients {
    pub fn new(env: &WsEnv) -> Self {
        Self {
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
