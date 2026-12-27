use domain::{ctx::Context, errors::DomainError};
use dto::resources::work::{ReportWorkPayload, ReportWorkResponse};
use pkg::trait_clients;

use crate::application::ports::{
    clients::{container::HasNotification, notification::NotificationClient},
    usecase::UsecaseAPI,
};

trait_clients!(ReportWorkClients, HasNotification);

/// The most of each of the box's words that is passed on.
const MAX_WORDS: usize = 80;

/// `POST /hq/work/report`, a worker route: only `ctx.worker()`. It says in Discord what the box
/// reported, so the webhook stays with the api. A message that can't be sent is only logged: the
/// box has nothing to do about it.
pub struct ReportWorkSvc<'a, C: ReportWorkClients> {
    clients: &'a C,
    ctx: &'a Context,
    payload: ReportWorkPayload,
}

impl<'a, C: ReportWorkClients> ReportWorkSvc<'a, C> {
    pub fn new(clients: &'a C, ctx: &'a Context, payload: ReportWorkPayload) -> Self {
        Self {
            clients,
            ctx,
            payload,
        }
    }
}

/// The box's text, made safe to post: nothing Discord reads as a mention, a link or markup.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || " ._:-".contains(*c))
        .take(MAX_WORDS)
        .collect()
}

impl<C: ReportWorkClients> UsecaseAPI<ReportWorkResponse> for ReportWorkSvc<'_, C> {
    async fn exec(&self) -> Result<ReportWorkResponse, DomainError> {
        let worker = self
            .ctx
            .worker()
            .ok_or(DomainError::NotAllowed("only a worker can report".into()))?;
        let id = &worker.0;
        let message = match &self.payload {
            ReportWorkPayload::Ready => format!("Worker {id} is ready: ComfyUI is up."),
            ReportWorkPayload::FailedInit { step, at } => format!(
                "Worker {id} failed to set up: {} (at {}). See ~/start.log on the box.",
                plain(step),
                plain(at)
            ),
        };
        if let Err(e) = self.clients.notification().notify(&message).await {
            tracing::warn!("worker {id}: its report was not sent on: {e}");
        }
        Ok(ReportWorkResponse {})
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use pkg::{
        auth::claims::{WorkerClaims, WorkerId},
        id::{TraceFlag, TraceId},
        types::{time::Timestamp, unit::Generation},
    };

    use super::*;

    #[derive(Clone, Default)]
    struct Said(Rc<RefCell<Vec<String>>>);

    impl NotificationClient for Said {
        async fn notify(&self, info: &str) -> Result<(), DomainError> {
            self.0.borrow_mut().push(info.into());
            Ok(())
        }
    }

    impl HasNotification for Said {
        type Notification = Said;
        fn notification(&self) -> Said {
            self.clone()
        }
    }

    fn trace() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn worker() -> Context {
        let claims = WorkerClaims {
            worker: WorkerId("4090-1".into()),
            generation: Generation(1),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::for_worker(claims, trace())
    }

    async fn report(payload: ReportWorkPayload) -> String {
        let (said, ctx) = (Said::default(), worker());
        ReportWorkSvc::new(&said, &ctx, payload)
            .exec()
            .await
            .unwrap();
        let messages = said.0.borrow().clone();
        assert_eq!(messages.len(), 1);
        messages[0].clone()
    }

    #[tokio::test]
    async fn the_report_names_the_worker_and_what_happened() {
        assert_eq!(
            report(ReportWorkPayload::Ready).await,
            "Worker 4090-1 is ready: ComfyUI is up."
        );
        let failed = report(ReportWorkPayload::FailedInit {
            step: "component comfy".into(),
            at: "comfy.sh:12".into(),
        })
        .await;
        assert!(
            failed.contains("component comfy (at comfy.sh:12)"),
            "{failed}"
        );
    }

    #[tokio::test]
    async fn the_box_cannot_mention_anyone_or_flood() {
        let message = report(ReportWorkPayload::FailedInit {
            step: "@everyone <@1> [x](http://y)".into(),
            at: "a".repeat(500),
        })
        .await;
        assert!(!message.contains('@') && !message.contains('<') && !message.contains('['));
        assert!(!message.contains("http://"));
        assert!(message.len() < 300);
    }

    #[tokio::test]
    async fn only_a_worker_can_report() {
        let (said, ctx) = (Said::default(), Context::guest(trace()));
        let out = ReportWorkSvc::new(&said, &ctx, ReportWorkPayload::Ready)
            .exec()
            .await;
        assert!(matches!(out, Err(DomainError::NotAllowed(_))));
        assert!(said.0.borrow().is_empty());
    }

    #[test]
    fn the_body_is_an_action_and_its_params() {
        let ready: ReportWorkPayload = serde_json::from_str(r#"{"action":"ready"}"#).unwrap();
        assert!(matches!(ready, ReportWorkPayload::Ready));
        let failed = r#"{"action":"failed-init","params":{"step":"s","at":"f:1"}}"#;
        assert!(matches!(
            serde_json::from_str(failed).unwrap(),
            ReportWorkPayload::FailedInit { .. }
        ));
    }
}
