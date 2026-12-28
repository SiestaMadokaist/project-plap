use std::time::Duration;

use axum::{
    extract::State,
    routing::{delete, get, post},
    Router,
};
use backend::application::{
    ports::usecase::UsecaseAPI,
    routes::authorized::AuthorizedRoute,
    usecases::{
        agent::{finish_work::FinishWorkSvc, next_work::NextWorkSvc, report_work::ReportWorkSvc},
        billing::bill::BillSvc,
        hq::{
            commands::{
                call::CallInferenceSvc, cp_model::CPModelSvc, delete_command::DeleteCommand,
                list_command::ListCommand, queue::QueueInferenceSvc,
            },
            compute::{control::InstanceControlSvc, list::InstanceListSvc, spawn::SpawnSvc},
            models::{
                list::GetListSvc, preview::PreviewSvc, saved_add::AddSavedModelSvc,
                saved_delete::DeleteSavedModelSvc, saved_list::ListSavedModelsSvc,
            },
            uploads::{
                dates::ListUploadDatesSvc, list::ListUploadsSvc, presign::PresignUploadSvc,
                presign_attributed::PresignAttributedSvc, presign_worker::PresignWorkerSvc,
            },
            users::models::UserModelsSvc,
            workers::{
                dash_instances::DashInstancesSvc, init::InitWorkerSvc, list::ListWorkerSvc,
                mint_token::MintWorkerTokenSvc, renew::RenewWorkerSvc, reset::ResetWorkerSvc,
            },
            workflows::{expand::WorkflowExpandSvc, list::WorkflowListSvc, meta::WorkflowMetaSvc},
        },
        preset::{
            delete::PresetDeleteSvc, list::PresetListSvc, read::PresetReadSvc,
            write::PresetWriteSvc,
        },
        recipe::{
            delete::RecipeDeleteSvc, list::RecipeListSvc, read::RecipeReadSvc,
            write::RecipeWriteSvc,
        },
        refiner::refine::RefineSvc,
        template::{
            delete::TemplateDeleteSvc, list::TemplateListSvc, read::TemplateReadSvc,
            themes::TemplateThemesSvc, write::TemplateWriteSvc,
        },
        ws::{notify::NotifyNewFile, ring::RingWorkers},
    },
};
use domain::{ctx::Context, errors::DomainError, storyboard::draft::DraftID};
use dto::resources::uploads::{
    PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse,
};
use pkg::{
    auth::claims::Username,
    types::time::{Timestamp, TimestampMS},
};

use crate::http::app::{reply, AppState, ClientIp, Ctx, Payload, Reply};

/// The routes a worker's token is let in on. Apart from `router`, so they get their own gate.
pub fn worker_router() -> Router<AppState> {
    use AuthorizedRoute as R;
    Router::new()
        .route(
            &R::HQUploadPresignAttributed.to_string(),
            post(upload_presign_attributed),
        )
        .route(
            &R::HQUploadPresignWorker.to_string(),
            post(upload_presign_worker),
        )
        .route(&R::WorkflowExpand.to_string(), post(workflow_expand))
        .route(&R::HQWorkNext.to_string(), post(work_next))
        .route(&R::HQWorkFinish.to_string(), post(work_finish))
        .route(&R::HQWorkReport.to_string(), post(work_report))
}

pub fn router() -> Router<AppState> {
    use AuthorizedRoute as R;
    Router::new()
        .route(&R::ListModels.to_string(), post(list_models))
        .route(&R::WorkflowList.to_string(), post(workflow_list))
        .route(&R::WorkflowMeta.to_string(), post(workflow_meta))
        .route(&R::UserModels.to_string(), post(user_models))
        .route(&R::ModelPreview.to_string(), post(model_preview))
        .route(&R::AgentModelCP.to_string(), post(agent_model_cp))
        .route(&R::CommandQueue.to_string(), post(command_queue))
        .route(&R::CommandCall.to_string(), post(command_call))
        .route(&R::ComputeList.to_string(), post(compute_list))
        .route(&R::ComputeSpawn.to_string(), post(compute_spawn))
        .route(&R::ComputeControl.to_string(), post(compute_control))
        .route(&R::WorkerInit.to_string(), post(worker_init))
        .route(&R::WorkerRenew.to_string(), post(worker_renew))
        .route(&R::WorkerReset.to_string(), post(worker_reset))
        .route(&R::WorkerList.to_string(), post(worker_list))
        .route(
            &R::WorkerDashInstances.to_string(),
            get(worker_dash_instances),
        )
        .route(&R::CommandList.to_string(), post(command_list))
        .route(&R::CommandDelete.to_string(), post(command_delete))
        .route(&R::TemplateList.to_string(), post(template_list))
        .route(&R::TemplateThemes.to_string(), post(template_themes))
        .route(&R::TemplateWrite.to_string(), post(template_write))
        .route(&R::TemplateDelete.to_string(), post(template_delete))
        .route(&R::TemplateRead.to_string(), post(template_read))
        .route(&R::PresetList.to_string(), post(preset_list))
        .route(&R::PresetRead.to_string(), post(preset_read))
        .route(&R::PresetWrite.to_string(), post(preset_write))
        .route(&R::PresetDelete.to_string(), post(preset_delete))
        .route(&R::RecipeList.to_string(), post(recipe_list))
        .route(&R::RecipeRead.to_string(), post(recipe_read))
        .route(&R::RecipeWrite.to_string(), post(recipe_write))
        .route(&R::RecipeDelete.to_string(), post(recipe_delete))
        .route(&R::SavedModelAdd.to_string(), post(saved_model_add))
        .route(&R::SavedModelList.to_string(), get(saved_model_list))
        .route(&R::SavedModelDelete.to_string(), delete(saved_model_delete))
        .route(&R::HQUploadPresign.to_string(), post(upload_presign))
        .route(&R::HQWorkerToken.to_string(), post(worker_token))
        .route(&R::HQUploadList.to_string(), post(upload_list))
        .route(&R::HQUploadDates.to_string(), post(upload_dates))
        .route(&R::Billing.to_string(), post(billing))
        .route(&R::Refine.to_string(), post(refine))
}

async fn list_models(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(GetListSvc::new(&clients, p.try_into()?).exec().await)
}

async fn workflow_list(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(WorkflowListSvc::new(&clients, p.try_into()?).exec().await)
}

async fn workflow_meta(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(WorkflowMetaSvc::new(&clients, p.try_into()?).exec().await)
}

async fn workflow_expand(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        WorkflowExpandSvc::new(&clients, &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn user_models(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    reply(UserModelsSvc::new(app.repos.as_ref(), &ctx).exec().await)
}

async fn model_preview(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(PreviewSvc::new(&clients, p.try_into()?).exec().await)
}

async fn agent_model_cp(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let queued = CPModelSvc::new(app.repos.as_ref(), p.try_into()?)
        .exec()
        .await;
    if queued.is_ok() {
        ring_workers(&app, &ctx).await;
    }
    reply(queued)
}

/// Best effort: the command is queued already, and the workers poll.
async fn ring_workers(app: &AppState, ctx: &Context) {
    let clients = app.clients.start(ctx);
    let ring = RingWorkers::new(app.repos.as_ref(), &clients, Timestamp::now());
    match tokio::time::timeout(NOTIFY_TIMEOUT, ring.exec()).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::warn!("could not ring the workers: {e}"),
        Err(_) => tracing::warn!("ringing the workers took too long"),
    }
}

async fn work_next(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        NextWorkSvc::new(app.repos.as_ref(), &clients, &ctx, TimestampMS::now())
            .exec()
            .await,
    )
}

async fn work_finish(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        FinishWorkSvc::new(
            app.repos.as_ref(),
            &clients,
            &ctx,
            p.try_into()?,
            TimestampMS::now(),
        )
        .exec()
        .await,
    )
}

async fn work_report(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        ReportWorkSvc::new(&clients, &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn command_queue(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    let queued = QueueInferenceSvc::new(
        app.repos.as_ref(),
        &clients,
        &ctx,
        p.try_into()?,
        Timestamp::now(),
    )
    .exec()
    .await;
    if queued.is_ok() {
        ring_workers(&app, &ctx).await;
    }
    reply(queued)
}

async fn command_call(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        CallInferenceSvc::new(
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

async fn compute_list(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        InstanceListSvc::new(app.repos.as_ref(), &clients, &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

/// The owner's monthly bill. No payload.
async fn billing(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        BillSvc::new(
            app.repos.as_ref(),
            &clients,
            &ctx,
            Timestamp::now(),
            clients.billing_tax(),
        )
        .exec()
        .await,
    )
}

async fn compute_spawn(
    State(app): State<AppState>,
    Ctx(ctx): Ctx,
    ClientIp(ip): ClientIp,
    Payload(p): Payload,
) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        SpawnSvc::new(app.repos.as_ref(), &clients, &ctx, p.try_into()?, ip)
            .exec()
            .await,
    )
}

async fn compute_control(
    State(app): State<AppState>,
    Ctx(ctx): Ctx,
    ClientIp(ip): ClientIp,
    Payload(p): Payload,
) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        InstanceControlSvc::new(app.repos.as_ref(), &clients, &ctx, p.try_into()?, ip)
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

async fn template_list(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        TemplateListSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn template_themes(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    reply(
        TemplateThemesSvc::new(app.repos.as_ref(), &ctx)
            .exec()
            .await,
    )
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

async fn preset_list(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    reply(PresetListSvc::new(app.repos.as_ref(), &ctx).exec().await)
}

async fn preset_read(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        PresetReadSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn preset_write(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        PresetWriteSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn preset_delete(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        PresetDeleteSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn recipe_list(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    reply(RecipeListSvc::new(app.repos.as_ref(), &ctx).exec().await)
}

async fn recipe_read(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        RecipeReadSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn recipe_write(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        RecipeWriteSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn recipe_delete(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        RecipeDeleteSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn saved_model_add(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        AddSavedModelSvc::new(app.repos.as_ref(), &clients, &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

async fn saved_model_list(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    reply(
        ListSavedModelsSvc::new(app.repos.as_ref(), &ctx)
            .exec()
            .await,
    )
}

async fn saved_model_delete(
    State(app): State<AppState>,
    Ctx(ctx): Ctx,
    Payload(p): Payload,
) -> Reply {
    reply(
        DeleteSavedModelSvc::new(app.repos.as_ref(), &ctx, p.try_into()?)
            .exec()
            .await,
    )
}

/// How long telling the user's websockets about an upload may hold up its url.
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(2);

/// Tells `username`'s room about the upload that was just signed. Never fails the request:
/// the upload works without anyone being told.
async fn announce(
    app: &AppState,
    ctx: &Context,
    username: &Username,
    draft_id: Option<DraftID>,
    signed: &Result<PresignUploadResponse, DomainError>,
) {
    let Ok(signed) = signed else { return };
    let clients = app.clients.start(ctx);
    let notify = NotifyNewFile::new(
        app.repos.as_ref(),
        &clients,
        username,
        &signed.public_url,
        draft_id,
        Timestamp::now(),
    );
    match tokio::time::timeout(NOTIFY_TIMEOUT, notify.exec()).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::warn!("could not announce the upload: {e}"),
        Err(_) => tracing::warn!("announcing the upload took too long"),
    }
}

async fn upload_presign(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    let payload: PresignUploadPayload = p.try_into()?;
    // read from the name the file had: the one it gets says nothing
    let draft_id = DraftID::from_file_name(&payload.filename.0);
    let signed = PresignUploadSvc::new(&clients, &ctx, payload, TimestampMS::now())
        .exec()
        .await;
    if let Some(auth) = ctx.auth() {
        announce(&app, &ctx, &auth.username, draft_id, &signed).await;
    }
    reply(signed)
}

async fn upload_presign_attributed(
    State(app): State<AppState>,
    Ctx(ctx): Ctx,
    Payload(p): Payload,
) -> Reply {
    let clients = app.clients.start(&ctx);
    let payload: PresignAttributedPayload = p.try_into()?;
    // whose folder it goes to, and so whose room: the usecase checks the proof for it
    let username = payload.username.clone();
    let draft_id = DraftID::from_file_name(&payload.filename.0);
    let signed = PresignAttributedSvc::new(
        app.repos.as_ref(),
        &clients,
        &ctx,
        payload,
        TimestampMS::now(),
    )
    .exec()
    .await;
    announce(&app, &ctx, &username, draft_id, &signed).await;
    reply(signed)
}

async fn upload_presign_worker(
    State(app): State<AppState>,
    Ctx(ctx): Ctx,
    Payload(p): Payload,
) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        PresignWorkerSvc::new(
            app.repos.as_ref(),
            &clients,
            &ctx,
            p.try_into()?,
            TimestampMS::now(),
        )
        .exec()
        .await,
    )
}

async fn worker_token(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        MintWorkerTokenSvc::new(
            app.repos.as_ref(),
            &clients,
            &ctx,
            p.try_into()?,
            TimestampMS::now(),
        )
        .exec()
        .await,
    )
}

async fn worker_init(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        InitWorkerSvc::new(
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

async fn worker_renew(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        RenewWorkerSvc::new(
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

async fn worker_reset(State(app): State<AppState>, Ctx(ctx): Ctx, Payload(p): Payload) -> Reply {
    reply(
        ResetWorkerSvc::new(app.repos.as_ref(), &ctx, p.try_into()?, Timestamp::now())
            .exec()
            .await,
    )
}

async fn worker_dash_instances(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    let clients = app.clients.start(&ctx);
    reply(
        DashInstancesSvc::new(app.repos.as_ref(), &clients, &ctx)
            .exec()
            .await,
    )
}

async fn worker_list(State(app): State<AppState>, Ctx(ctx): Ctx) -> Reply {
    reply(ListWorkerSvc::new(app.repos.as_ref(), &ctx).exec().await)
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
