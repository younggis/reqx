//! Smart Paste 嗅探、多语言静态解析与代码生成（N → 1 → N）。

pub mod ast;
pub mod codegen;
pub mod curl;
pub mod denoise;
pub mod js_ast;
pub mod py_ast;
pub mod raw_http;
pub mod shared;
pub mod sniffer;
pub mod url_parse;

pub use codegen::{generate_code, CodegenTarget};
pub use denoise::denoise_headers;
pub use sniffer::{parse_clipboard_text, sniff, InputKind};
