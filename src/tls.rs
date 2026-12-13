use crate::config::{Peer, fingerprint, write};
use anyhow::{Context, Result};
use rustls::{
    DigitallySignedStruct, Error, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{ring::default_provider, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use std::{fs::File, io::BufReader, net::IpAddr, path::Path, sync::Arc};
use time::{Duration, OffsetDateTime};
use tokio::net::TcpStream;
use tokio_rustls::{TlsAcceptor, TlsConnector, client::TlsStream};

pub fn generate(dir: &Path, ip: IpAddr) -> Result<()> {
    anyhow::ensure!(
        !dir.join("key.pem").try_exists()? && !dir.join("cert.pem").try_exists()?,
        "目录已存在证书或私钥，请指定新目录"
    );
    let (cert, key) = generate_pem(ip)?;
    write(&dir.join("key.pem"), key.as_bytes(), false)?;
    write(&dir.join("cert.pem"), cert.as_bytes(), false)
}
pub fn generate_pem(ip: IpAddr) -> Result<(String, String)> {
    let mut names = vec!["localhost".to_string(), "127.0.0.1".into(), "::1".into()];
    if !ip.is_loopback() && !ip.is_unspecified() {
        names.push(ip.to_string())
    }
    let mut params = rcgen::CertificateParams::new(names)?;
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::hours(1);
    params.not_after = now + Duration::days(730);
    let key = rcgen::KeyPair::generate()?;
    let cert = params.self_signed(&key)?;
    Ok((cert.pem(), key.serialize_pem()))
}

pub fn server(cert: &Path, key: &Path) -> Result<(TlsAcceptor, String)> {
    from_pem(
        BufReader::new(File::open(cert)?),
        BufReader::new(File::open(key)?),
    )
}
pub fn from_pem(
    mut cert: impl std::io::BufRead,
    mut key: impl std::io::BufRead,
) -> Result<(TlsAcceptor, String)> {
    let certs = rustls_pemfile::certs(&mut cert).collect::<Result<Vec<_>, _>>()?;
    let pin = fingerprint(certs.first().context("证书文件为空")?.as_ref());
    let secret = rustls_pemfile::private_key(&mut key)?.context("没有可用私钥")?;
    let cfg = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, secret)?;
    Ok((TlsAcceptor::from(Arc::new(cfg)), pin))
}

// Peers use a manually verified certificate fingerprint as their trust anchor.
// Still verify proof of possession during TLS and reject expired certificates.
#[derive(Debug)]
struct Pin(String);
impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if fingerprint(leaf.as_ref()) == self.0
            && x509_parser::parse_x509_certificate(leaf).is_ok_and(|(_, cert)| {
                let t = now.as_secs() as i64;
                cert.validity().not_before.timestamp() <= t
                    && t <= cert.validity().not_after.timestamp()
            })
        {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        s: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(
            m,
            c,
            s,
            &default_provider().signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        s: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            m,
            c,
            s,
            &default_provider().signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}
pub async fn connect(peer: &Peer) -> Result<TlsStream<TcpStream>> {
    let cfg = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pin(peer.pin.clone())))
        .with_no_client_auth();
    let tcp = TcpStream::connect(peer.address).await?;
    tcp.set_nodelay(true)?;
    Ok(TlsConnector::from(Arc::new(cfg))
        .connect(ServerName::IpAddress(peer.address.ip().into()), tcp)
        .await?)
}
