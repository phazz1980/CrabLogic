//! Synthetic, test-only X.509 construction. No production keys or files.
use p256::ecdsa::{Signature, SigningKey, signature::Signer};

fn der(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    match value.len() {
        n @ 0..=127 => out.push(n as u8),
        n @ 128..=255 => out.extend_from_slice(&[0x81, n as u8]),
        n => {
            out.push(0x82);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
    }
    out.extend_from_slice(value);
    out
}
fn seq(parts: &[&[u8]]) -> Vec<u8> {
    der(0x30, &parts.concat())
}
fn oid(bytes: &[u8]) -> Vec<u8> {
    der(6, bytes)
}
fn name(s: &str) -> Vec<u8> {
    der(
        0x30,
        &der(0x31, &seq(&[&oid(&[0x55, 4, 3]), &der(0x0c, s.as_bytes())])),
    )
}
fn alg() -> Vec<u8> {
    seq(&[&oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, 2])])
}
fn key_alg() -> Vec<u8> {
    seq(&[
        &oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1]),
        &oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7]),
    ])
}
fn point(key: &SigningKey) -> Vec<u8> {
    key.verifying_key()
        .to_encoded_point(false)
        .as_bytes()
        .to_vec()
}
fn bits(bytes: &[u8]) -> Vec<u8> {
    let mut b = vec![0];
    b.extend_from_slice(bytes);
    der(3, &b)
}
fn extension(id: u8, value: &[u8], critical: bool) -> Vec<u8> {
    let mut p = vec![oid(&[0x55, 0x1d, id])];
    if critical {
        p.push(der(1, &[255]));
    }
    p.push(der(4, value));
    der(0x30, &p.concat())
}
fn certificate(
    key: &SigningKey,
    ca: &SigningKey,
    subject: &str,
    serial: u8,
    extensions: &[Vec<u8>],
) -> Vec<u8> {
    let validity = seq(&[&der(0x17, b"200101000000Z"), &der(0x17, b"491231235959Z")]);
    let spki = seq(&[&key_alg(), &bits(&point(key))]);
    let tbs = seq(&[
        &der(0xa0, &der(2, &[2])),
        &der(2, &[serial]),
        &alg(),
        &name("Probe Test CA"),
        &validity,
        &name(subject),
        &spki,
        &der(0xa3, &der(0x30, &extensions.concat())),
    ]);
    let signature: Signature = ca.sign(&tbs);
    seq(&[&tbs, &alg(), &bits(signature.to_der().as_bytes())])
}
fn pkcs8(key: &SigningKey) -> Vec<u8> {
    let scalar = key.to_bytes();
    let ec = seq(&[
        &der(2, &[1]),
        &der(4, &scalar),
        &der(0xa1, &bits(&point(key))),
    ]);
    seq(&[&der(2, &[0]), &key_alg(), &der(4, &ec)])
}
pub struct Credentials {
    pub ca: Vec<u8>,
    pub server_cert: Vec<u8>,
    pub server_key: Vec<u8>,
    pub client_cert: Vec<u8>,
    pub client_key: Vec<u8>,
}
pub fn generate() -> Credentials {
    let key = |n| SigningKey::from_slice(&[n; 32]).unwrap();
    let ca = key(21);
    let server = key(22);
    let client = key(23);
    let ca_cert = certificate(
        &ca,
        &ca,
        "Probe Test CA",
        1,
        &[
            extension(19, &seq(&[&der(1, &[255])]), true),
            extension(15, &der(3, &[1, 6]), true),
        ],
    );
    let leaf = |server: bool| {
        let mut ext = vec![
            extension(19, &seq(&[]), true),
            extension(15, &der(3, &[7, 128]), true),
            extension(
                37,
                &seq(&[&oid(&[0x2b, 6, 1, 5, 5, 7, 3, if server { 1 } else { 2 }])]),
                false,
            ),
        ];
        if server {
            ext.push(extension(17, &seq(&[&der(0x82, b"localhost")]), false));
        }
        ext
    };
    Credentials {
        ca: ca_cert,
        server_cert: certificate(&server, &ca, "localhost", 2, &leaf(true)),
        server_key: pkcs8(&server),
        client_cert: certificate(&client, &ca, "Probe Test Board", 3, &leaf(false)),
        client_key: pkcs8(&client),
    }
}
