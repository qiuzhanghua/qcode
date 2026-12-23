//! 主界面凭证卡片的生命周期：何时检查、后台刷新过期的 token、关卡片、
//! 以及「配置API KEY」弹窗的两条动作（打开 / 存入钥匙串）。
//!
//! 判定本身在 [`crate::auth`]：这里只负责把它接到窗口状态上，并保证检查出现
//! 在三个时机——打开 qcode（`run.rs`）、切 provider（`switch_model`）、切对话
//! （`resume`）——以及设置保存后引擎重建（`apply_rebuild`）。

use super::*;
use crate::auth::{AuthCard, AuthCardKind, ProviderAuth, TokenKind};

impl Shell {
    /// 检查当前选中 provider 的凭证：
    /// - 走 API 密钥的 provider 缺密钥 → 弹卡片（红标题）；
    /// - 太极内网 / OAuth2 没有 token → 弹卡片（黄标题）；
    /// - token 已过期 → 先在后台线程刷新，刷新失败再弹卡片。
    pub(crate) fn check_provider_auth(&mut self, cx: &mut Context<Self>) {
        let provider = self.ui.app.status.provider.clone();
        let checked = crate::auth::check_provider_auth(
            &self.config_path,
            &provider,
            &crate::auth::process_env,
            crate::auth::now_secs(),
        );
        match checked {
            ProviderAuth::Ready => self.auth_card = None,
            ProviderAuth::MissingKey(card) | ProviderAuth::MissingToken(card) => {
                self.auth_card = Some(card);
            }
            ProviderAuth::ExpiredToken(card) => {
                // 过期不立刻弹卡：能自动刷新就不打扰用户，刷新失败才弹。
                self.auth_card = None;
                self.refresh_expired_token(card, cx);
            }
        }
        cx.notify();
    }

    /// 后台刷新一个过期的 token（不打开登录页）。reqwest 需要 tokio reactor
    /// （GPUI executor 不是），所以刷新在 worker 线程跑，结果经 channel 回报、
    /// 前台轮询——与两个登录按钮同款模式。失败（没有 refresh_token 或被拒）
    /// 才把卡片弹出来，让用户点「登录」。
    fn refresh_expired_token(&mut self, card: AuthCard, cx: &mut Context<Self>) {
        if self.auth_refresh_pending {
            return;
        }
        let AuthCardKind::InvalidToken(kind) = card.kind else {
            return;
        };
        let config_path = self.config_path.clone();
        let provider = card.provider.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = crate::auth::refresh_token(
                &config_path,
                &provider,
                kind,
                &crate::auth::process_env,
            );
            let _ = tx.send(result);
        });
        self.auth_refresh_rx = Some(rx);
        self.auth_refresh_pending = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                // 每一轮都要一份自己的卡片：刷新失败时写回界面的是它。
                let failed = card.clone();
                let done = this.update(cx, move |shell, cx| {
                    let received = shell.auth_refresh_rx.as_ref().map(|rx| rx.try_recv());
                    match received {
                        Some(Ok(Ok(()))) => {
                            shell.auth_refresh_rx = None;
                            shell.auth_refresh_pending = false;
                            shell.auth_card = None;
                            cx.notify();
                            true
                        }
                        Some(Ok(Err(_))) => {
                            shell.auth_refresh_rx = None;
                            shell.auth_refresh_pending = false;
                            shell.auth_card = Some(failed);
                            cx.notify();
                            true
                        }
                        Some(Err(std::sync::mpsc::TryRecvError::Empty)) => false,
                        Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                            shell.auth_refresh_rx = None;
                            shell.auth_refresh_pending = false;
                            shell.auth_card = Some(failed);
                            cx.notify();
                            true
                        }
                        None => true,
                    }
                });
                match done {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        })
        .detach();
    }

    /// 卡片上的「关闭」：收起卡片。下一次切 provider / 切对话 / 重开会再检查。
    pub(crate) fn dismiss_auth_card(&mut self, cx: &mut Context<Self>) {
        self.auth_card = None;
        cx.notify();
    }

    /// 卡片上的「太极内网登录」：收起卡片后走既有的登录流程（先刷新、失败再
    /// 走完整授权码）；登录失败的原因由那条 401 横幅给出。
    pub(crate) fn auth_card_tj_login(&mut self, cx: &mut Context<Self>) {
        self.auth_card = None;
        self.tj_login(cx);
    }

    /// 卡片上的「OAuth2 登录」：同上，走 OAuth2 的登录流程。
    pub(crate) fn auth_card_oauth2_login(&mut self, cx: &mut Context<Self>) {
        self.auth_card = None;
        self.oauth2_login(cx);
    }

    /// 卡片上的「配置API KEY」：弹出输入密钥的弹窗。
    pub(crate) fn open_auth_key_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.auth_card.clone() else {
            return;
        };
        if card.kind != AuthCardKind::MissingKey {
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(qcode_i18n::tr("ui.field.api_key").to_string())
        });
        self.auth_key_dialog = Some(AuthKeyDialog {
            provider: card.provider,
            label: card.label,
            input,
            error: None,
        });
        cx.notify();
    }

    pub(crate) fn close_auth_key_dialog(&mut self, cx: &mut Context<Self>) {
        self.auth_key_dialog = None;
        cx.notify();
    }

    /// 弹窗里的「存入钥匙串」：与设置页 provider 编辑框同一条路径——密钥写进
    /// 系统凭据库，config.toml 只落读取命令 [`set_provider_key_command`]；
    /// 存成功就关弹窗、清掉卡片并重新检查一次（`api_key_command` 已是密钥来源）。
    pub(crate) fn store_auth_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.auth_key_dialog.as_ref() else {
            return;
        };
        let provider = dialog.provider.clone();
        let input = dialog.input.clone();
        let key = input.read(cx).value().trim().to_string();
        if key.is_empty() {
            if let Some(dialog) = self.auth_key_dialog.as_mut() {
                dialog.error = Some(qcode_i18n::tr("gui.setup.keychain.empty").to_string());
            }
            cx.notify();
            return;
        }
        let outcome = crate::setup::keychain_store(&provider, &key).and_then(|argv| {
            qcode_kernel::config_edit::set_provider_key_command(&self.config_path, &provider, &argv)
                .map_err(|error| {
                    qcode_i18n::trp(
                        "gui.setup.save_error.write_failed",
                        &["config.toml", error.to_string().as_str()],
                    )
                    .to_string()
                })
        });
        match outcome {
            Ok(()) => {
                self.auth_key_dialog = None;
                // 密钥不在界面上留痕：输入框随弹窗一起丢掉，这里再清一次底。
                input.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    cx.notify();
                });
                self.set_notice(
                    qcode_i18n::trp("gui.setup.keychain.saved", &[provider.as_str()]).to_string(),
                    true,
                    cx,
                );
                self.check_provider_auth(cx);
            }
            Err(error) => {
                if let Some(dialog) = self.auth_key_dialog.as_mut() {
                    dialog.error = Some(error);
                }
            }
        }
        cx.notify();
    }
}

/// 卡片上的登录按钮文案：两类认证的按钮文字不同（太极内网登录 / OAuth2 登录），
/// 进行中也各有一句。
pub(crate) fn login_button_label(kind: TokenKind, pending: bool) -> String {
    match (kind, pending) {
        (TokenKind::Tj, false) => qcode_i18n::tr("gui.main.tj_login").to_string(),
        (TokenKind::Tj, true) => qcode_i18n::tr("gui.main.tj_login_pending").to_string(),
        (TokenKind::OAuth2, false) => qcode_i18n::tr("gui.main.oauth2_login").to_string(),
        (TokenKind::OAuth2, true) => qcode_i18n::tr("gui.main.oauth2_login_pending").to_string(),
    }
}
