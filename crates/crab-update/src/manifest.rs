use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use semver::Version;
use serde::{
    de::{Error as DeError, SeqAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use sha2::{Digest, Sha256};
use std::io::Read;
use thiserror::Error;

pub const MAX_MANIFEST: usize = 32 * 1024;
pub const MAX_COMPONENTS: usize = 64;
pub const MAX_DEPENDENCIES: usize = 16;

pub(crate) fn bounded_vec<'de, D, T, const N: usize>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Bounded<T, const N: usize>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for Bounded<T, N> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "at most {N} entries")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut result = Vec::new();
            while let Some(value) = seq.next_element()? {
                if result.len() == N {
                    return Err(A::Error::custom("too many entries"));
                }
                result.push(value);
            }
            Ok(result)
        }
    }
    deserializer.deserialize_seq(Bounded::<T, N>(std::marker::PhantomData))
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("Манифест превышает допустимый размер")]
    TooLarge,
    #[error("Недействительная подпись или ключ")]
    Signature,
    #[error("Некорректный JSON манифеста: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Недопустимое поле манифеста: {0}")]
    Invalid(&'static str),
    #[error("Ошибка чтения payload: {0}")]
    Io(#[from] std::io::Error),
    #[error("Размер или SHA-256 payload не совпадает")]
    Payload,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub release: String,
    pub sequence: u64,
    pub security_epoch: u32,
    pub chip: String,
    pub cpu: String,
    pub layout: String,
    pub flash_min_bytes: u32,
    pub profile_id: String,
    pub runtime: String,
    pub core: Option<Core>,
    #[serde(deserialize_with = "bounded_vec::<_, _, MAX_COMPONENTS>")]
    pub components: Vec<Component>,
    pub signing_key_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Core {
    pub version: String,
    pub build_id: String,
    pub abi: u32,
    pub service_abi: u32,
    pub size: u32,
    pub sha256: String,
    pub file: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    Resource,
    Wasm,
    Aot,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub id: String,
    pub min_version: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub id: String,
    pub version: String,
    pub build_id: String,
    pub kind: ComponentKind,
    pub core_abi_min: u32,
    pub core_abi_max: u32,
    pub service_abi: u32,
    #[serde(deserialize_with = "bounded_vec::<_, _, MAX_DEPENDENCIES>")]
    pub dependencies: Vec<Dependency>,
    #[serde(deserialize_with = "bounded_vec::<_, _, MAX_DEPENDENCIES>")]
    pub capabilities: Vec<String>,
    pub size: u32,
    pub sha256: String,
    pub file: String,
}

pub struct VerifiedManifest {
    manifest: Manifest,
    bytes: Vec<u8>,
    signature: [u8; 64],
}

impl VerifiedManifest {
    /// The key and its identifier must come from a local trusted key store.
    /// Signatures use the fixed-width 64-byte IEEE P1363 representation.
    pub fn verify(
        bytes: &[u8],
        signature: &[u8],
        key_id: &str,
        key: &VerifyingKey,
    ) -> Result<Self, Error> {
        if bytes.len() > MAX_MANIFEST {
            return Err(Error::TooLarge);
        }
        let sig = Signature::from_slice(signature).map_err(|_| Error::Signature)?;
        key.verify(bytes, &sig).map_err(|_| Error::Signature)?;
        let manifest: Manifest = serde_json::from_slice(bytes)?;
        if manifest.signing_key_id != key_id {
            return Err(Error::Signature);
        }
        manifest.validate()?;
        let signature = signature.try_into().map_err(|_| Error::Signature)?;
        Ok(Self {
            manifest,
            bytes: bytes.to_vec(),
            signature,
        })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }
    pub fn signed_bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn signature(&self) -> &[u8] {
        &self.signature
    }
}

pub(crate) fn name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        && !s.starts_with('.')
        && !s.ends_with('.')
        && !s.contains("..")
}

fn filename(s: &str) -> bool {
    name(s) && s.contains('.')
}

pub fn digest(s: &str) -> Result<[u8; 32], Error> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Invalid("sha256"));
    }
    let mut out = [0; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte =
            u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| Error::Invalid("sha256"))?;
    }
    Ok(out)
}

fn version(s: &str) -> bool {
    s.len() <= 64 && Version::parse(s).is_ok()
}

impl Manifest {
    fn validate(&self) -> Result<(), Error> {
        if self.schema != 1
            || self.sequence == 0
            || self.flash_min_bytes == 0
            || ![
                &self.release,
                &self.chip,
                &self.cpu,
                &self.layout,
                &self.profile_id,
                &self.runtime,
                &self.signing_key_id,
            ]
            .iter()
            .all(|s| name(s))
            || self.components.len() > MAX_COMPONENTS
            || (self.core.is_none() && self.components.is_empty())
        {
            return Err(Error::Invalid("header"));
        }
        if let Some(c) = &self.core {
            if !version(&c.version)
                || !name(&c.build_id)
                || c.abi == 0
                || c.service_abi == 0
                || c.size == 0
                || !filename(&c.file)
            {
                return Err(Error::Invalid("core"));
            }
            digest(&c.sha256)?;
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut files = std::collections::BTreeSet::new();
        if let Some(c) = &self.core {
            files.insert(c.file.as_str());
        }
        for c in &self.components {
            if !name(&c.id)
                || c.id == "core"
                || !ids.insert(c.id.as_str())
                || !files.insert(c.file.as_str())
                || !version(&c.version)
                || !name(&c.build_id)
                || c.size == 0
                || !filename(&c.file)
                || c.core_abi_min == 0
                || c.core_abi_min > c.core_abi_max
                || c.service_abi == 0
                || c.dependencies.len() > MAX_DEPENDENCIES
                || c.capabilities.len() > MAX_DEPENDENCIES
                || !c.capabilities.iter().all(|v| name(v))
            {
                return Err(Error::Invalid("component"));
            }
            digest(&c.sha256)?;
            let mut deps = std::collections::BTreeSet::new();
            for d in &c.dependencies {
                if !name(&d.id)
                    || d.id == c.id
                    || !deps.insert(d.id.as_str())
                    || !version(&d.min_version)
                {
                    return Err(Error::Invalid("dependency"));
                }
            }
        }
        Ok(())
    }
}

/// Streaming verification with a fixed-size buffer. Reads at most size + 1 bytes.
pub fn verify_payload(mut reader: impl Read, size: u32, expected: &[u8; 32]) -> Result<(), Error> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 1024];
    let mut remaining = size as usize;
    while remaining > 0 {
        let limit = remaining.min(buf.len());
        let n = reader.read(&mut buf[..limit])?;
        if n == 0 {
            return Err(Error::Payload);
        }
        hasher.update(&buf[..n]);
        remaining -= n;
    }
    if reader.read(&mut buf[..1])? != 0 || hasher.finalize().as_slice() != expected {
        return Err(Error::Payload);
    }
    Ok(())
}
