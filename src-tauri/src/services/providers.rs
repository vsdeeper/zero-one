//! 模型供应商：列可用模型（密钥由凭据库读取后由本层代发）。

use reqwest::Client;
use serde::Deserialize;

use crate::dto::providers::{
    ListProviderModelsResultDto, ListedProviderModelDto, ProviderCatalogItemDto,
};
use crate::error::{AppError, AppResult};
use crate::services::secrets;

/// 内置供应商：默认请求地址与能力的唯一来源，前端目录由此生成
struct ProviderSpec {
    id: &'static str,
    label: &'static str,
    default_base_url: &'static str,
    supports_list_models: bool,
}

const PROVIDERS: &[ProviderSpec] = &[ProviderSpec {
    id: "deepseek",
    label: "DeepSeek API",
    default_base_url: "https://api.deepseek.com",
    supports_list_models: true,
}];

fn find_provider(id: &str) -> Option<&'static ProviderSpec> {
    PROVIDERS.iter().find(|provider| provider.id == id)
}

/// 前端展示用的供应商目录，不含请求地址
pub fn catalog_items() -> Vec<ProviderCatalogItemDto> {
    PROVIDERS
        .iter()
        .map(|provider| ProviderCatalogItemDto {
            id: provider.id.to_string(),
            label: provider.label.to_string(),
            supports_list_models: provider.supports_list_models,
        })
        .collect()
}

/// 解析供应商请求地址：显式给出时用它（目前只有测试指向本地 mock），否则取目录默认地址
pub fn resolve_base_url(provider_id: &str, override_url: Option<&str>) -> AppResult<String> {
    if let Some(url) = override_url.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(url.trim_end_matches('/').to_string());
    }
    find_provider(provider_id)
        .map(|provider| provider.default_base_url.to_string())
        .ok_or_else(|| AppError::InvalidArgument(format!("暂不支持供应商 {provider_id}")))
}

#[derive(Debug, Deserialize)]
struct UpstreamModelsResponse {
    data: Vec<UpstreamModel>,
}

#[derive(Debug, Deserialize)]
struct UpstreamModel {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    context_window: Option<u64>,
    #[serde(default)]
    max_output_tokens: Option<u64>,
    #[serde(default)]
    input_modalities: Option<Vec<String>>,
    #[serde(default)]
    effort: Option<UpstreamEffort>,
}

#[derive(Debug, Deserialize)]
struct UpstreamEffort {
    supported_levels: Vec<String>,
    #[serde(default)]
    default_level: Option<String>,
}

/// 请求供应商 `/models`：优先用临时 api_key，否则读凭据库
pub async fn list_provider_models(
    http: &Client,
    provider_id: &str,
    base_url: Option<&str>,
    api_key: Option<&str>,
) -> AppResult<ListProviderModelsResultDto> {
    let id = provider_id.trim();
    if id.is_empty() {
        return Err(AppError::InvalidArgument("供应商 id 不能为空".into()));
    }
    if !find_provider(id).is_some_and(|provider| provider.supports_list_models) {
        return Err(AppError::InvalidArgument(format!(
            "暂不支持列出供应商 {id} 的模型"
        )));
    }

    let secret = match api_key.map(str::trim).filter(|s| !s.is_empty()) {
        Some(key) => key.to_string(),
        None => secrets::get_provider_secret(id)?,
    };
    let base = resolve_base_url(id, base_url)?;
    let url = format!("{base}/models");

    let response = http
        .get(&url)
        .bearer_auth(&secret)
        .send()
        .await
        .map_err(AppError::from)?;

    let status = response.status();
    let body = response.text().await.map_err(AppError::from)?;
    if !status.is_success() {
        return Err(AppError::Config(format!("列模型失败 ({status}): {body}")));
    }

    Ok(ListProviderModelsResultDto {
        models: parse_models(&body)?,
    })
}

/// 解析上游 `/models` 响应体，映射为跨 IPC 的模型 DTO
fn parse_models(body: &str) -> AppResult<Vec<ListedProviderModelDto>> {
    let parsed: UpstreamModelsResponse = serde_json::from_str(body)
        .map_err(|err| AppError::Config(format!("解析模型列表失败: {err}")))?;

    Ok(parsed
        .data
        .into_iter()
        .map(|item| ListedProviderModelDto {
            id: item.id,
            name: item.name,
            context_window: item.context_window,
            max_output_tokens: item.max_output_tokens,
            input_modalities: item.input_modalities,
            effort_supported_levels: item.effort.as_ref().map(|e| e.supported_levels.clone()),
            effort_default_level: item.effort.and_then(|e| e.default_level),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn base_url_override_is_trimmed() {
        let url = resolve_base_url("deepseek", Some("  https://proxy.example.com/v1/  ")).unwrap();
        assert_eq!(url, "https://proxy.example.com/v1");
    }

    #[test]
    fn blank_base_url_falls_back_to_default() {
        let url = resolve_base_url("deepseek", Some("   ")).unwrap();
        assert_eq!(url, "https://api.deepseek.com");
        let url = resolve_base_url("deepseek", None).unwrap();
        assert_eq!(url, "https://api.deepseek.com");
    }

    #[test]
    fn unknown_provider_without_override_is_rejected() {
        let err = resolve_base_url("openai", None).unwrap_err();
        assert!(matches!(err, AppError::InvalidArgument(ref msg) if msg.contains("openai")));
    }

    /// 供应商目录以 Rust 为唯一来源：随 cargo test 生成到前端，CI 校验无漂移
    #[test]
    fn export_provider_catalog() {
        let json = serde_json::to_string(&catalog_items()).unwrap();
        let body = format!(
            "import type {{ ProviderCatalogItemDto }} from '@/lib/api/bindings/ProviderCatalogItemDto';\n\n\
             export const PROVIDER_CATALOG: ProviderCatalogItemDto[] = {json};\n"
        );
        crate::codegen::write_generated_constants("providerCatalog.ts", &body);
    }

    #[test]
    fn parses_full_and_minimal_models() {
        let body = r#"{"data":[
            {"id":"deepseek-chat","name":"Chat","context_window":65536,"max_output_tokens":8192,
             "input_modalities":["text"],"effort":{"supported_levels":["low","high"],"default_level":"high"},
             "object":"model"},
            {"id":"deepseek-reasoner"}
        ]}"#;
        let models = parse_models(body).unwrap();

        assert_eq!(models.len(), 2);
        let full = &models[0];
        assert_eq!(full.id, "deepseek-chat");
        assert_eq!(full.name.as_deref(), Some("Chat"));
        assert_eq!(full.context_window, Some(65536));
        assert_eq!(full.max_output_tokens, Some(8192));
        assert_eq!(full.input_modalities, Some(vec!["text".to_string()]));
        assert_eq!(
            full.effort_supported_levels,
            Some(vec!["low".to_string(), "high".to_string()])
        );
        assert_eq!(full.effort_default_level.as_deref(), Some("high"));

        let minimal = &models[1];
        assert_eq!(minimal.id, "deepseek-reasoner");
        assert!(minimal.name.is_none());
        assert!(minimal.effort_supported_levels.is_none());
        assert!(minimal.effort_default_level.is_none());
    }

    #[test]
    fn rejects_malformed_body() {
        let err = parse_models(r#"{"models":[]}"#).unwrap_err();
        assert!(matches!(err, AppError::Config(ref msg) if msg.contains("解析模型列表失败")));
    }

    #[tokio::test]
    async fn rejects_blank_and_unsupported_provider() {
        let http = Client::new();
        let blank = list_provider_models(&http, "  ", None, Some("sk-test")).await;
        assert!(matches!(blank, Err(AppError::InvalidArgument(_))));

        let unsupported = list_provider_models(&http, "openai", None, Some("sk-test")).await;
        assert!(
            matches!(unsupported, Err(AppError::InvalidArgument(ref msg)) if msg.contains("openai"))
        );
    }

    #[tokio::test]
    async fn requests_models_with_temporary_key() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .and(header("authorization", "Bearer sk-temp"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(r#"{"data":[{"id":"deepseek-chat"}]}"#),
            )
            .expect(1)
            .mount(&server)
            .await;

        let base = format!("{}/", server.uri());
        let result =
            list_provider_models(&Client::new(), " deepseek ", Some(&base), Some(" sk-temp "))
                .await
                .unwrap();

        assert_eq!(result.models.len(), 1);
        assert_eq!(result.models[0].id, "deepseek-chat");
    }

    #[tokio::test]
    async fn surfaces_upstream_error_status() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .respond_with(ResponseTemplate::new(401).set_body_string("invalid api key"))
            .mount(&server)
            .await;

        let err = list_provider_models(
            &Client::new(),
            "deepseek",
            Some(&server.uri()),
            Some("sk-bad"),
        )
        .await
        .unwrap_err();

        assert!(
            matches!(err, AppError::Config(ref msg) if msg.contains("401") && msg.contains("invalid api key"))
        );
    }
}
