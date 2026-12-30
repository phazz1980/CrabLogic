use crab_update_host::direct::{ClientTls, ServerTls};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
pub struct Certs(pub PathBuf);
impl Drop for Certs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Certs {
    pub fn new() -> Self {
        let mut random = [0; 16];
        getrandom::getrandom(&mut random).unwrap();
        let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
        Self::new_at(std::env::temp_dir().join(format!("crab-test-tls-{name}")))
    }
    pub fn new_at(dir: PathBuf) -> Self {
        fs::create_dir(&dir).unwrap();
        let c = Self(dir);
        c.run(&[
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-nodes",
            "-keyout",
            "ca.key",
            "-out",
            "ca.pem",
            "-days",
            "2",
            "-subj",
            "/CN=Test CA",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-addext",
            "keyUsage=critical,keyCertSign,cRLSign",
        ]);
        for (name, usage) in [("server", "serverAuth"), ("client", "clientAuth")] {
            c.run(&[
                "req",
                "-new",
                "-newkey",
                "ec",
                "-pkeyopt",
                "ec_paramgen_curve:P-256",
                "-nodes",
                "-keyout",
                &format!("{name}.key"),
                "-out",
                &format!("{name}.csr"),
                "-subj",
                &format!("/CN={name}"),
            ]);
            fs::write(c.0.join("ext"), format!("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage={usage}\nsubjectAltName=DNS:localhost\n")).unwrap();
            c.run(&[
                "x509",
                "-req",
                "-in",
                &format!("{name}.csr"),
                "-CA",
                "ca.pem",
                "-CAkey",
                "ca.key",
                "-CAcreateserial",
                "-out",
                &format!("{name}.pem"),
                "-days",
                "2",
                "-extfile",
                "ext",
            ]);
            c.run(&[
                "x509",
                "-in",
                &format!("{name}.pem"),
                "-outform",
                "DER",
                "-out",
                &format!("{name}.der"),
            ]);
            c.run(&[
                "pkcs8",
                "-topk8",
                "-nocrypt",
                "-in",
                &format!("{name}.key"),
                "-outform",
                "DER",
                "-out",
                &format!("{name}.pk8"),
            ]);
        }
        c.run(&["x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der"]);
        c
    }
    fn run(&self, args: &[&str]) {
        let program = if Path::new("C:/Program Files/Git/usr/bin/openssl.exe").exists() {
            "C:/Program Files/Git/usr/bin/openssl.exe"
        } else {
            "openssl"
        };
        let status = Command::new(program)
            .args(args)
            .current_dir(&self.0)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("Для теста требуется openssl");
        assert!(status.success(), "openssl failed");
    }
    pub fn cert(&self, name: &str) -> CertificateDer<'static> {
        fs::read(self.0.join(format!("{name}.der"))).unwrap().into()
    }
    pub fn key(&self, name: &str) -> PrivateKeyDer<'static> {
        PrivatePkcs8KeyDer::from(fs::read(self.0.join(format!("{name}.pk8"))).unwrap()).into()
    }
    pub fn server(&self) -> ServerTls {
        ServerTls::new(
            vec![self.cert("server")],
            self.key("server"),
            vec![self.cert("ca")],
        )
        .unwrap()
    }
    pub fn client(&self, name: &str) -> ClientTls {
        ClientTls::new(vec![self.cert("ca")], vec![self.cert(name)], self.key(name)).unwrap()
    }
}
