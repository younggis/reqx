//! 本地 Root CA 生成与持久化（rcgen），用于 HTTPS MITM 解密。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use hudsucker::rcgen::{
    BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose,
};

#[derive(Debug, Clone)]
pub struct CaMaterial {
    pub cert_pem: String,
    pub key_pem: String,
}

pub fn ca_paths(config_dir: &Path) -> (PathBuf, PathBuf) {
    (config_dir.join("ca-cert.pem"), config_dir.join("ca-key.pem"))
}

/// 加载已有 CA；不存在时生成并持久化，避免每次启动都更换根证书。
pub fn load_or_create_ca(config_dir: &Path) -> Result<CaMaterial> {
    std::fs::create_dir_all(config_dir)
        .with_context(|| format!("failed to create CA directory: {}", config_dir.display()))?;
    let (cert_path, key_path) = ca_paths(config_dir);
    if cert_path.exists() && key_path.exists() {
        return Ok(CaMaterial {
            cert_pem: std::fs::read_to_string(&cert_path)?,
            key_pem: std::fs::read_to_string(&key_path)?,
        });
    }

    let mut params = CertificateParams::new(vec!["ApiForge Local CA".to_owned()])
        .context("failed to create CA certificate parameters")?;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
    ];
    params.distinguished_name.push(DnType::CommonName, "ApiForge Local CA");
    params.distinguished_name.push(DnType::OrganizationName, "ApiForge");

    let key_pair = KeyPair::generate().context("failed to generate CA key pair")?;
    let certificate = params.self_signed(&key_pair).context("failed to self-sign CA certificate")?;
    let material = CaMaterial {
        cert_pem: certificate.pem(),
        key_pem: key_pair.serialize_pem(),
    };
    std::fs::write(&cert_path, &material.cert_pem)?;
    std::fs::write(&key_path, &material.key_pem)?;
    Ok(material)
}

/// 构造 hudsucker 可使用的证书签发器。
pub fn issuer_from(material: &CaMaterial) -> Result<Issuer<'static, KeyPair>> {
    let key_pair = KeyPair::from_pem(&material.key_pem)
        .context("failed to parse persisted CA private key")?;
    Issuer::from_ca_cert_pem(&material.cert_pem, key_pair)
        .context("failed to parse persisted CA certificate")
}

pub fn export_ca_cert(material: &CaMaterial, destination: &Path) -> Result<()> {
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(destination, &material.cert_pem)
        .with_context(|| format!("failed to export CA certificate: {}", destination.display()))
}

/// 给用户的证书信任指引（Windows / macOS / Linux）。
pub fn trust_instructions(destination: &str) -> String {
    format!(
        "已导出 CA 证书到 {destination}。\n\
         Windows: 双击 .pem → 安装证书 → 本地计算机 → 受信任的根证书颁发机构。\n\
         macOS:   sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain {destination}\n\
         Linux:   将证书复制到 /usr/local/share/ca-certificates/apiforge.crt 后执行 sudo update-ca-certificates。"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_and_reuses_ca_material() {
        let dir = std::env::temp_dir().join(format!("apiforge-ca-{}", uuid::Uuid::new_v4()));
        let first = load_or_create_ca(&dir).unwrap();
        assert!(first.cert_pem.contains("BEGIN CERTIFICATE"));
        assert!(first.key_pem.contains("PRIVATE KEY"));
        let second = load_or_create_ca(&dir).unwrap();
        assert_eq!(first.cert_pem, second.cert_pem);
        assert_eq!(first.key_pem, second.key_pem);

        let destination = dir.join("exported.pem");
        export_ca_cert(&first, &destination).unwrap();
        assert_eq!(std::fs::read_to_string(destination).unwrap(), first.cert_pem);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn builds_issuer_from_material() {
        let dir = std::env::temp_dir().join(format!("apiforge-ca-{}", uuid::Uuid::new_v4()));
        let material = load_or_create_ca(&dir).unwrap();
        assert!(issuer_from(&material).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
