//! 供应商 API Key：读写系统凭据库；不对前端暴露 get。

use crate::error::{AppError, AppResult};

/// 凭据库 service 名（ASCII，跨平台稳定）
const SERVICE_NAME: &str = "zero-one";

fn entry(provider_id: &str) -> AppResult<keyring::Entry> {
    let id = provider_id.trim();
    if id.is_empty() {
        return Err(AppError::InvalidArgument("供应商 id 不能为空".into()));
    }
    keyring::Entry::new(SERVICE_NAME, id)
        .map_err(|err| AppError::Secret(format!("无法访问系统凭据库: {err}")))
}

/// 写入或覆盖 API Key
pub fn set_provider_secret(provider_id: &str, secret: &str) -> AppResult<()> {
    let value = secret.trim();
    if value.is_empty() {
        return Err(AppError::InvalidArgument("API 密钥不能为空".into()));
    }
    entry(provider_id)?
        .set_password(value)
        .map_err(|err| AppError::Secret(format!("保存 API 密钥失败: {err}")))
}

/// 是否已配置密钥（不回传明文）
pub fn has_provider_secret(provider_id: &str) -> AppResult<bool> {
    match entry(provider_id)?.get_password() {
        Ok(password) => Ok(!password.is_empty()),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(err) => Err(AppError::Secret(format!("读取凭据状态失败: {err}"))),
    }
}

/// 删除密钥；不存在时视为成功
pub fn delete_provider_secret(provider_id: &str) -> AppResult<()> {
    match entry(provider_id)?.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(err) => Err(AppError::Secret(format!("删除 API 密钥失败: {err}"))),
    }
}

/// 仅供服务层代发请求；不经 IPC 暴露给前端
pub(crate) fn get_provider_secret(provider_id: &str) -> AppResult<String> {
    match entry(provider_id)?.get_password() {
        Ok(password) if !password.is_empty() => Ok(password),
        Ok(_) | Err(keyring::Error::NoEntry) => {
            Err(AppError::Secret("未配置 API 密钥，请先在设置中填写".into()))
        }
        Err(err) => Err(AppError::Secret(format!("读取 API 密钥失败: {err}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 校验在访问凭据库之前返回，这些用例不会读写系统凭据
    fn assert_invalid(result: AppResult<impl std::fmt::Debug>) {
        assert!(
            matches!(result, Err(AppError::InvalidArgument(_))),
            "{result:?}"
        );
    }

    #[test]
    fn rejects_blank_secret() {
        assert_invalid(set_provider_secret("deepseek", "   "));
    }

    #[test]
    fn rejects_blank_provider_id() {
        assert_invalid(set_provider_secret("  ", "sk-test"));
        assert_invalid(has_provider_secret(""));
        assert_invalid(delete_provider_secret(" "));
        assert_invalid(get_provider_secret("\t"));
    }
}
