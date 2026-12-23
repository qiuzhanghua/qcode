//! 主界面凭证检查：打开 qcode / 切 provider / 切对话时，确认当前选中的
//! provider 有可用的 API 密钥或 access token —— 缺了就在输入框位置弹卡片，
//! 并把用户领到「配置 API KEY」或「登录」的入口。
//!
//! 判定口径与内核一致（`config::resolve` 的 `auth_mode`）：`providers.<route>.oauth2`
//! 存在就是可配置 OAuth2 统一认证，`tj` 路由是太极内网，其余走 API 密钥。
//! 密钥有无走 `provider_registry::route_credential_state`，与设置页/模型菜单
//! 同一个口径；token 有效性读 `tj_auth.json` / `oauth2_auth.json`。

use std::path::{Path, PathBuf};

/// 凭证是 access token 而不是 API 密钥的两类认证。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokenKind {
    /// 太极内网（`tj` 路由，端点与客户端标识硬编码）。
    Tj,
    /// 可配置 OAuth2 统一认证（`providers.<route>.oauth2`）。
    OAuth2,
}

impl TokenKind {
    /// token 文件名；与 config.toml 同目录（设置页的登录按钮读的是同一份）。
    pub(crate) fn token_file(self) -> &'static str {
        match self {
            Self::Tj => "tj_auth.json",
            Self::OAuth2 => "oauth2_auth.json",
        }
    }
}

/// 凭证卡片的身份：哪条路由、显示什么名字、缺的是密钥还是 token。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AuthCard {
    pub(crate) provider: String,
    /// 展示用名字（`provider_display_label`：厂商名 / 套餐名 / route）。
    pub(crate) label: String,
    pub(crate) kind: AuthCardKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthCardKind {
    /// 缺 API 密钥：红标题，按钮「配置API KEY」/「关闭」。
    MissingKey,
    /// 太极内网 / OAuth2 的 token 无效：黄标题，按钮「登录」/「关闭」。
    InvalidToken(TokenKind),
}

/// 一次检查的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProviderAuth {
    /// 有可用凭证，或这条路由不需要凭证（keyless，如本地 Ollama）。
    Ready,
    /// 没有可用的 API 密钥：弹卡片。
    MissingKey(AuthCard),
    /// 没有 token（未登录）：弹卡片。
    MissingToken(AuthCard),
    /// token 已过期：先在后台刷新，刷新失败再弹卡片。
    ExpiredToken(AuthCard),
}

/// token 文件的三种状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenState {
    Missing,
    Expired,
    Valid,
}

/// 环境变量查找：生产路径读进程环境，测试喂假环境（同一条用例不该因为开发机
/// 导出了某个 key 而变绿，这条教训见 CHANGELOG 0.23.2）。
pub(crate) fn process_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// 当前 Unix 秒（token 过期判定用）。
pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// token 文件的位置：与 config.toml 同目录。
pub(crate) fn token_store_path(config_path: &Path, kind: TokenKind) -> PathBuf {
    config_path
        .parent()
        .unwrap_or(Path::new("."))
        .join(kind.token_file())
}

/// 判断 `provider` 当前的凭证状态。
///
/// 配置读不到、或 provider 不在 `providers` 里（模型菜单的兜底组、命令行传入
/// 的名字）时返回 [`ProviderAuth::Ready`]：无从判断就不打扰用户。
pub(crate) fn check_provider_auth(
    config_path: &Path,
    provider: &str,
    env: &dyn Fn(&str) -> Option<String>,
    now: u64,
) -> ProviderAuth {
    let Ok(config) = qcode_kernel::config::load(config_path) else {
        return ProviderAuth::Ready;
    };
    let Some(profile) = config.providers.get(provider) else {
        return ProviderAuth::Ready;
    };
    let label = qcode_kernel::config::provider_display_label(provider);
    // 与 `resolve` 的 auth_mode 同序：oauth2 配置优先于 tj 路由判定。
    let token_kind = if profile.oauth2.is_some() {
        Some(TokenKind::OAuth2)
    } else if qcode_kernel::providers::tj::is_tj_route(provider) {
        Some(TokenKind::Tj)
    } else {
        None
    };
    match token_kind {
        Some(kind) => {
            let card = AuthCard {
                provider: provider.to_string(),
                label,
                kind: AuthCardKind::InvalidToken(kind),
            };
            match token_state(config_path, kind, now) {
                TokenState::Valid => ProviderAuth::Ready,
                TokenState::Missing => ProviderAuth::MissingToken(card),
                TokenState::Expired => ProviderAuth::ExpiredToken(card),
            }
        }
        None => {
            match qcode_kernel::provider_registry::route_credential_state(&config, provider, env) {
                // Configured：env 已导出，或配了读钥匙串的命令；Keyless：这条路由
                // 不需要密钥（本地 Ollama 一类）。
                qcode_kernel::provider_registry::CredentialState::Configured
                | qcode_kernel::provider_registry::CredentialState::Keyless => ProviderAuth::Ready,
                qcode_kernel::provider_registry::CredentialState::Missing => {
                    ProviderAuth::MissingKey(AuthCard {
                        provider: provider.to_string(),
                        label,
                        kind: AuthCardKind::MissingKey,
                    })
                }
            }
        }
    }
}

/// 读 token 文件判定有效性。读不出来（权限、坏 JSON）按「没有 token」处理：
/// 让用户重新登录，而不是把一条无法使用的凭证当有效。
fn token_state(config_path: &Path, kind: TokenKind, now: u64) -> TokenState {
    let store = qcode_providers::TjTokenStore::new(token_store_path(config_path, kind));
    let Ok(tokens) = store.load() else {
        return TokenState::Missing;
    };
    if tokens.access_token.is_empty() {
        return TokenState::Missing;
    }
    if tokens.is_valid(now) {
        TokenState::Valid
    } else {
        TokenState::Expired
    }
}

/// 某条 OAuth2 路由的端点与客户端标识（含已解析的客户端密钥）。
///
/// `env` 是客户端密钥的来源之一（`client_secret_env`），与登录按钮用同一份
/// 解析；没有 `oauth2` 配置节时报「请先填写」。
pub(crate) fn oauth2_settings(
    config_path: &Path,
    provider: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<qcode_providers::OAuth2AuthSettings, String> {
    let config = qcode_kernel::config::load(config_path).map_err(|error| error.to_string())?;
    let oauth2 = config
        .providers
        .get(provider)
        .and_then(|profile| profile.oauth2.clone())
        .ok_or_else(|| qcode_i18n::tr("gui.setup.editor.oauth2_incomplete").to_string())?;
    let secret = qcode_kernel::config::oauth2_client_secret(provider, &oauth2, env)
        .map_err(|error| error.to_string())?;
    Ok(qcode_kernel::providers::oauth2::oauth2_settings(
        &oauth2, secret,
    ))
}

/// 在后台刷新一个过期的 token（不打开登录页）。阻塞调用，GUI 应在 worker
/// 线程执行；`Err` = 刷新失败，界面据此弹卡片让用户手动登录。
pub(crate) fn refresh_token(
    config_path: &Path,
    provider: &str,
    kind: TokenKind,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let store_path = token_store_path(config_path, kind);
    match kind {
        TokenKind::Tj => qcode_kernel::providers::tj::refresh(&store_path),
        TokenKind::OAuth2 => {
            let settings = oauth2_settings(config_path, provider, env)?;
            qcode_kernel::providers::oauth2::refresh(&store_path, settings)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_config(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("config.toml");
        std::fs::write(&path, body).expect("write config");
        path
    }

    fn write_tokens(path: &Path, access_token: &str, refresh_token: &str, expires_at: u64) {
        let body = serde_json::json!({
            "access_token": access_token,
            "refresh_token": refresh_token,
            "expires_at": expires_at,
        });
        std::fs::write(path, body.to_string()).expect("write token store");
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    const DEEPSEEK: &str = "[providers.deepseek]\n\
        base_url = \"https://api.deepseek.com/v1\"\n\
        api_key_env = \"DEEPSEEK_API_KEY\"\n";

    /// 本地 keyless 端点（Ollama）不需要密钥，任何时候都不弹卡。
    #[test]
    fn a_keyless_route_never_pop_s_a_card() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = write_config(dir.path(), "[providers.ollama]\n");
        assert_eq!(
            check_provider_auth(&config, "ollama", &no_env, 1_000),
            ProviderAuth::Ready
        );
    }

    /// 走 API 密钥的路由没导出密钥 → 弹红标题卡（按钮是「配置API KEY」）。
    #[test]
    fn a_missing_key_pops_the_red_card() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = write_config(dir.path(), DEEPSEEK);
        let ProviderAuth::MissingKey(card) = check_provider_auth(&config, "deepseek", &no_env, 0)
        else {
            panic!("a missing key must ask for the card");
        };
        assert_eq!(card.provider, "deepseek");
        assert_eq!(card.kind, AuthCardKind::MissingKey);
    }

    /// 环境变量已导出 → 有密钥，不弹卡。
    #[test]
    fn an_exported_key_is_ready() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = write_config(dir.path(), DEEPSEEK);
        let env = |key: &str| (key == "DEEPSEEK_API_KEY").then(|| "sk-test".to_string());
        assert_eq!(
            check_provider_auth(&config, "deepseek", &env, 0),
            ProviderAuth::Ready
        );
    }

    /// 配了 `api_key_command`（密钥在钥匙串里）就算有密钥：不在检查里运行那条
    /// 命令，与设置页「存入钥匙串」之后的状态一致。
    #[test]
    fn a_key_command_counts_as_configured() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = write_config(
            dir.path(),
            "[providers.deepseek]\n\
             api_key_env = \"DEEPSEEK_API_KEY\"\n\
             api_key_command = [\"secret-tool\", \"lookup\"]\n",
        );
        assert_eq!(
            check_provider_auth(&config, "deepseek", &no_env, 0),
            ProviderAuth::Ready
        );
    }

    /// 太极内网没有 token → 弹黄标题卡，登录按钮走太极的文案（TokenKind::Tj）。
    #[test]
    fn a_missing_tj_token_pops_the_yellow_card() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = write_config(dir.path(), "[providers.tj]\n");
        let ProviderAuth::MissingToken(card) = check_provider_auth(&config, "tj", &no_env, 1_000)
        else {
            panic!("a missing token must ask for the card");
        };
        assert_eq!(card.kind, AuthCardKind::InvalidToken(TokenKind::Tj));
    }

    /// token 已过期 → 先刷新（`ExpiredToken`），不是直接弹卡。
    #[test]
    fn an_expired_tj_token_asks_for_a_refresh() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = write_config(dir.path(), "[providers.tj]\n");
        write_tokens(&dir.path().join("tj_auth.json"), "access", "refresh", 1_000);
        let ProviderAuth::ExpiredToken(card) = check_provider_auth(&config, "tj", &no_env, 2_000)
        else {
            panic!("an expired token must be refreshed first");
        };
        assert_eq!(card.kind, AuthCardKind::InvalidToken(TokenKind::Tj));
    }

    /// 未过期的 token → 不弹卡；`expires_at = 0`（未知）同样按有效处理。
    #[test]
    fn a_valid_tj_token_is_ready() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = write_config(dir.path(), "[providers.tj]\n");
        let store = dir.path().join("tj_auth.json");
        write_tokens(&store, "access", "refresh", 9_999);
        assert_eq!(
            check_provider_auth(&config, "tj", &no_env, 1_000),
            ProviderAuth::Ready
        );
        write_tokens(&store, "access", "refresh", 0);
        assert_eq!(
            check_provider_auth(&config, "tj", &no_env, 1_000),
            ProviderAuth::Ready
        );
    }

    /// 可配置 OAuth2 读的是 `oauth2_auth.json`，不是太极的 `tj_auth.json`：两份
    /// 存储的路径不能串。
    #[test]
    fn an_oauth2_route_reads_its_own_token_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = write_config(
            dir.path(),
            "[providers.oauth2]\n\
             [providers.oauth2.oauth2]\n\
             mode = \"pkce\"\n\
             client_id = \"qcode\"\n\
             auth_url = \"https://auth.example.com/auth\"\n\
             token_url = \"https://auth.example.com/token\"\n",
        );
        // 太极的 token 文件里有一份有效 token，OAuth2 的一份都没有：结论必须是
        // 「OAuth2 未登录」，否则两条路由的登录态会互相冒充。
        write_tokens(&dir.path().join("tj_auth.json"), "access", "refresh", 9_999);
        let ProviderAuth::MissingToken(card) =
            check_provider_auth(&config, "oauth2", &no_env, 1_000)
        else {
            panic!("the OAuth2 token file is the empty one");
        };
        assert_eq!(card.kind, AuthCardKind::InvalidToken(TokenKind::OAuth2));
        // 换上 OAuth2 自己的有效 token 之后不再弹卡。
        write_tokens(
            &dir.path().join("oauth2_auth.json"),
            "access",
            "refresh",
            9_999,
        );
        assert_eq!(
            check_provider_auth(&config, "oauth2", &no_env, 1_000),
            ProviderAuth::Ready
        );
    }

    /// 配置里没有这条 route（模型菜单兜底组 / 命令行传入）：不判断、不弹卡。
    #[test]
    fn an_unknown_route_is_ready() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = write_config(dir.path(), DEEPSEEK);
        assert_eq!(
            check_provider_auth(&config, "restored-route", &no_env, 0),
            ProviderAuth::Ready
        );
    }

    /// token 文件与 config.toml 同目录（设置页登录按钮写的是同一份）。
    #[test]
    fn the_token_file_sits_next_to_the_config() {
        let path = Path::new("/home/user/.config/qcode/config.toml");
        assert_eq!(
            token_store_path(path, TokenKind::Tj),
            PathBuf::from("/home/user/.config/qcode/tj_auth.json")
        );
        assert_eq!(
            token_store_path(path, TokenKind::OAuth2),
            PathBuf::from("/home/user/.config/qcode/oauth2_auth.json")
        );
    }
}
