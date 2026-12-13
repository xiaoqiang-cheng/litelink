use crate::{
    config::{Peer, Profile},
    tls,
};
use std::net::Ipv4Addr;

#[test]
fn go_profile_can_be_read_without_rewriting_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("device.json");
    let legacy = r#"{"Name":"test","Salt":"test-salt","Hash":"j5DKMb0J62H6F6qrWhnuK1x928yAYhb6txNAC6A0Gyg","Peers":null}"#;
    std::fs::write(&file, legacy).unwrap();
    let p = Profile::read(&file).unwrap();
    assert!(p.peers.is_empty());
    assert!(p.verify(b"test-profile-23"));
    assert!(!p.verify(b"not-the-password"));
    assert_eq!(std::fs::read_to_string(file).unwrap(), legacy);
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

#[test]
fn litelink_prefers_its_own_config_and_falls_back_per_service() {
    use crate::config::default_dir;
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let new = base.join("LiteLink");
    let old = base.join("LinkMesh");
    assert_eq!(default_dir(base, false).unwrap(), new);
    std::fs::create_dir(&old).unwrap();
    std::fs::write(old.join("network.toml"), "").unwrap();
    assert_eq!(default_dir(base, true).unwrap(), old);
    assert_eq!(default_dir(base, false).unwrap(), new);
    std::fs::write(old.join("device.json"), "").unwrap();
    assert_eq!(default_dir(base, false).unwrap(), old);
    std::fs::create_dir(&new).unwrap();
    std::fs::write(new.join("device.json"), "").unwrap();
    assert_eq!(default_dir(base, false).unwrap(), new);
    assert_eq!(default_dir(base, true).unwrap(), old);
}
