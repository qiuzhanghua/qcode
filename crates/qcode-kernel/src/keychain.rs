//! macOS 登录钥匙串：进程内访问，以及把 `security` 命令形态接到这条路上。
//!
//! 读钥匙串在本仓库有两条路，弹窗行为完全不同：
//!
//! * `/usr/bin/security find-generic-password -w -s <svc> -a <acct>` ——
//!   `api_key_command` 存的就是这一条。写入方是 `qc`（Security framework），
//!   读回方是 `security`（**另一个程序**），条目 ACL 不认它，macOS 就弹
//!   「security 想要使用你储存在钥匙串的 … 中的机密信息」等人输密码；而
//!   `config::resolve` 每次装配（启动 / 配置变更 / 切模型）都会跑一次，
//!   于是**每次启动都弹一次**，没人点还白等 60 秒超时。
//! * 进程内 `SecKeychainFindGenericPassword` —— 读回方就是创建条目的那个 app，
//!   ACL 直接放行：不弹框、不 spawn、不超时。
//!
//! 所以 [`read_from_security_argv`] 把 canonical 的 `security` 形态改走第二条
//! 路，只有它不是这个形态（用户自己写了别的命令）时才交给 [`key_from_command`]
//! 去 spawn。`key_from_command` 是那个调用的入口。

#[cfg(target_os = "macos")]
pub mod macos {
    //! Security framework 的最小封装。`security` CLI 只能把密码当参数传
    //!（`-w <key>`），那会漏进 `ps`；C API 没这个限制，所以写入走这里。

    use std::ffi::{c_char, c_void};

    const ERR_SEC_SUCCESS: i32 = 0;
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SecKeychainCopyDefault(keychain: *mut *mut c_void) -> i32;
        fn SecKeychainAddGenericPassword(
            keychain: *const c_void,
            service_name_length: u32,
            service_name: *const c_char,
            account_name_length: u32,
            account_name: *const c_char,
            password_length: u32,
            password_data: *const c_void,
            item_ref: *mut *mut c_void,
        ) -> i32;
        fn SecKeychainFindGenericPassword(
            keychain_or_array: *const c_void,
            service_name_length: u32,
            service_name: *const c_char,
            account_name_length: u32,
            account_name: *const c_char,
            password_length: *mut u32,
            password_data: *mut *mut c_void,
            item_ref: *mut *mut c_void,
        ) -> i32;
        fn SecKeychainItemModifyAttributesAndData(
            item_ref: *mut c_void,
            attr_list: *const c_void,
            length: u32,
            data: *const c_void,
        ) -> i32;
        fn SecKeychainItemDelete(item_ref: *mut c_void) -> i32;
        fn SecKeychainItemFreeContent(attr_list: *const c_void, data: *mut c_void) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    fn len(value: &str) -> u32 {
        value.len() as u32
    }

    /// Stores (or overwrites) a generic password in the default keychain.
    /// On failure the `OSStatus` code is returned.
    pub fn store(service: &str, account: &str, secret: &str) -> Result<(), i32> {
        let status = unsafe {
            SecKeychainAddGenericPassword(
                std::ptr::null(),
                len(service),
                service.as_ptr().cast::<c_char>(),
                len(account),
                account.as_ptr().cast::<c_char>(),
                len(secret),
                secret.as_ptr().cast::<c_void>(),
                std::ptr::null_mut(),
            )
        };
        match status {
            ERR_SEC_SUCCESS => Ok(()),
            // `-U` on the CLI: overwrite the existing item instead of failing.
            ERR_SEC_DUPLICATE_ITEM => {
                let mut item: *mut c_void = std::ptr::null_mut();
                let status = unsafe {
                    SecKeychainFindGenericPassword(
                        std::ptr::null(),
                        len(service),
                        service.as_ptr().cast::<c_char>(),
                        len(account),
                        account.as_ptr().cast::<c_char>(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        &mut item,
                    )
                };
                if status != ERR_SEC_SUCCESS {
                    return Err(status);
                }
                let status = unsafe {
                    SecKeychainItemModifyAttributesAndData(
                        item,
                        std::ptr::null(),
                        len(secret),
                        secret.as_ptr().cast::<c_void>(),
                    )
                };
                unsafe { CFRelease(item) };
                if status == ERR_SEC_SUCCESS {
                    Ok(())
                } else {
                    Err(status)
                }
            }
            other => Err(other),
        }
    }

    /// Removes a generic password; a missing item counts as success.
    pub fn delete(service: &str, account: &str) -> Result<(), i32> {
        let mut item: *mut c_void = std::ptr::null_mut();
        let status = unsafe {
            SecKeychainFindGenericPassword(
                std::ptr::null(),
                len(service),
                service.as_ptr().cast::<c_char>(),
                len(account),
                account.as_ptr().cast::<c_char>(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut item,
            )
        };
        match status {
            ERR_SEC_SUCCESS => {
                let status = unsafe { SecKeychainItemDelete(item) };
                unsafe { CFRelease(item) };
                if status == ERR_SEC_SUCCESS {
                    Ok(())
                } else {
                    Err(status)
                }
            }
            ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            other => Err(other),
        }
    }

    /// Whether a generic password exists; used to restore `api_key_command`
    /// when a provider is re-added after its config section was deleted.
    pub fn find(service: &str, account: &str) -> Result<(), i32> {
        let status = unsafe {
            SecKeychainFindGenericPassword(
                std::ptr::null(),
                len(service),
                service.as_ptr().cast::<c_char>(),
                len(account),
                account.as_ptr().cast::<c_char>(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        match status {
            ERR_SEC_SUCCESS => Ok(()),
            ERR_SEC_ITEM_NOT_FOUND => Err(status),
            other => Err(other),
        }
    }

    /// Reads a generic password's secret back in this very process.
    ///
    /// 这是不弹框的那条读法：条目由本 app 创建，ACL 认它。取不到时返回
    /// `OSStatus`（`-25300` = 没有这条）。
    pub fn read(service: &str, account: &str) -> Result<String, i32> {
        use std::slice;

        let mut length: u32 = 0;
        let mut data: *mut c_void = std::ptr::null_mut();
        let status = unsafe {
            SecKeychainFindGenericPassword(
                std::ptr::null(),
                len(service),
                service.as_ptr().cast::<c_char>(),
                len(account),
                account.as_ptr().cast::<c_char>(),
                &mut length,
                &mut data,
                std::ptr::null_mut(),
            )
        };
        if status != ERR_SEC_SUCCESS {
            return Err(status);
        }
        // SAFETY: a successful find hands back `length` bytes we own until
        // `SecKeychainItemFreeContent`; the text is copied out before that.
        let bytes = unsafe { slice::from_raw_parts(data.cast::<u8>(), length as usize) };
        let text = String::from_utf8_lossy(bytes).into_owned();
        unsafe {
            SecKeychainItemFreeContent(std::ptr::null(), data);
        }
        Ok(text)
    }

    /// Whether the process can reach a default keychain at all; headless or
    /// locked sessions cannot, and callers should then fall back to an
    /// environment variable instead of blaming the key.
    pub fn available() -> bool {
        let mut keychain: *mut c_void = std::ptr::null_mut();
        let status = unsafe { SecKeychainCopyDefault(&mut keychain) };
        if !keychain.is_null() {
            unsafe { CFRelease(keychain) };
        }
        status == ERR_SEC_SUCCESS
    }

    /// Human-readable name for the status codes we expect to see.
    pub fn describe(status: i32) -> String {
        match status {
            -25293 => "errSecAuthFailed".to_string(),
            -25294 => "errSecNoSuchKeychain".to_string(),
            ERR_SEC_DUPLICATE_ITEM => "errSecDuplicateItem".to_string(),
            ERR_SEC_ITEM_NOT_FOUND => "errSecItemNotFound".to_string(),
            -25308 => "errSecInteractionNotAllowed".to_string(),
            other => format!("OSStatus {other}"),
        }
    }
}

/// Reads a key in-process when `argv` is the canonical macOS keychain read.
///
/// 认的是 `["security", "find-generic-password", …, "-w", …, "-s", <svc>, …,
/// "-a", <acct>]`（顺序不限，就是设置页写进 `api_key_command` 的那条，也是
/// `qc doctor` 建议的那条）。`None` 表示不是这个形态 —— 调用方照旧 spawn。
///
/// 命中时读失败也返回结果而不是 `None`：同一个条目 spawn `security` 只会拿到
/// 同一个 `OSStatus`，还要等一次 60 秒超时。
#[cfg(target_os = "macos")]
pub fn read_from_security_argv(argv: &[String]) -> Option<Result<String, String>> {
    let (service, account) = security_read_target(argv)?;
    Some(match macos::read(&service, &account) {
        Ok(secret) => Ok(secret.trim().to_string()),
        Err(status) => Err(macos::describe(status)),
    })
}

/// 非 macOS 平台没有这条路。
#[cfg(not(target_os = "macos"))]
pub fn read_from_security_argv(_argv: &[String]) -> Option<Result<String, String>> {
    None
}

/// 从 `security find-generic-password` 的 argv 里取出 `(service, account)`。
///
/// 只认这一种命令，而且必须带 `-w`（问的是密码本身）与 `-s` / `-a` 两个
/// 选择器 —— 少一个都不能拿 C API 顶替 CLI：读出来的东西会不一样。
///
/// 只有 macOS 有这条读法（别的平台的 `read_from_security_argv` 直接返回 `None`），
/// 所以函数与它的测试都跟着平台门控 —— 不门控的话 Linux / Windows 上它就是一段
/// 没被调用的死代码，CI 的 `-D warnings` 会当场把它判成错误。
#[cfg(target_os = "macos")]
pub(crate) fn security_read_target(argv: &[String]) -> Option<(String, String)> {
    let mut args = argv.iter();
    if args.next().map(String::as_str) != Some("security") {
        return None;
    }
    if args.next().map(String::as_str) != Some("find-generic-password") {
        return None;
    }
    let mut wants_password = false;
    let mut service = None;
    let mut account = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-w" => wants_password = true,
            "-s" => service = args.next().cloned(),
            "-a" => account = args.next().cloned(),
            other => {
                // 别的选择器（`-D`、`-j`、`-l`、`-c` …）会改变查找到的条目，
                // 顶替不了。
                let _ = other;
                return None;
            }
        }
    }
    if !wants_password {
        return None;
    }
    Some((service?, account?))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::security_read_target;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn the_canonical_read_command_is_recognised() {
        // 设置页写进 `api_key_command` 的那一条。
        let parsed = security_read_target(&argv(&[
            "security",
            "find-generic-password",
            "-w",
            "-s",
            "qcode",
            "-a",
            "deepseek",
        ]));
        assert_eq!(parsed, Some(("qcode".to_string(), "deepseek".to_string())));

        // `qc doctor` 建议的那一条把 `-a` 放在 `-s` 前面。
        let parsed = security_read_target(&argv(&[
            "security",
            "find-generic-password",
            "-w",
            "-a",
            "$USER",
            "-s",
            "qcode",
        ]));
        assert_eq!(parsed, Some(("qcode".to_string(), "$USER".to_string())));
    }

    /// The point of the whole module: the canonical `security` read is answered
    /// in-process, so `config::key_from_command` returns the key without macOS
    /// putting up the "security wants to use …" dialog.
    ///
    /// **Opt-in** (`QCODE_TEST_KEYCHAIN=1`): it writes a probe item into the
    /// developer's *real* login keychain, which makes the test depend on that
    /// machine's authorization session — a wedged `SecurityAgent` turns the
    /// write into a half-minute stall. Deleting the item on the way out keeps
    /// the keychain clean, but the write itself is not something `cargo test`
    /// should do unasked.
    #[test]
    fn the_canonical_security_read_is_answered_in_process() {
        use super::{macos, read_from_security_argv};

        if std::env::var_os("QCODE_TEST_KEYCHAIN").is_none() {
            eprintln!("skipping: set QCODE_TEST_KEYCHAIN=1 to touch the real login keychain");
            return;
        }
        if !macos::available() {
            eprintln!("skipping: this session has no default keychain");
            return;
        }
        let account = format!("test-{}", std::process::id());
        let secret = "sk-in-process-123";
        if let Err(status) = macos::store("qcode", &account, secret) {
            eprintln!(
                "skipping: keychain unavailable ({})",
                macos::describe(status)
            );
            return;
        }

        let argv: Vec<String> = [
            "security",
            "find-generic-password",
            "-w",
            "-s",
            "qcode",
            "-a",
            account.as_str(),
        ]
        .iter()
        .map(|item| item.to_string())
        .collect();
        let read = read_from_security_argv(&argv).expect("the canonical shape must be recognised");
        assert_eq!(read.as_deref(), Ok(secret), "the key must come back");
        // 走 `key_from_command` 也一样（它就是生产路径）。
        assert_eq!(
            crate::config::key_from_command("probe", &argv).expect("key from command"),
            secret
        );

        macos::delete("qcode", &account).expect("delete the probe item");
        // 条目没了之后：同一个入口报错而不是 spawn（spawn 只会等到 60 秒超时）。
        let missing = read_from_security_argv(&argv).expect("still the canonical shape");
        assert!(
            missing.is_err(),
            "a missing item must be an error, not a hang: {missing:?}"
        );
    }

    #[test]
    fn anything_else_is_left_to_the_shell_command() {
        let rejected: Vec<Vec<String>> = vec![
            // 别的程序
            argv(&["op", "read", "op://vault/key"]),
            // 别的 security 子命令
            argv(&[
                "security",
                "find-certificate",
                "-w",
                "-s",
                "qcode",
                "-a",
                "x",
            ]),
            // 问的是属性而不是密码（没有 `-w`）
            argv(&[
                "security",
                "find-generic-password",
                "-s",
                "qcode",
                "-a",
                "x",
            ]),
            // 只给了一半选择器
            argv(&["security", "find-generic-password", "-w", "-s", "qcode"]),
            // 还有别改变了查找范围的选择器
            argv(&[
                "security",
                "find-generic-password",
                "-w",
                "-s",
                "qcode",
                "-a",
                "x",
                "-j",
                "note",
            ]),
            Vec::new(),
        ];
        for case in rejected {
            assert_eq!(security_read_target(&case), None, "{case:?}");
        }
    }
}
