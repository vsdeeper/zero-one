use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 列模型请求：默认从凭据库取密钥；表单未保存时可传临时 apiKey
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/ListProviderModelsRequestDto.ts"
)]
pub struct ListProviderModelsRequestDto {
    pub provider_id: String,
    /// 可选覆盖目录默认 baseUrl
    #[serde(default)]
    pub base_url: Option<String>,
    /// 表单内未保存的临时密钥；有值时优先于凭据库
    #[serde(default)]
    pub api_key: Option<String>,
}

/// 供应商返回的模型元数据；除 id 外均可缺省
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/ListedProviderModelDto.ts"
)]
pub struct ListedProviderModelDto {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    #[ts(type = "number | null")]
    pub context_window: Option<u64>,
    #[serde(default)]
    #[ts(type = "number | null")]
    pub max_output_tokens: Option<u64>,
    #[serde(default)]
    pub input_modalities: Option<Vec<String>>,
    #[serde(default)]
    pub effort_supported_levels: Option<Vec<String>>,
    #[serde(default)]
    pub effort_default_level: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/ListProviderModelsResultDto.ts"
)]
pub struct ListProviderModelsResultDto {
    pub models: Vec<ListedProviderModelDto>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_provider_dtos() {
        // 触发 ts-rs 写出绑定
        let _ = ListProviderModelsRequestDto {
            provider_id: "deepseek".into(),
            base_url: None,
            api_key: None,
        };
        let _ = ListedProviderModelDto {
            id: "x".into(),
            name: None,
            context_window: Some(1),
            max_output_tokens: None,
            input_modalities: None,
            effort_supported_levels: None,
            effort_default_level: None,
        };
        let _ = ListProviderModelsResultDto { models: vec![] };
    }
}
