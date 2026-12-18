use std::time::Duration;

use reqwest::Client;

/// 构建共享 reqwest 客户端：rustls 免 OpenSSL 依赖，统一超时与 UA
pub fn build_http_client() -> Result<Client, reqwest::Error> {
    Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("zero-one/0.1")
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// 出站请求都应带统一 UA，便于对端识别与排查
    #[tokio::test]
    async fn sends_unified_user_agent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/ping"))
            .and(header("user-agent", "zero-one/0.1"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;

        let client = build_http_client().unwrap();
        let response = client
            .get(format!("{}/ping", server.uri()))
            .send()
            .await
            .unwrap();

        assert!(response.status().is_success());
    }
}
