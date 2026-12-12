//! 系统代理接管与防断网兜底：保存原始配置，正常退出 / Ctrl+C / panic 均强制还原。

use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result};
use sysproxy::Sysproxy;

static ORIGINAL_PROXY: OnceLock<Mutex<Option<Sysproxy>>> = OnceLock::new();
static HOOKS_INSTALLED: OnceLock<()> = OnceLock::new();

fn original_slot() -> &'static Mutex<Option<Sysproxy>> {
    ORIGINAL_PROXY.get_or_init(|| Mutex::new(None))
}

/// 开启系统代理前保存当前配置并设置本地代理。
pub fn enable_system_proxy(port: u16) -> Result<()> {
    let original = Sysproxy::get_system_proxy().context("failed to read current system proxy")?;
    *original_slot().lock().unwrap() = Some(original);

    let proxy = Sysproxy {
        enable: true,
        host: "127.0.0.1".to_owned(),
        port,
        bypass: "localhost;127.0.0.1;<local>".to_owned(),
    };
    proxy.set_system_proxy().context("failed to enable system proxy")?;
    Ok(())
}

/// 还原开启前的系统代理配置（幂等）。
pub fn restore_system_proxy() {
    let saved = original_slot().lock().unwrap().take();
    if let Some(proxy) = saved {
        if let Err(err) = proxy.set_system_proxy() {
            eprintln!("failed to restore system proxy: {err}");
        }
    }
}

/// 注册 panic 与 Ctrl+C 兜底；重复调用无副作用。
pub fn install_safety_hooks() {
    if HOOKS_INSTALLED.set(()).is_err() {
        return;
    }
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_system_proxy();
        previous_hook(info);
    }));
    let _ = ctrlc::set_handler(|| {
        restore_system_proxy();
        std::process::exit(0);
    });
}
