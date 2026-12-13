use crate::{
    config::{Peer, Profile},
    tls,
};
use std::net::Ipv4Addr;

#[test]
fn profile_roundtrip_and_password_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("device.json");
    std::fs::write(&file,r#"{"name":"Test","salt":"initial","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","peers":[]}"#).unwrap();
    let mut p = Profile::read(&file).unwrap();
    assert!(p.set_password("too-short").is_err());
    p.set_password("test-profile-23").unwrap();
    p.save(&file).unwrap();
    let mut p = Profile::read(&file).unwrap();
    assert!(p.verify(b"test-profile-23"));
    p.set_password("changed-pass-22").unwrap();
    assert!(!p.verify(b"test-profile-23"));
    assert!(p.verify(b"changed-pass-22"));
    p.peers.push(Peer {
        name: p.name.clone(),
        address: "10.83.0.2:8443".parse().unwrap(),
        pin: "0".repeat(64),
    });
    assert!(p.validate().is_err());
}
#[test]
fn private_destination_and_certificate_required() {
    let mut peer = Peer {
        name: "test".into(),
        address: "10.83.0.2:8443".parse().unwrap(),
        pin: "0".repeat(64),
    };
    assert!(peer.valid());
    peer.address = "203.0.113.5:443".parse().unwrap();
    assert!(!peer.valid());
    peer.address = "127.0.0.1:0".parse().unwrap();
    assert!(!peer.valid());
    peer.address = "127.0.0.1:8443".parse().unwrap();
    peer.pin = "x".repeat(64);
    assert!(!peer.valid());
}
#[test]
fn never_replace_cert_on_init() {
    let dir = tempfile::tempdir().unwrap();
    let ip = Ipv4Addr::LOCALHOST.into();
    tls::generate(dir.path(), ip).unwrap();
    let key = dir.path().join("key.pem");
    let cert = dir.path().join("cert.pem");
    let (_, pin) = tls::server(&cert, &key).unwrap();
    assert!(tls::generate(dir.path(), ip).is_err());
    assert_eq!(tls::server(&cert, &key).unwrap().1, pin);
}
