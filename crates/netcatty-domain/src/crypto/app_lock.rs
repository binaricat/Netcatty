//! The application lock uses the Electron v1 record. It has a different
//! password verification contract from the cloud master key.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AppLockVerifier {
    pub version: u8,
    pub algorithm: String,
    pub iterations: u32,
    #[serde(rename = "salt")]
    pub salt_b64: String,
    #[serde(rename = "hash")]
    pub verification_hash_b64: String,
}

impl AppLockVerifier {
    pub fn valid(&self) -> bool {
        self.version == 1
            && self.algorithm == "PBKDF2-SHA256"
            && (100_000..=2_000_000).contains(&self.iterations)
            && BASE64.decode(&self.salt_b64).is_ok_and(|s| s.len() == 16)
            && BASE64
                .decode(&self.verification_hash_b64)
                .is_ok_and(|h| h.len() == 32)
    }
}

fn derive(
    password: &str,
    salt: &[u8],
    iterations: u32,
) -> Result<Zeroizing<[u8; 32]>, DomainError> {
    let mut key = Zeroizing::new([0u8; 32]);
    pbkdf2::<Hmac<Sha256>>(password.as_bytes(), salt, iterations, &mut *key)
        .map_err(|e| DomainError::Crypto(e.to_string()))?;
    Ok(key)
}

impl WebCryptoCompatibleCrypto {
    pub fn create_app_lock_verifier(
        &self,
        password: &str,
        iterations: u32,
    ) -> Result<AppLockVerifier, DomainError> {
        if password.is_empty() || iterations > 2_000_000 {
            return Err(DomainError::Validation(
                "Invalid application lock settings".into(),
            ));
        }
        let iterations = if iterations == 0 {
            SyncConstants::PBKDF2_ITERATIONS
        } else {
            iterations.max(100_000)
        };
        let mut salt = [0u8; 16];
        rand::rng().fill_bytes(&mut salt);
        let key = derive(password, &salt, iterations)?;
        Ok(AppLockVerifier {
            version: 1,
            algorithm: "PBKDF2-SHA256".into(),
            iterations,
            salt_b64: BASE64.encode(salt),
            verification_hash_b64: BASE64.encode(&*key),
        })
    }

    pub fn verify_app_lock(&self, password: &str, verifier: &AppLockVerifier) -> bool {
        if password.is_empty() || !verifier.valid() {
            return false;
        }
        let (Ok(salt), Ok(hash)) = (
            BASE64.decode(&verifier.salt_b64),
            BASE64.decode(&verifier.verification_hash_b64),
        ) else {
            return false;
        };
        derive(password, &salt, verifier.iterations).is_ok_and(|key| constant_time_eq(&*key, &hash))
    }
}
