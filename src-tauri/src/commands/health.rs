use tauri::State;

use crate::dto::health::DbStatusDto;
use crate::error::AppResult;
use crate::state::AppState;

/// 数据库连接状态：connected / unavailable
#[tauri::command]
pub async fn db_status(state: State<'_, AppState>) -> AppResult<DbStatusDto> {
    let status = if state.db.is_connected().await {
        DbStatusDto::Connected
    } else {
        DbStatusDto::Unavailable
    };
    Ok(status)
}
