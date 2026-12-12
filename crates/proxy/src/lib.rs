//! MITM 抓包引擎：hudsucker 代理、rcgen CA、环形缓冲、Map Local 与系统代理兜底。

pub mod ca;
pub mod controller;
pub mod model;
pub mod store;
pub mod system;

pub use ca::{ca_paths, export_ca_cert, issuer_from, load_or_create_ca, trust_instructions, CaMaterial};
pub use controller::ProxyController;
pub use model::{
    classify_api, CapturedExchange, CaptureFilter, MapLocalRule, ProxyStatus, MAX_CACHED_BODY_BYTES,
};
pub use store::CaptureStore;
pub use system::{enable_system_proxy, install_safety_hooks, restore_system_proxy};
