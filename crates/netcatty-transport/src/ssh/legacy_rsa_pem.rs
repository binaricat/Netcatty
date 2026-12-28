//! Import traditional RSA PEM files written by OpenSSL and ssh-keygen.
//! russh 0.65 only recognizes AES-128-CBC and otherwise parses ciphertext as DER.
use super::{decode_hex, PrivateKeyNormalizeError as Error, BASE64};
use base64::Engine as _;
use pem_cbc::cipher::{block_padding::Pkcs7, BlockModeDecrypt, KeyIvInit};
use zeroize::Zeroizing;

const BEGIN: &str = "-----BEGIN RSA PRIVATE KEY-----";
const END: &str = "-----END RSA PRIVATE KEY-----";

pub(super) fn has_headers(pem: &str) -> bool {
    pem.starts_with(BEGIN) && pem.contains(':')
}

fn invalid() -> Error {
    Error::Invalid("Malformed traditional RSA PEM".into())
}

fn locked() -> Error {
    Error::Passphrase("Unable to unlock traditional RSA PEM".into())
}

pub(super) fn unlock(pem: &str, passphrase: Option<&str>) -> Result<Zeroizing<String>, Error> {
    let mut lines = pem.lines();
    if lines.next() != Some(BEGIN) || lines.next() != Some("Proc-Type: 4,ENCRYPTED") {
        return Err(invalid());
    }
    let (cipher, hex) = lines
        .next()
        .and_then(|line| line.strip_prefix("DEK-Info: "))
        .and_then(|info| info.split_once(','))
        .ok_or_else(invalid)?;
    let block_size = match cipher {
        "AES-128-CBC" | "AES-192-CBC" | "AES-256-CBC" => 16,
        "DES-EDE3-CBC" => 8,
        _ => {
            return Err(Error::Unsupported(
                "Unsupported traditional RSA PEM cipher".into(),
            ))
        }
    };
    if hex.len() != block_size * 2
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
        || lines.next() != Some("")
    {
        return Err(invalid());
    }
    let iv = decode_hex(hex).map_err(|_| invalid())?;
    let mut body = Zeroizing::new(String::with_capacity(pem.len()));
    loop {
        match lines.next() {
            Some(END) => break,
            Some(line) if !line.is_empty() => body.push_str(line),
            _ => return Err(invalid()),
        }
    }
    if lines.next().is_some() {
        return Err(invalid());
    }
    let mut bytes = Zeroizing::new(BASE64.decode(body.as_bytes()).map_err(|_| invalid())?);
    if bytes.is_empty() || bytes.len() % block_size != 0 {
        return Err(invalid());
    }
    let pass = passphrase.ok_or_else(locked)?;
    // Traditional PEM uses EVP_BytesToKey with MD5, one iteration and
    // the first eight IV bytes as salt. Only used for reading existing keys.
    let mut key = Zeroizing::new([0u8; 32]);
    for start in [0, 16] {
        let mut digest = md5::Context::new();
        digest.consume(&key[..start]);
        digest.consume(pass.as_bytes());
        digest.consume(&iv[..8]);
        key[start..start + 16].copy_from_slice(&digest.finalize().0);
    }
    let der = match cipher {
        "AES-128-CBC" => pem_cbc::Decryptor::<pem_aes::Aes128>::new_from_slices(&key[..16], &iv)
            .map_err(|_| invalid())?
            .decrypt_padded::<Pkcs7>(&mut bytes),
        "AES-192-CBC" => pem_cbc::Decryptor::<pem_aes::Aes192>::new_from_slices(&key[..24], &iv)
            .map_err(|_| invalid())?
            .decrypt_padded::<Pkcs7>(&mut bytes),
        "AES-256-CBC" => pem_cbc::Decryptor::<pem_aes::Aes256>::new_from_slices(&key[..], &iv)
            .map_err(|_| invalid())?
            .decrypt_padded::<Pkcs7>(&mut bytes),
        "DES-EDE3-CBC" => pem_cbc::Decryptor::<des::TdesEde3>::new_from_slices(&key[..24], &iv)
            .map_err(|_| invalid())?
            .decrypt_padded::<Pkcs7>(&mut bytes),
        _ => return Err(invalid()),
    }
    .map_err(|_| locked())?;

    // Valid padding alone does not prove the password was correct. Require
    // russh's normal PKCS#1 validation and never expose decrypted bytes in errors.
    let mut out = Zeroizing::new(String::with_capacity(der.len() * 2 + 80));
    out.push_str(BEGIN);
    out.push('\n');
    for chunk in der.chunks(48) {
        BASE64.encode_string(chunk, &mut out);
        out.push('\n');
    }
    out.push_str(END);
    out.push('\n');
    russh::keys::decode_secret_key(&out, None).map_err(|_| locked())?;
    Ok(out)
}
