use tauri::State;

use crate::dto::item::{ItemDto, NewItemDto};
use crate::error::AppResult;
use crate::services::item_service::ItemService;
use crate::state::AppState;

/// 命令层只做参数接收与转发，业务校验与编排在 service
#[tauri::command]
pub async fn list_items(state: State<'_, AppState>) -> AppResult<Vec<ItemDto>> {
    ItemService::new(&state.db).list_items().await
}

#[tauri::command]
pub async fn create_item(input: NewItemDto, state: State<'_, AppState>) -> AppResult<ItemDto> {
    ItemService::new(&state.db).create_item(input).await
}

#[tauri::command]
pub async fn delete_item(id: String, state: State<'_, AppState>) -> AppResult<u64> {
    ItemService::new(&state.db).delete_item(&id).await
}
