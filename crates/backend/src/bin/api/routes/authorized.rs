use axum::{extract::State, routing::post, Router};
use backend::application::{
    ports::usecase::UsecaseAPI,
    routes::authorized::AuthorizedRoute,
    usecases::{
        hq::{
            commands::{
                cp_model::CPModelSvc, delete_command::DeleteCommand, inference::PushInferenceSvc,
                list_command::ListCommand,
            },
            models::{list::GetListSvc, preview::PreviewSvc},
            uploads::{
                dates::ListUploadDatesSvc, list::ListUploadsSvc, presign::PresignUploadSvc,
                presign_attributed::PresignAttributedSvc,
            },
        },
        refiner::refine::RefineSvc,
        template::{
            delete::TemplateDeleteSvc, list::TemplateListSvc, read::TemplateReadSvc,
            write::TemplateWriteSvc,
        },
    },
};
use pkg::types::time::{Timestamp, TimestampMS};

use crate::http::app::{reply, AppState, Ctx, Payload, Reply};

pub fn router() -> Router<AppState> {
    use AuthorizedRoute as R;
    Router::new()
        .route(&R::ListModels.to_string(), post(list_models))
        .route(&R::ModelPreview.to_string(), post(model_preview))
        .route(&R::AgentModelCP.to_string(), post(agent_model_cp))
        .route(
            &R::AgentCommandGenerate.to_string(),
            post(agent_command_generate),
        )
        .route(&R::CommandList.to_string(), post(command_list))
        .route(&R::CommandDelete.to_string(), post(command_delete))
        .route(&R::TemplateList.to_string(), post(template_list))
        .route(&R::TemplateWrite.to_string(), post(template_write))
        .route(&R::TemplateDelete.to_string(), post(template_delete))
        .route(&R::TemplateRead.to_string(), post(template_read))
        .route(&R::HQUploadPresign.to_string(), post(upload_presign))
        .route(
            &R::HQUploadPresignAttributed.to_string(),
            post(upload_presign_attributed),
        )
        .route(&R::HQUploadList.to_string(), post(upload_list))
        .route(&R::HQUploadDates.to_string(), post(upload_dates))
        .route(&R::Refine.to_string(), post(refine))
}

async fn list_models(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(GetListSvc::new(&clients, p.try_into()?).exec().await)
}

async fn model_preview(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(PreviewSvc::new(&clients, p.try_into()?).exec().await)
}

async fn agent_model_cp(State(app): State<AppState>, Payload(p): Payload) -> Reply {
    reply(
        CPModelSvc::new(app.repos.as_ref(), p.try_into()?)
            .exec()
            .await,
    )
}

async fn agent_command_generate(
    State(app): State<AppState>,
    Ctx(ctx): Ctx,
    Payload(p): Payload,
) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        PushInferenceSvc::new(
            app.repos.as_ref(),
            &clients,
            &ctx,
            p.try_into()?,
            Timestamp::now(),
        )
        .exec()
        .await,
    )
}

async fn command_list(State(app): State<AppState>, Payload(p): Payload) -> Reply {
    reply(
        ListCommand::new(app.repos.as_ref(), p.try_into()?)
            .exec()
            .await,
    )
}

async fn command_delete(State(app): State<AppState>, Payload(p): Payload) -> Reply {
    reply(
        DeleteCommand::new(app.repos.as_ref(), p.try_into()?)
            .exec()
            .await,
    )
}

async fn template_list(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    reply(TemplateListSvc::new(app.repos.as_ref(), &ctx).exec().await)
}

async fn template_write(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        TemplateWriteSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn template_delete(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        TemplateDeleteSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn template_read(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        TemplateReadSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn upload_presign(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        PresignUploadSvc::new(&clients, &ctx, p.try_into()?, TimestampMS::now())
            .exec()
            .await,
    )
}

async fn upload_presign_attributed(
    State(app): State<AppState>,
    Ctx(ctx): Ctx,
    Payload(p): Payload,
) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        PresignAttributedSvc::new(&clients, &ctx, p.try_into()?, TimestampMS::now())
            .exec()
            .await,
    )
}

async fn upload_list(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        ListUploadsSvc::new(&clients, &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn upload_dates(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(ListUploadDatesSvc::new(&clients, &ctx).exec().await)
}

async fn refine(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        RefineSvc::new(app.repos.as_ref(), &clients, p.try_into()?)
            .exec()
            .await,
    )
}
