//! Zero-knowledge encryption byte-for-byte compatible with official Netcatty's
//! WebCrypto `EncryptionService.ts`:
//! - Master password -> PBKDF2-HMAC-SHA256 (600,000 iterations, 32-byte salt) -> 256-bit key
//! - Verification hash = Base64(SHA-256(raw_derived_key))
//! - AES-256-GCM with 12-byte random IV and 128-bit tag appended to ciphertext

use std::collections::BTreeMap;
use std::io::{Read, Write};

use aes_gcm::aead::{Aead, AeadInPlace, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm as Argon2Algorithm, Argon2, Params as Argon2Params, Version as Argon2Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use hmac::Hmac;
use pbkdf2::pbkdf2;
use rand::RngCore;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::DomainError;
use crate::models::{
    MasterKeyConfig, SyncConstants, SyncFileMeta, SyncPayload, SyncedFile, TimestampMs,
};

/// OWASP RFC 9106 Argon2id defaults for sync payloads (`10b-009`).
pub const ARGON2ID_DEFAULT_ITERATIONS: u32 = 2;
pub const ARGON2ID_DEFAULT_MEMORY_KIB: u32 = 19_456;
pub const ARGON2ID_DEFAULT_PARALLELISM: u32 = 1;
const ARGON2ID_MAX_ITERATIONS: u32 = 32;
const ARGON2ID_MAX_MEMORY_KIB: u32 = 262_144;
const ARGON2ID_MAX_PARALLELISM: u32 = 16;

/// Derived 256-bit AES master key, zeroized automatically on drop.
#[derive(Clone)]
pub struct DerivedMasterKey {
    pub raw_key: Zeroizing<[u8; 32]>,
    pub salt: [u8; 32],
    pub iterations: u32,
}

/// Metadata supplied when encrypting a `SyncPayload` into a `SyncedFile`.
#[derive(Debug, Clone)]
pub struct EncryptMeta {
    pub version: u64,
    pub updated_at: TimestampMs,
    pub device_id: String,
    pub device_name: Option<String>,
    pub app_version: String,
    pub sync_schema_version: Option<u32>,
}

/// Abstract crypto boundary so callers & tests can depend on a clean trait.
pub trait CryptoService: Send + Sync {
    fn derive_key(
        &self,
        password: &str,
        salt: &[u8; 32],
        iterations: u32,
    ) -> Result<DerivedMasterKey, DomainError>;

    fn verification_hash(&self, key: &DerivedMasterKey) -> String;

    fn verify_password(
        &self,
        password: &str,
        salt_b64: &str,
        iterations: u32,
        expected_hash_b64: &str,
    ) -> bool;

    fn encrypt_sync_payload(
        &self,
        payload: &SyncPayload,
        key: &DerivedMasterKey,
        meta: EncryptMeta,
    ) -> Result<SyncedFile, DomainError>;

    fn decrypt_sync_payload(
        &self,
        file: &SyncedFile,
        password: &str,
    ) -> Result<SyncPayload, DomainError>;
}

/// Default production implementation matching WebCrypto (`EncryptionService.ts`).
#[derive(Debug, Clone, Copy, Default)]
pub struct WebCryptoCompatibleCrypto;

/// Cache key identifying a distinct KDF derivation (algorithm + salt + work factors)
/// so decrypting hundreds of sibling shards written in one batch derives the key once.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DerivedKeyCacheKey {
    kdf: String,
    salt: String,
    iterations: Option<u32>,
    memory_kib: Option<u32>,
    parallelism: Option<u32>,
}

pub type DerivedKeyCache = std::collections::HashMap<DerivedKeyCacheKey, DerivedMasterKey>;

impl WebCryptoCompatibleCrypto {
    /// Derive a 256-bit key using Argon2id (RFC 9106 v0x13) for `SyncFileMeta` `kdf == "Argon2id"`.
    pub fn derive_key_argon2id(
        &self,
        password: &str,
        salt: &[u8; 32],
        iterations: u32,
        memory_kib: u32,
        parallelism: u32,
    ) -> Result<DerivedMasterKey, DomainError> {
        if iterations == 0 || iterations > ARGON2ID_MAX_ITERATIONS {
            return Err(DomainError::Crypto(format!(
                "Argon2id iterations out of bounds: {iterations}"
            )));
        }
        if memory_kib == 0 || memory_kib > ARGON2ID_MAX_MEMORY_KIB {
            return Err(DomainError::Crypto(format!(
                "Argon2id memory out of bounds: {memory_kib} KiB"
            )));
        }
        if parallelism == 0 || parallelism > ARGON2ID_MAX_PARALLELISM {
            return Err(DomainError::Crypto(format!(
                "Argon2id parallelism out of bounds: {parallelism}"
            )));
        }
        let params = Argon2Params::new(memory_kib, iterations, parallelism, Some(32))
            .map_err(|e| DomainError::Crypto(format!("invalid Argon2id parameters: {e}")))?;
        let argon2 = Argon2::new(Argon2Algorithm::Argon2id, Argon2Version::V0x13, params);
        let mut raw = Zeroizing::new([0u8; 32]);
        argon2
            .hash_password_into(password.as_bytes(), salt, &mut *raw)
            .map_err(|e| DomainError::Crypto(format!("Argon2id derivation failed: {e}")))?;
        Ok(DerivedMasterKey {
            raw_key: raw,
            salt: *salt,
            iterations,
        })
    }

    fn argon2id_params_from_extras(
        kdf_iterations: Option<u32>,
        extras: &BTreeMap<String, serde_json::Value>,
    ) -> Result<(u32, u32, u32), DomainError> {
        let iterations = kdf_iterations
            .filter(|&it| it > 0)
            .unwrap_or(ARGON2ID_DEFAULT_ITERATIONS);
        let parse_u32 = |key: &str, default: u32| -> Result<u32, DomainError> {
            match extras.get(key) {
                None => Ok(default),
                Some(v) => v
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|&n| n > 0)
                    .ok_or_else(|| DomainError::Crypto(format!("invalid Argon2id {key}"))),
            }
        };
        let memory_kib = parse_u32("kdfMemoryKiB", ARGON2ID_DEFAULT_MEMORY_KIB)?;
        let parallelism = parse_u32("kdfParallelism", ARGON2ID_DEFAULT_PARALLELISM)?;
        Ok((iterations, memory_kib, parallelism))
    }

    fn decrypt_sync_bytes(
        &self,
        file: &SyncedFile,
        password: &str,
    ) -> Result<Vec<u8>, DomainError> {
        self.decrypt_sync_bytes_with_cache(file, password, None)
    }

    fn decrypt_sync_bytes_with_cache(
        &self,
        file: &SyncedFile,
        password: &str,
        key_cache: Option<&mut DerivedKeyCache>,
    ) -> Result<Vec<u8>, DomainError> {
        if file.meta.algorithm != SyncConstants::ALGORITHM {
            return Err(DomainError::Crypto(format!(
                "unsupported encryption algorithm: {}",
                file.meta.algorithm
            )));
        }
        let salt_bytes = BASE64
            .decode(&file.meta.salt)
            .map_err(|_| DomainError::DecryptionFailed)?;
        let salt: [u8; 32] = salt_bytes
            .try_into()
            .map_err(|_| DomainError::DecryptionFailed)?;
        let iv_bytes = BASE64
            .decode(&file.meta.iv)
            .map_err(|_| DomainError::DecryptionFailed)?;
        let iv: [u8; 12] = iv_bytes
            .try_into()
            .map_err(|_| DomainError::DecryptionFailed)?;
        let ciphertext = BASE64
            .decode(&file.payload)
            .map_err(|_| DomainError::DecryptionFailed)?;

        let cache_key = match file.meta.kdf.as_str() {
            SyncConstants::KDF_PBKDF2 => {
                let iterations = file
                    .meta
                    .kdf_iterations
                    .filter(|&it| it > 0)
                    .unwrap_or(SyncConstants::PBKDF2_ITERATIONS);
                DerivedKeyCacheKey {
                    kdf: file.meta.kdf.clone(),
                    salt: file.meta.salt.clone(),
                    iterations: Some(iterations),
                    memory_kib: None,
                    parallelism: None,
                }
            }
            SyncConstants::KDF_ARGON2ID => {
                let (iterations, memory_kib, parallelism) =
                    Self::argon2id_params_from_extras(file.meta.kdf_iterations, &file.meta.extras)?;
                DerivedKeyCacheKey {
                    kdf: file.meta.kdf.clone(),
                    salt: file.meta.salt.clone(),
                    iterations: Some(iterations),
                    memory_kib: Some(memory_kib),
                    parallelism: Some(parallelism),
                }
            }
            other => {
                return Err(DomainError::Crypto(format!("unsupported KDF: {other}")));
            }
        };

        if let Some(cache) = key_cache {
            if let Some(existing) = cache.get(&cache_key) {
                return Self::decrypt_raw(&ciphertext, &existing.raw_key, &iv);
            }
            let derived = match cache_key.kdf.as_str() {
                SyncConstants::KDF_PBKDF2 => {
                    self.derive_key(password, &salt, cache_key.iterations.unwrap())?
                }
                SyncConstants::KDF_ARGON2ID => self.derive_key_argon2id(
                    password,
                    &salt,
                    cache_key.iterations.unwrap(),
                    cache_key.memory_kib.unwrap(),
                    cache_key.parallelism.unwrap(),
                )?,
                _ => unreachable!(),
            };
            let plain = Self::decrypt_raw(&ciphertext, &derived.raw_key, &iv)?;
            cache.insert(cache_key, derived);
            return Ok(plain);
        }

        let key = match cache_key.kdf.as_str() {
            SyncConstants::KDF_PBKDF2 => {
                self.derive_key(password, &salt, cache_key.iterations.unwrap())?
            }
            SyncConstants::KDF_ARGON2ID => self.derive_key_argon2id(
                password,
                &salt,
                cache_key.iterations.unwrap(),
                cache_key.memory_kib.unwrap(),
                cache_key.parallelism.unwrap(),
            )?,
            _ => unreachable!(),
        };
        Self::decrypt_raw(&ciphertext, &key.raw_key, &iv)
    }

    fn encrypt_sync_bytes(
        &self,
        plaintext: Vec<u8>,
        key: &DerivedMasterKey,
        meta: EncryptMeta,
    ) -> Result<SyncedFile, DomainError> {
        self.encrypt_sync_bytes_with_kdf(
            plaintext,
            key,
            meta,
            SyncConstants::KDF_PBKDF2,
            BTreeMap::new(),
        )
    }

    fn encrypt_sync_bytes_with_kdf(
        &self,
        mut ciphertext: Vec<u8>,
        key: &DerivedMasterKey,
        meta: EncryptMeta,
        kdf: &str,
        extras: BTreeMap<String, serde_json::Value>,
    ) -> Result<SyncedFile, DomainError> {
        let iv = Self::random_iv();
        // Reuse the serialized document instead of keeping a second full
        // payload alive while producing the Base64 envelope.
        let cipher = Aes256Gcm::new_from_slice(&key.raw_key[..])
            .map_err(|e| DomainError::Crypto(format!("invalid AES-256 key: {e}")))?;
        cipher.encrypt_in_place(Nonce::from_slice(&iv), b"", &mut ciphertext)
            .map_err(|e| DomainError::Crypto(format!("AES-GCM encrypt failed: {e}")))?;
        Ok(SyncedFile {
            meta: SyncFileMeta {
                version: meta.version,
                updated_at: meta.updated_at,
                device_id: meta.device_id,
                device_name: meta.device_name,
                app_version: meta.app_version,
                iv: BASE64.encode(iv),
                salt: BASE64.encode(key.salt),
                algorithm: SyncConstants::ALGORITHM.to_string(),
                kdf: kdf.to_string(),
                kdf_iterations: Some(key.iterations),
                sync_schema_version: meta.sync_schema_version,
                extras,
            },
            payload: BASE64.encode(ciphertext),
        })
    }

    /// Encrypt a `SyncPayload` with a fresh 32-byte salt using OWASP Argon2id defaults (`10b-009`).
    pub fn encrypt_sync_payload_with_argon2id(
        &self,
        payload: &SyncPayload,
        password: &str,
        meta: EncryptMeta,
    ) -> Result<SyncedFile, DomainError> {
        self.encrypt_sync_payload_with_argon2id_params(
            payload,
            password,
            meta,
            ARGON2ID_DEFAULT_ITERATIONS,
            ARGON2ID_DEFAULT_MEMORY_KIB,
            ARGON2ID_DEFAULT_PARALLELISM,
        )
    }

    /// Encrypt a `SyncPayload` using Argon2id with explicit work factors (`10b-009`).
    pub fn encrypt_sync_payload_with_argon2id_params(
        &self,
        payload: &SyncPayload,
        password: &str,
        mut meta: EncryptMeta,
        iterations: u32,
        memory_kib: u32,
        parallelism: u32,
    ) -> Result<SyncedFile, DomainError> {
        let document = serde_json::to_value(payload)
            .map_err(|e| DomainError::Crypto(format!("serialize sync payload: {e}")))?;
        meta.sync_schema_version = payload
            .convergent_sync
            .as_ref()
            .and_then(|v| v.get("schemaVersion"))
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        crate::convergent_sync::envelope::validate_wire(meta.sync_schema_version, &document)
            .map_err(|error| DomainError::SyncBlocked(error.to_string()))?;
        let salt = Self::random_salt();
        let key = self.derive_key_argon2id(password, &salt, iterations, memory_kib, parallelism)?;
        let bytes =
            serde_json::to_vec(&document).map_err(|e| DomainError::Crypto(e.to_string()))?;
        drop(document);
        let mut extras = BTreeMap::new();
        if memory_kib != ARGON2ID_DEFAULT_MEMORY_KIB {
            extras.insert("kdfMemoryKiB".to_string(), serde_json::json!(memory_kib));
        }
        if parallelism != ARGON2ID_DEFAULT_PARALLELISM {
            extras.insert("kdfParallelism".to_string(), serde_json::json!(parallelism));
        }
        self.encrypt_sync_bytes_with_kdf(
            bytes,
            &key,
            meta,
            SyncConstants::KDF_ARGON2ID,
            extras,
        )
    }

    /// Decrypt a cloud document without running v2 convergent envelope validation yet.
    /// Used by three-domain sharded sync readers that must hydrate externalized
    /// `syncDomains` objects (e.g. `settings`, `aiSessions`) before running
    /// `convergent_sync::envelope::validate_wire`.
    pub fn decrypt_cloud_document_raw(
        &self,
        file: &SyncedFile,
        password: &str,
    ) -> Result<serde_json::Value, DomainError> {
        let bytes = self.decrypt_sync_bytes(file, password)?;
        serde_json::from_slice(&bytes)
            .map_err(|_| DomainError::Crypto("invalid decrypted sync JSON".into()))
    }

    /// Variant of `decrypt_cloud_document_raw` that reuses derived KDF keys across sibling
    /// objects encrypted with the same salt and work factor within a single hydration pass.
    pub fn decrypt_cloud_document_raw_with_key_cache(
        &self,
        file: &SyncedFile,
        password: &str,
        key_cache: &mut DerivedKeyCache,
    ) -> Result<serde_json::Value, DomainError> {
        let bytes = self.decrypt_sync_bytes_with_cache(file, password, Some(key_cache))?;
        serde_json::from_slice(&bytes)
            .map_err(|_| DomainError::Crypto("invalid decrypted sync JSON".into()))
    }

    /// Check cloud metadata against the original JSON before local model defaults are filled in.
    pub fn decrypt_cloud_document(
        &self,
        file: &SyncedFile,
        password: &str,
    ) -> Result<serde_json::Value, DomainError> {
        let raw = self.decrypt_cloud_document_raw(file, password)?;
        crate::convergent_sync::envelope::validate_wire(file.meta.sync_schema_version, &raw)
            .map_err(|error| DomainError::SyncBlocked(error.to_string()))?;
        Ok(raw)
    }
    pub fn decrypt_cloud_payload(
        &self,
        file: &SyncedFile,
        password: &str,
    ) -> Result<SyncPayload, DomainError> {
        serde_json::from_value(self.decrypt_cloud_document(file, password)?)
            .map_err(|e| DomainError::Crypto(format!("invalid decrypted sync JSON: {e}")))
    }
    pub fn encrypt_cloud_document(
        &self,
        document: &serde_json::Value,
        key: &DerivedMasterKey,
        meta: EncryptMeta,
    ) -> Result<SyncedFile, DomainError> {
        crate::convergent_sync::envelope::validate_wire(meta.sync_schema_version, document)
            .map_err(|error| DomainError::SyncBlocked(error.to_string()))?;
        let bytes = serde_json::to_vec(document).map_err(|e| DomainError::Crypto(e.to_string()))?;
        self.encrypt_sync_bytes(bytes, key, meta)
    }

    /// Encrypt a sharded primary vault document whose externalized domains (`settings`,
    /// `aiSessions`) have been split into sibling objects referenced by `syncDomains`.
    /// Validates `convergentSync` against the complete `hydrated_document` before encrypting
    /// `wire_document`, preserving full v2 envelope integrity checks.
    pub fn encrypt_sharded_cloud_document(
        &self,
        hydrated_document: &serde_json::Value,
        wire_document: &serde_json::Value,
        key: &DerivedMasterKey,
        meta: EncryptMeta,
    ) -> Result<SyncedFile, DomainError> {
        crate::convergent_sync::envelope::validate_wire(
            meta.sync_schema_version,
            hydrated_document,
        )
        .map_err(|error| DomainError::SyncBlocked(error.to_string()))?;
        crate::sync::extract_sync_domains_pointer(wire_document)?.ok_or_else(|| {
            DomainError::SyncBlocked("Sharded cloud document is missing syncDomains pointer".into())
        })?;
        let bytes =
            serde_json::to_vec(wire_document).map_err(|e| DomainError::Crypto(e.to_string()))?;
        self.encrypt_sync_bytes(bytes, key, meta)
    }

    /// Official `EncryptionService.encryptPayload` parity: validates `convergentSync`
    /// schema consistency, generates a **fresh 32-byte salt** per encryption, derives a
    /// fresh 256-bit key from `password + salt`, and omits `syncSchemaVersion` on v1 payloads.
    pub fn encrypt_payload_with_password(
        &self,
        payload: &SyncPayload,
        password: &str,
        mut meta: EncryptMeta,
    ) -> Result<SyncedFile, DomainError> {
        let document = serde_json::to_value(payload)
            .map_err(|e| DomainError::Crypto(format!("serialize sync payload: {e}")))?;
        let schema_version = payload
            .convergent_sync
            .as_ref()
            .and_then(|v| v.get("schemaVersion"))
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        meta.sync_schema_version = schema_version;
        self.encrypt_cloud_document_with_password(&document, password, meta)
    }

    /// Encrypt a raw JSON cloud document with a fresh random 32-byte salt derived from `password`.
    pub fn encrypt_cloud_document_with_password(
        &self,
        document: &serde_json::Value,
        password: &str,
        meta: EncryptMeta,
    ) -> Result<SyncedFile, DomainError> {
        crate::convergent_sync::envelope::validate_wire(meta.sync_schema_version, document)
            .map_err(|error| DomainError::SyncBlocked(error.to_string()))?;
        let salt = Self::random_salt();
        let key = self.derive_key(password, &salt, SyncConstants::PBKDF2_ITERATIONS)?;
        let bytes = serde_json::to_vec(document).map_err(|e| DomainError::Crypto(e.to_string()))?;
        self.encrypt_sync_bytes(bytes, &key, meta)
    }

    /// Official `EncryptionService.createMasterKeyConfig`: generates a 32-byte random salt,
    /// derives a 256-bit PBKDF2 key (600,000 iterations), and returns the persisted
    /// `MasterKeyConfig` without storing key material.
    pub fn create_master_key_config(
        &self,
        password: &str,
        now_ms: TimestampMs,
    ) -> Result<MasterKeyConfig, DomainError> {
        let salt = Self::random_salt();
        let key = self.derive_key(password, &salt, SyncConstants::PBKDF2_ITERATIONS)?;
        Ok(MasterKeyConfig {
            verification_hash: self.verification_hash(&key),
            salt: BASE64.encode(salt),
            kdf: SyncConstants::KDF_PBKDF2.to_string(),
            kdf_iterations: Some(SyncConstants::PBKDF2_ITERATIONS),
            created_at: now_ms,
        })
    }

    /// Official `EncryptionService.verifyPassword`: verifies `password` against a persisted
    /// `MasterKeyConfig` (`kdfIterations` `None`/`Some(0)` -> default), returning `false` on error.
    pub fn verify_master_key_config(&self, password: &str, config: &MasterKeyConfig) -> bool {
        self.unlock_master_key_config(password, config).is_some()
    }

    /// Official `EncryptionService.unlockMasterKey`: derives key **once** (no double-KDF),
    /// verifies in constant time against `config.verification_hash`, honors `0`/`None` fallback
    /// iterations, supports both `"PBKDF2"` and `"Argon2id"`, and returns `None` on mismatch,
    /// malformed base64 salt, unsupported KDF, or crypto error.
    pub fn unlock_master_key_config(
        &self,
        password: &str,
        config: &MasterKeyConfig,
    ) -> Option<DerivedMasterKey> {
        let salt_vec = BASE64.decode(&config.salt).ok()?;
        let salt: [u8; 32] = salt_vec.try_into().ok()?;
        let derived = match config.kdf.as_str() {
            SyncConstants::KDF_PBKDF2 => {
                let iterations = config
                    .kdf_iterations
                    .filter(|&it| it > 0)
                    .unwrap_or(SyncConstants::PBKDF2_ITERATIONS);
                self.derive_key(password, &salt, iterations).ok()?
            }
            SyncConstants::KDF_ARGON2ID => {
                let iterations = config
                    .kdf_iterations
                    .filter(|&it| it > 0)
                    .unwrap_or(ARGON2ID_DEFAULT_ITERATIONS);
                self.derive_key_argon2id(
                    password,
                    &salt,
                    iterations,
                    ARGON2ID_DEFAULT_MEMORY_KIB,
                    ARGON2ID_DEFAULT_PARALLELISM,
                )
                .ok()?
            }
            _ => return None,
        };
        if !constant_time_eq(
            self.verification_hash(&derived).as_bytes(),
            config.verification_hash.as_bytes(),
        ) {
            return None;
        }
        Some(derived)
    }

    /// Official `EncryptionService.changeMasterPassword`: verifies `old_password` against `config`
    /// and generates a fresh `MasterKeyConfig` (new salt) for `new_password`, returning `None` if
    /// `old_password` is wrong.
    pub fn change_master_password(
        &self,
        old_password: &str,
        new_password: &str,
        config: &MasterKeyConfig,
        now_ms: TimestampMs,
    ) -> Option<MasterKeyConfig> {
        if !self.verify_master_key_config(old_password, config) {
            return None;
        }
        self.create_master_key_config(new_password, now_ms).ok()
    }

    pub fn random_salt() -> [u8; 32] {
        let mut salt = [0u8; 32];
        rand::rng().fill_bytes(&mut salt);
        salt
    }

    /// Generate a cryptographically secure 12-byte AES-GCM IV.
    pub fn random_iv() -> [u8; 12] {
        let mut iv = [0u8; 12];
        rand::rng().fill_bytes(&mut iv);
        iv
    }

    /// Deterministic AES-256-GCM encryption with an explicit IV (useful for test vectors).
    pub fn encrypt_raw_with_iv(
        plaintext: &[u8],
        key: &[u8; 32],
        iv: &[u8; 12],
    ) -> Result<Vec<u8>, DomainError> {
        let cipher = Aes256Gcm::new_from_slice(key)
            .map_err(|e| DomainError::Crypto(format!("invalid AES-256 key: {e}")))?;
        let nonce = Nonce::from_slice(iv);
        cipher
            .encrypt(nonce, plaintext)
            .map_err(|e| DomainError::Crypto(format!("AES-GCM encrypt failed: {e}")))
    }

    /// AES-256-GCM decryption matching WebCrypto (`ciphertext || 16-byte tag`).
    pub fn decrypt_raw(
        ciphertext_with_tag: &[u8],
        key: &[u8; 32],
        iv: &[u8; 12],
    ) -> Result<Vec<u8>, DomainError> {
        let cipher = Aes256Gcm::new_from_slice(key)
            .map_err(|e| DomainError::Crypto(format!("invalid AES-256 key: {e}")))?;
        let nonce = Nonce::from_slice(iv);
        cipher
            .decrypt(nonce, ciphertext_with_tag)
            .map_err(|_| DomainError::DecryptionFailed)
    }

    /// Gzip-compress and AES-256-GCM encrypt arbitrary bytes (used for pre-apply sync recovery
    /// checkpoints per #15 #1). Wire format: `[12-byte IV][ciphertext || 16-byte GCM tag]`.
    pub fn encrypt_gzip_blob(plaintext: &[u8], key: &[u8; 32]) -> Result<Vec<u8>, DomainError> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(plaintext)
            .map_err(|e| DomainError::Crypto(format!("gzip compress failed: {e}")))?;
        let compressed = encoder
            .finish()
            .map_err(|e| DomainError::Crypto(format!("gzip finish failed: {e}")))?;

        let iv = Self::random_iv();
        let ciphertext = Self::encrypt_raw_with_iv(&compressed, key, &iv)?;
        let mut out = Vec::with_capacity(12 + ciphertext.len());
        out.extend_from_slice(&iv);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    /// Decrypt and gunzip a blob produced by `encrypt_gzip_blob`.
    pub fn decrypt_gzip_blob(blob: &[u8], key: &[u8; 32]) -> Result<Vec<u8>, DomainError> {
        if blob.len() < 12 + 16 {
            return Err(DomainError::DecryptionFailed);
        }
        let mut iv = [0u8; 12];
        iv.copy_from_slice(&blob[..12]);
        let compressed = Self::decrypt_raw(&blob[12..], key, &iv)?;

        let mut decoder = GzDecoder::new(compressed.as_slice());
        let mut plaintext = Vec::new();
        decoder
            .read_to_end(&mut plaintext)
            .map_err(|e| DomainError::Crypto(format!("gzip decompress failed: {e}")))?;
        Ok(plaintext)
    }
}

impl CryptoService for WebCryptoCompatibleCrypto {
    fn derive_key(
        &self,
        password: &str,
        salt: &[u8; 32],
        iterations: u32,
    ) -> Result<DerivedMasterKey, DomainError> {
        if iterations == 0 {
            return Err(DomainError::Crypto(
                "PBKDF2 iterations must be greater than zero".into(),
            ));
        }
        let mut raw = Zeroizing::new([0u8; 32]);
        pbkdf2::<Hmac<Sha256>>(password.as_bytes(), salt, iterations, &mut *raw)
            .map_err(|e| DomainError::Crypto(format!("PBKDF2 derivation failed: {e}")))?;
        Ok(DerivedMasterKey {
            raw_key: raw,
            salt: *salt,
            iterations,
        })
    }

    fn verification_hash(&self, key: &DerivedMasterKey) -> String {
        let digest = Sha256::digest(&*key.raw_key);
        BASE64.encode(digest)
    }

    fn verify_password(
        &self,
        password: &str,
        salt_b64: &str,
        iterations: u32,
        expected_hash_b64: &str,
    ) -> bool {
        let Ok(salt_vec) = BASE64.decode(salt_b64) else {
            return false;
        };
        let Ok(salt): Result<[u8; 32], _> = salt_vec.try_into() else {
            return false;
        };
        let iters = if iterations == 0 {
            SyncConstants::PBKDF2_ITERATIONS
        } else {
            iterations
        };
        let Ok(derived) = self.derive_key(password, &salt, iters) else {
            return false;
        };
        constant_time_eq(
            self.verification_hash(&derived).as_bytes(),
            expected_hash_b64.as_bytes(),
        )
    }

    fn encrypt_sync_payload(
        &self,
        payload: &SyncPayload,
        key: &DerivedMasterKey,
        meta: EncryptMeta,
    ) -> Result<SyncedFile, DomainError> {
        let plaintext = serde_json::to_vec(payload)
            .map_err(|e| DomainError::Crypto(format!("serialize sync payload: {e}")))?;
        self.encrypt_sync_bytes(plaintext, key, meta)
    }

    fn decrypt_sync_payload(
        &self,
        file: &SyncedFile,
        password: &str,
    ) -> Result<SyncPayload, DomainError> {
        self.decrypt_cloud_payload(file, password)
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

mod app_lock;
pub use app_lock::AppLockVerifier;

impl WebCryptoCompatibleCrypto {
    /// Compute an OpenSSH-style `SHA256:<base64-no-pad>` fingerprint from a base64 public key blob.
    pub fn openssh_sha256_fingerprint(public_key_b64: &str) -> Option<String> {
        let raw = BASE64.decode(public_key_b64.trim()).ok()?;
        let digest = Sha256::digest(&raw);
        let b64 = base64::engine::general_purpose::STANDARD_NO_PAD.encode(digest);
        Some(format!("SHA256:{b64}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convergent_sync::{
        envelope::{encode, hydrate, materialized_payload},
        legacy::create_from_payload,
        serialization::serialize_convergent_sync_state,
    };
    use crate::models::{KeyCategory, KeySource, KeyType, SshKey};

    #[test]
    fn master_key_config_create_verify_unlock_and_change_password() {
        let crypto = WebCryptoCompatibleCrypto;
        let low_salt = [7u8; 32];
        let low_key = crypto.derive_key("fixture-password", &low_salt, 1000).unwrap();
        let low_cfg = MasterKeyConfig {
            verification_hash: crypto.verification_hash(&low_key),
            salt: BASE64.encode(low_salt),
            kdf: "PBKDF2".into(),
            kdf_iterations: Some(1000),
            created_at: 1,
        };

        assert!(crypto.verify_master_key_config("fixture-password", &low_cfg));
        assert!(!crypto.verify_master_key_config("wrong-password", &low_cfg));

        // 11a2-098: unlock returns exact verified key and rejects password/hash/salt/iterations mismatch + bad base64
        let unlocked = crypto
            .unlock_master_key_config("fixture-password", &low_cfg)
            .expect("valid password unlocks");
        assert_eq!(*unlocked.raw_key, *low_key.raw_key);
        assert_eq!(unlocked.salt, low_salt);
        assert_eq!(unlocked.iterations, 1000);

        assert!(crypto.unlock_master_key_config("wrong-password", &low_cfg).is_none());
        let mut tampered_hash = low_cfg.clone();
        tampered_hash.verification_hash = "tampered".into();
        assert!(crypto.unlock_master_key_config("fixture-password", &tampered_hash).is_none());

        let mut tampered_salt = low_cfg.clone();
        tampered_salt.salt = BASE64.encode([9u8; 32]);
        assert!(crypto.unlock_master_key_config("fixture-password", &tampered_salt).is_none());

        let mut tampered_iters = low_cfg.clone();
        tampered_iters.kdf_iterations = Some(1001);
        assert!(crypto.unlock_master_key_config("fixture-password", &tampered_iters).is_none());

        let mut bad_b64 = low_cfg.clone();
        bad_b64.salt = "%%%".into();
        assert!(crypto.unlock_master_key_config("fixture-password", &bad_b64).is_none());
        assert!(!crypto.verify_master_key_config("fixture-password", &bad_b64));

        // 11a2-097 + 11a2-099: createMasterKeyConfig uses 600k iterations, fallback 0/None -> 600k,
        // and changeMasterPassword rejects wrong old password and generates fresh salt on success.
        let created = crypto.create_master_key_config("old-secret-pw", 12345).unwrap();
        assert_eq!(created.kdf, "PBKDF2");
        assert_eq!(created.kdf_iterations, Some(SyncConstants::PBKDF2_ITERATIONS));
        assert_eq!(created.created_at, 12345);
        assert!(crypto.verify_master_key_config("old-secret-pw", &created));

        for fallback in [None, Some(0)] {
            let mut cfg = created.clone();
            cfg.kdf_iterations = fallback;
            let derived = crypto
                .unlock_master_key_config("old-secret-pw", &cfg)
                .expect("fallback 0/None uses 600,000 iterations");
            assert_eq!(derived.iterations, SyncConstants::PBKDF2_ITERATIONS);
        }

        assert!(crypto
            .change_master_password("wrong-old", "new-secret-pw", &created, 99999)
            .is_none());
        let rotated = crypto
            .change_master_password("old-secret-pw", "new-secret-pw", &created, 99999)
            .expect("valid old password rotates master key config");
        assert_ne!(rotated.salt, created.salt);
        assert_ne!(rotated.verification_hash, created.verification_hash);
        assert_eq!(rotated.created_at, 99999);
        assert!(crypto.verify_master_key_config("new-secret-pw", &rotated));
        assert!(!crypto.verify_master_key_config("old-secret-pw", &rotated));
    }

    #[test]
    fn encrypt_payload_with_password_uses_fresh_salt_and_validates_convergent_envelope() {
        // Port of `infrastructure/services/EncryptionService.convergentSync.test.ts:13-51`
        let crypto = WebCryptoCompatibleCrypto;
        let now = 1_700_000_000_000i64;
        let mut legacy = SyncPayload::default();
        legacy.synced_at = now;
        legacy.keys.push(SshKey {
            id: "key-1".into(),
            label: "Secret key".into(),
            key_type: KeyType::Ed25519,
            private_key: "never-plaintext".into(),
            public_key: None,
            passphrase: None,
            save_passphrase: None,
            source: KeySource::Imported,
            category: KeyCategory::Key,
            certificate: None,
            file_path: None,
            key_size: None,
            created: now,
            order: None,
            extras: BTreeMap::new(),
        });

        // v1 payload omits syncSchemaVersion and generates distinct random salts per encryption
        let meta = EncryptMeta {
            version: 1,
            updated_at: now,
            device_id: "device-a".into(),
            device_name: Some("Device A".into()),
            app_version: "1.0.0".into(),
            sync_schema_version: None,
        };
        let v1_a = crypto
            .encrypt_payload_with_password(&legacy, "correct horse battery staple", meta.clone())
            .unwrap();
        let v1_b = crypto
            .encrypt_payload_with_password(&legacy, "correct horse battery staple", meta.clone())
            .unwrap();
        assert_eq!(v1_a.meta.sync_schema_version, None);
        assert_ne!(
            v1_a.meta.salt, v1_b.meta.salt,
            "every encryption must use a fresh 32-byte salt"
        );
        assert_ne!(v1_a.meta.iv, v1_b.meta.iv);

        // Tampering meta.syncSchemaVersion=2 on a v1 payload must fail closed on decrypt (11a2-096)
        let mut mismatched = v1_a.clone();
        mismatched.meta.sync_schema_version = Some(2);
        assert!(crypto
            .decrypt_sync_payload(&mismatched, "correct horse battery staple")
            .is_err());

        // v2 convergent payload sets syncSchemaVersion=2, hides secrets from meta/payload, and round-trips
        let legacy_val = serde_json::to_value(&legacy).unwrap();
        let state = create_from_payload(&legacy_val, "device-a", now).unwrap();
        let mut v2_doc = materialized_payload(&state, &legacy_val, now).unwrap();
        v2_doc["convergentSync"] = encode(&state, &v2_doc).unwrap();
        let mut v2_meta = meta;
        v2_meta.sync_schema_version = Some(2);
        let file = crypto
            .encrypt_cloud_document_with_password(
                &v2_doc,
                "correct horse battery staple",
                v2_meta,
            )
            .unwrap();
        assert_eq!(file.meta.sync_schema_version, Some(2));
        assert!(!serde_json::to_string(&file.meta)
            .unwrap()
            .contains("never-plaintext"));
        assert!(!file.payload.contains("never-plaintext"));

        let decrypted_doc = crypto
            .decrypt_cloud_document(&file, "correct horse battery staple")
            .unwrap();
        let recovered = hydrate(&decrypted_doc).unwrap();
        assert_eq!(
            serialize_convergent_sync_state(&recovered).unwrap(),
            serialize_convergent_sync_state(&state).unwrap()
        );
        let decrypted_payload = crypto
            .decrypt_sync_payload(&file, "correct horse battery staple")
            .unwrap();
        assert!(decrypted_payload.convergent_sync.is_some());
    }

    #[test]
    fn argon2id_sync_file_roundtrip_master_key_config_and_rejections() {
        let crypto = WebCryptoCompatibleCrypto;
        let now = 1_700_000_000_000i64;
        let mut payload = SyncPayload::default();
        payload.synced_at = now;
        payload.custom_groups.push("Prod/Argon2".into());

        let meta = EncryptMeta {
            version: 7,
            updated_at: now,
            device_id: "device-argon2".into(),
            device_name: Some("Argon2 Box".into()),
            app_version: "1.0.0".into(),
            sync_schema_version: None,
        };

        // 1. Default OWASP Argon2id parameters round-trip
        let file = crypto
            .encrypt_sync_payload_with_argon2id(&payload, "argon2-secret-pass", meta.clone())
            .unwrap();
        assert_eq!(file.meta.kdf, SyncConstants::KDF_ARGON2ID);
        assert_eq!(file.meta.kdf_iterations, Some(ARGON2ID_DEFAULT_ITERATIONS));
        assert_eq!(file.meta.algorithm, SyncConstants::ALGORITHM);
        assert!(file.meta.extras.is_empty());

        let roundtripped = crypto
            .decrypt_sync_payload(&file, "argon2-secret-pass")
            .unwrap();
        assert_eq!(roundtripped.custom_groups, vec!["Prod/Argon2".to_string()]);
        assert_eq!(roundtripped.synced_at, now);

        // Wrong password fails with DecryptionFailed
        assert!(matches!(
            crypto.decrypt_sync_payload(&file, "wrong-password"),
            Err(DomainError::DecryptionFailed)
        ));

        // Tampering KDF header to PBKDF2 fails decryption
        let mut wrong_kdf = file.clone();
        wrong_kdf.meta.kdf = SyncConstants::KDF_PBKDF2.into();
        wrong_kdf.meta.kdf_iterations = Some(1000);
        assert!(matches!(
            crypto.decrypt_sync_payload(&wrong_kdf, "argon2-secret-pass"),
            Err(DomainError::DecryptionFailed)
        ));

        // Unknown KDF fails cleanly
        let mut unknown_kdf = file.clone();
        unknown_kdf.meta.kdf = "scrypt".into();
        assert!(matches!(
            crypto.decrypt_sync_payload(&unknown_kdf, "argon2-secret-pass"),
            Err(DomainError::Crypto(msg)) if msg.contains("unsupported KDF: scrypt")
        ));

        // 2. Explicit custom Argon2id params round-trip via meta.extras and reject out-of-bounds
        let custom_file = crypto
            .encrypt_sync_payload_with_argon2id_params(
                &payload,
                "argon2-custom-pass",
                meta,
                1,
                4_096,
                1,
            )
            .unwrap();
        assert_eq!(custom_file.meta.kdf, "Argon2id");
        assert_eq!(custom_file.meta.kdf_iterations, Some(1));
        assert_eq!(
            custom_file.meta.extras.get("kdfMemoryKiB"),
            Some(&serde_json::json!(4_096))
        );
        let custom_rt = crypto
            .decrypt_sync_payload(&custom_file, "argon2-custom-pass")
            .unwrap();
        assert_eq!(custom_rt.custom_groups, vec!["Prod/Argon2".to_string()]);

        assert!(crypto
            .derive_key_argon2id("pw", &[1u8; 32], 0, 4_096, 1)
            .is_err());
        assert!(crypto
            .derive_key_argon2id("pw", &[1u8; 32], 1, ARGON2ID_MAX_MEMORY_KIB + 1, 1)
            .is_err());

        // 3. MasterKeyConfig with kdf == "Argon2id" verifies & unlocks
        let salt = [42u8; 32];
        let key = crypto
            .derive_key_argon2id(
                "master-argon2",
                &salt,
                ARGON2ID_DEFAULT_ITERATIONS,
                ARGON2ID_DEFAULT_MEMORY_KIB,
                ARGON2ID_DEFAULT_PARALLELISM,
            )
            .unwrap();
        let cfg = MasterKeyConfig {
            verification_hash: crypto.verification_hash(&key),
            salt: BASE64.encode(salt),
            kdf: SyncConstants::KDF_ARGON2ID.into(),
            kdf_iterations: Some(ARGON2ID_DEFAULT_ITERATIONS),
            created_at: now,
        };
        assert!(crypto.verify_master_key_config("master-argon2", &cfg));
        assert!(!crypto.verify_master_key_config("bad-master", &cfg));
        let unlocked = crypto
            .unlock_master_key_config("master-argon2", &cfg)
            .expect("Argon2id MasterKeyConfig unlocks");
        assert_eq!(*unlocked.raw_key, *key.raw_key);
    }
}
