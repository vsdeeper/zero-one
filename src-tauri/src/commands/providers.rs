use tauri::State;

use crate::dto::providers::{ListProviderModelsRequestDto, ListProviderModelsResultDto};
use crate::error::AppResult;
use crate::services::{providers, secrets};
use crate::state::AppState;

/// 保存供应商 API Key 到系统凭据库
#[tauri::command]
pub fn set_provider_secret(provider_id: String, secret: String) -> AppResult<()> {
    secrets::set_provider_secret(&provider_id, &secret)
}

/// 查询是否已配置密钥（不回传明文）
#[tauri::command]
pub fn has_provider_secret(provider_id: String) -> AppResult<bool> {
    secrets::has_provider_secret(&provider_id)
}

/// 删除供应商 API Key
#[tauri::command]
pub fn delete_provider_secret(provider_id: String) -> AppResult<()> {
    secrets::delete_provider_secret(&provider_id)
}

/// 拉取供应商可用模型列表（Rust 读凭据库后代发）
#[tauri::command]
pub async fn list_provider_models(
    state: State<'_, AppState>,
    request: ListProviderModelsRequestDto,
) -> AppResult<ListProviderModelsResultDto> {
    providers::list_provider_models(
        &state.http,
        &request.provider_id,
        request.base_url.as_deref(),
        request.api_key.as_deref(),
    )
    .await
}
