use domain::ws::WorkerConnection;

use super::ws_connection::WsConnectionError;

/// Who is in `WORKER_ROOM`. The same table as the users' rooms, so `$disconnect` removes a
/// worker's connection with `WsConnectionRepository::delete`, which is all it knows how to do.
#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait WorkerRoomRepository {
    async fn join(&self, connection: &WorkerConnection) -> Result<(), WsConnectionError>;
    async fn members(&self) -> Result<Vec<WorkerConnection>, WsConnectionError>;
}
