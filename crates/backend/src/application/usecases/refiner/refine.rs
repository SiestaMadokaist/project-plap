use domain::errors::DomainError;
use dto::resources::refiner::{RefinePayload, RefineResponse};
use pkg::{macros::trait_clients, prompt::base::Compiled};

use crate::application::ports::{
    clients::{container::HasRefiner, refiner::RefinerClient},
    usecase::UsecaseAPI,
};

trait_clients!(RefineClients, HasRefiner);

pub struct RefineSvc<'a, C: RefineClients> {
    clients: &'a C,
    payload: RefinePayload,
}

impl<'a, C: RefineClients> RefineSvc<'a, C> {
    pub fn new(clients: &'a C, payload: RefinePayload) -> Self {
        Self { clients, payload }
    }
}

impl<C: RefineClients> UsecaseAPI<RefineResponse> for RefineSvc<'_, C> {
    async fn exec(&self) -> Result<RefineResponse, DomainError> {
        let scene = self.payload.scene.0.trim();
        if scene.is_empty() {
            return Err(DomainError::ValidationError(
                "scene must not be empty".into(),
            ));
        }
        let prompt = self
            .clients
            .refiner()
            .refine(self.payload.medium, scene)
            .await?;
        Ok(RefineResponse {
            prompt: Compiled(prompt),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::application::ports::clients::refiner::MockRefinerClient;
    use domain::storyboard::inference::Medium;

    use super::*;

    struct Clients(MockRefinerClient);

    impl HasRefiner for Clients {
        type Refiner = MockRefinerClient;
        fn refiner(&self) -> &Self::Refiner {
            &self.0
        }
    }

    fn payload(scene: &str, medium: Medium) -> RefinePayload {
        RefinePayload {
            scene: Compiled(scene.into()),
            medium,
        }
    }

    #[tokio::test]
    async fn refines_for_the_requested_medium() -> Result<(), DomainError> {
        for medium in [Medium::Image, Medium::Video] {
            let mut refiner = MockRefinerClient::new();
            refiner
                .expect_refine()
                .withf(move |m, scene| *m == medium && scene == "a scene")
                .once()
                .returning(|_, _| Ok("refined".into()));
            let clients = Clients(refiner);
            let svc = RefineSvc::new(&clients, payload("  a scene \n", medium));
            assert_eq!(svc.exec().await?.prompt.0, "refined");
        }
        Ok(())
    }

    #[tokio::test]
    async fn blank_scene_is_rejected() {
        let mut refiner = MockRefinerClient::new();
        refiner.expect_refine().never();
        let clients = Clients(refiner);
        let result = RefineSvc::new(&clients, payload(" \n", Medium::Image))
            .exec()
            .await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }
}
