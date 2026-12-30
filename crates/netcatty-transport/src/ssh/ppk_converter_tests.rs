use super::*;
use aes::cipher::BlockEncryptMut;
use russh::keys::ssh_key;

type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;

fn build_ppk_fixture(
    version: u8,
    key_type: &str,
    encryption: &str,
    comment: &str,
    public_blob: &[u8],
    raw_private_blob: &[u8],
    passphrase: Option<&str>,
) -> String {
    let mut padded_private = raw_private_blob.to_vec();
    if encryption != "none" {
        let rem = padded_private.len() % 16;
        if rem != 0 {
            padded_private.resize(padded_private.len() + (16 - rem), 0);
        }
    }

    let mut mac_payload = Vec::new();
    push_ssh_string(&mut mac_payload, key_type.as_bytes());
    push_ssh_string(&mut mac_payload, encryption.as_bytes());
    push_ssh_string(&mut mac_payload, comment.as_bytes());
    push_ssh_string(&mut mac_payload, public_blob);
    push_ssh_string(&mut mac_payload, &padded_private);

    let mut extra_headers = String::new();
    let (encrypted_private, mac_hex) = match (version, encryption) {
        (2, "none") => {
            let mac_key = Sha1::digest(PPK_V2_MAC_KEY_PREFIX);
            let mut mac = <HmacSha1 as Mac>::new_from_slice(&mac_key).unwrap();
            mac.update(&mac_payload);
            (padded_private.clone(), hex_encode(&mac.finalize().into_bytes()))
        }
        (2, "aes256-cbc") => {
            let pass = passphrase.unwrap().as_bytes();
            let mut h0 = Sha1::new();
            h0.update(0u32.to_be_bytes());
            h0.update(pass);
            let d0 = h0.finalize();
            let mut h1 = Sha1::new();
            h1.update(1u32.to_be_bytes());
            h1.update(pass);
            let d1 = h1.finalize();
            let mut key = [0u8; 32];
            key[..20].copy_from_slice(&d0);
            key[20..].copy_from_slice(&d1[..12]);
            let iv = [0u8; 16];
            let mut enc = padded_private.clone();
            Aes256CbcEnc::new((&key).into(), (&iv).into())
                .encrypt_padded_mut::<NoPadding>(&mut enc, padded_private.len())
                .unwrap();

            let mut mk = Sha1::new();
            mk.update(PPK_V2_MAC_KEY_PREFIX);
            mk.update(pass);
            let mut mac = <HmacSha1 as Mac>::new_from_slice(&mk.finalize()).unwrap();
            mac.update(&mac_payload);
            (enc, hex_encode(&mac.finalize().into_bytes()))
        }
        (3, "none") => {
            let mut mac = <HmacSha256 as Mac>::new_from_slice(&[]).unwrap();
            mac.update(&mac_payload);
            (padded_private.clone(), hex_encode(&mac.finalize().into_bytes()))
        }
        (3, "aes256-cbc") => {
            let salt = [0x42u8; 16];
            let params = Argon2Params::new(64, 2, 1, Some(80)).unwrap();
            let argon2 = Argon2::new(Argon2Alg::Argon2id, Argon2Version::V0x13, params);
            let mut derived = [0u8; 80];
            argon2
                .hash_password_into(passphrase.unwrap().as_bytes(), &salt, &mut derived)
                .unwrap();
            let mut enc = padded_private.clone();
            Aes256CbcEnc::new((&derived[0..32]).into(), (&derived[32..48]).into())
                .encrypt_padded_mut::<NoPadding>(&mut enc, padded_private.len())
                .unwrap();
            let mut mac = <HmacSha256 as Mac>::new_from_slice(&derived[48..80]).unwrap();
            mac.update(&mac_payload);
            extra_headers = format!(
                "Key-Derivation: Argon2id\nArgon2-Memory: 64\nArgon2-Passes: 2\nArgon2-Parallelism: 1\nArgon2-Salt: {}\n",
                hex_encode(&salt)
            );
            (enc, hex_encode(&mac.finalize().into_bytes()))
        }
        _ => panic!("unsupported test combo"),
    };

    let pub_b64 = BASE64.encode(public_blob);
    let priv_b64 = BASE64.encode(&encrypted_private);
    let pub_lines: Vec<&str> = pub_b64.as_bytes().chunks(64).map(|c| std::str::from_utf8(c).unwrap()).collect();
    let priv_lines: Vec<&str> = priv_b64.as_bytes().chunks(64).map(|c| std::str::from_utf8(c).unwrap()).collect();

    format!(
        "PuTTY-User-Key-File-{version}: {key_type}\n\
         Encryption: {encryption}\n\
         Comment: {comment}\n\
         Public-Lines: {}\n\
         {}\n\
         {extra_headers}\
         Private-Lines: {}\n\
         {}\n\
         Private-MAC: {mac_hex}\n",
        pub_lines.len(),
        pub_lines.join("\n"),
        priv_lines.len(),
        priv_lines.join("\n")
    )
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn ed25519_blobs_from_seed(seed: [u8; 32]) -> (Vec<u8>, Vec<u8>) {
    let kp = ssh_key::private::Ed25519Keypair::from_seed(&seed);
    let pub_key = kp.public.as_ref();
    let mut pub_blob = Vec::new();
    push_ssh_string(&mut pub_blob, b"ssh-ed25519");
    push_ssh_string(&mut pub_blob, pub_key);

    let mut priv_blob = Vec::new();
    push_ssh_string(&mut priv_blob, &seed);
    (pub_blob, priv_blob)
}

#[test]
fn converts_unencrypted_and_encrypted_ppk_v2_and_v3_ed25519_with_bom_and_crlf() {
    let (pub_blob, priv_blob) = ed25519_blobs_from_seed([7u8; 32]);

    // PPK v2 unencrypted with UTF-8 BOM + CRLF
    let ppk_v2_plain = format!(
        "\u{FEFF}{}",
        build_ppk_fixture(2, "ssh-ed25519", "none", "demo-v2", &pub_blob, &priv_blob, None)
            .replace('\n', "\r\n")
    );
    assert!(is_ppk_private_key(&ppk_v2_plain));
    let (pem_v2, pass_v2) = normalize_private_key_for_ssh(&ppk_v2_plain, None).unwrap();
    assert!(pass_v2.is_none());
    let decoded = russh::keys::decode_secret_key(&pem_v2, None).unwrap();
    assert_eq!(decoded.algorithm().as_str(), "ssh-ed25519");
    assert_eq!(decoded.comment().as_str_lossy(), "demo-v2");

    // PPK v2 encrypted (AES-256-CBC + double SHA-1 + HMAC-SHA1)
    let ppk_v2_enc = build_ppk_fixture(
        2,
        "ssh-ed25519",
        "aes256-cbc",
        "enc-v2",
        &pub_blob,
        &priv_blob,
        Some("secret-v2"),
    );
    assert!(matches!(
        normalize_private_key_for_ssh(&ppk_v2_enc, None),
        Err(PrivateKeyNormalizeError::Passphrase(_))
    ));
    assert!(matches!(
        normalize_private_key_for_ssh(&ppk_v2_enc, Some("wrong")),
        Err(PrivateKeyNormalizeError::Passphrase(_))
    ));
    let (pem_v2_dec, _) =
        normalize_private_key_for_ssh(&ppk_v2_enc, Some("secret-v2")).unwrap();
    let decoded_v2_enc = russh::keys::decode_secret_key(&pem_v2_dec, None).unwrap();
    assert_eq!(decoded_v2_enc.comment().as_str_lossy(), "enc-v2");

    // PPK v3 unencrypted (HMAC-SHA256)
    let ppk_v3_plain = build_ppk_fixture(
        3,
        "ssh-ed25519",
        "none",
        "demo-v3",
        &pub_blob,
        &priv_blob,
        None,
    );
    let (pem_v3, _) = normalize_private_key_for_ssh(&ppk_v3_plain, None).unwrap();
    let decoded_v3 = russh::keys::decode_secret_key(&pem_v3, None).unwrap();
    assert_eq!(decoded_v3.comment().as_str_lossy(), "demo-v3");

    // PPK v3 encrypted (Argon2id 80-byte derivation + AES-256-CBC + HMAC-SHA256)
    let ppk_v3_enc = build_ppk_fixture(
        3,
        "ssh-ed25519",
        "aes256-cbc",
        "enc-v3",
        &pub_blob,
        &priv_blob,
        Some("secret-v3"),
    );
    assert!(matches!(
        normalize_private_key_for_ssh(&ppk_v3_enc, Some("bad")),
        Err(PrivateKeyNormalizeError::Passphrase(_))
    ));
    let (pem_v3_dec, _) =
        normalize_private_key_for_ssh(&ppk_v3_enc, Some("secret-v3")).unwrap();
    let decoded_v3_enc = russh::keys::decode_secret_key(&pem_v3_dec, None).unwrap();
    assert_eq!(decoded_v3_enc.comment().as_str_lossy(), "enc-v3");
}

#[test]
fn converts_ppk_v3_rsa_key_to_valid_openssh_pem() {
    // Generate a real 2048-bit RSA key via ssh-keygen in a temp dir and pack it in PPK wire order:
    // public: ssh-rsa, e, n; private: d, p, q, iqmp.
    let dir = tempfile::tempdir().unwrap();
    let key_path = dir.path().join("id_rsa_test");
    let status = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "rsa", "-b", "2048", "-N", "", "-f"])
        .arg(&key_path)
        .status()
        .expect("ssh-keygen should be available");
    assert!(status.success(), "ssh-keygen failed");
    let generated_pem = std::fs::read_to_string(&key_path).unwrap();
    let priv_key = russh::keys::decode_secret_key(&generated_pem, None).unwrap();
    let rsa_kp = priv_key.key_data().rsa().unwrap();
    let mut pub_blob = Vec::new();
    push_ssh_string(&mut pub_blob, b"ssh-rsa");
    push_ssh_string(&mut pub_blob, rsa_kp.public().e().as_bytes());
    push_ssh_string(&mut pub_blob, rsa_kp.public().n().as_bytes());

    let mut priv_blob = Vec::new();
    push_ssh_string(&mut priv_blob, rsa_kp.private().d().as_bytes());
    push_ssh_string(&mut priv_blob, rsa_kp.private().p().as_bytes());
    push_ssh_string(&mut priv_blob, rsa_kp.private().q().as_bytes());
    push_ssh_string(&mut priv_blob, rsa_kp.private().iqmp().as_bytes());

    let ppk = build_ppk_fixture(
        3,
        "ssh-rsa",
        "aes256-cbc",
        "rsa-ppk-v3",
        &pub_blob,
        &priv_blob,
        Some("rsa-pass"),
    );
    let (pem, _) = normalize_private_key_for_ssh(&ppk, Some("rsa-pass")).unwrap();
    let decoded = russh::keys::decode_secret_key(&pem, None).unwrap();
    assert_eq!(decoded.comment().as_str_lossy(), "rsa-ppk-v3");
    assert!(decoded.algorithm().is_rsa());
}

#[test]
fn normalizer_rejects_public_keys_and_invalid_blobs_cleanly() {
    assert!(matches!(
        normalize_private_key_for_ssh("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA test@host", None),
        Err(PrivateKeyNormalizeError::Invalid(_))
    ));
    assert!(matches!(
        normalize_private_key_for_ssh("not a private key at all", None),
        Err(PrivateKeyNormalizeError::Invalid(_))
    ));
}

#[test]
fn rejects_out_of_bounds_ppk_v3_argon2_work_factors_and_salt() {
    let (pub_blob, priv_blob) = ed25519_blobs_from_seed([9u8; 32]);
    let base = build_ppk_fixture(
        3,
        "ssh-ed25519",
        "aes256-cbc",
        "bounds",
        &pub_blob,
        &priv_blob,
        Some("pw"),
    );

    let huge_mem = base.replace("Argon2-Memory: 64", "Argon2-Memory: 1048576");
    assert!(matches!(
        normalize_private_key_for_ssh(&huge_mem, Some("pw")),
        Err(PrivateKeyNormalizeError::Unsupported(_))
    ));

    let low_mem = base.replace("Argon2-Memory: 64", "Argon2-Memory: 4");
    assert!(matches!(
        normalize_private_key_for_ssh(&low_mem, Some("pw")),
        Err(PrivateKeyNormalizeError::Unsupported(_))
    ));

    let huge_passes = base.replace("Argon2-Passes: 2", "Argon2-Passes: 200");
    assert!(matches!(
        normalize_private_key_for_ssh(&huge_passes, Some("pw")),
        Err(PrivateKeyNormalizeError::Unsupported(_))
    ));

    let huge_parallelism = base.replace("Argon2-Parallelism: 1", "Argon2-Parallelism: 8");
    assert!(matches!(
        normalize_private_key_for_ssh(&huge_parallelism, Some("pw")),
        Err(PrivateKeyNormalizeError::Unsupported(_))
    ));

    let short_salt = base.replace(
        "Argon2-Salt: 42424242424242424242424242424242",
        "Argon2-Salt: 42424242",
    );
    assert!(matches!(
        normalize_private_key_for_ssh(&short_salt, Some("pw")),
        Err(PrivateKeyNormalizeError::Invalid(_))
    ));

    let long_salt = base.replace(
        "Argon2-Salt: 42424242424242424242424242424242",
        &format!("Argon2-Salt: {}", "42".repeat(65)),
    );
    assert!(matches!(
        normalize_private_key_for_ssh(&long_salt, Some("pw")),
        Err(PrivateKeyNormalizeError::Invalid(_))
    ));
}

#[test]
fn repairs_malformed_pem_with_escaped_newlines_spaces_and_indentation() {
    let (pub_blob, priv_blob) = ed25519_blobs_from_seed([11u8; 32]);
    let ppk = build_ppk_fixture(3, "ssh-ed25519", "none", "repair-me", &pub_blob, &priv_blob, None);
    let (clean_pem, _) = normalize_private_key_for_ssh(&ppk, None).unwrap();

    // 1. Escaped literal `\n`
    let escaped = clean_pem.replace('\n', "\\n");
    let (repaired_escaped, _) = normalize_private_key_for_ssh(&escaped, None).unwrap();
    let decoded = russh::keys::decode_secret_key(&repaired_escaped, None).unwrap();
    assert_eq!(decoded.comment().as_str_lossy(), "repair-me");

    // 2. Single-line collapsed with spaces
    let single_line = clean_pem.replace('\n', " ");
    let (repaired_single, _) = normalize_private_key_for_ssh(&single_line, None).unwrap();
    let decoded2 = russh::keys::decode_secret_key(&repaired_single, None).unwrap();
    assert_eq!(decoded2.comment().as_str_lossy(), "repair-me");

    // 3. Indented lines
    let indented: String = clean_pem
        .lines()
        .map(|l| format!("    {l}\n"))
        .collect();
    let (repaired_indented, _) = normalize_private_key_for_ssh(&indented, None).unwrap();
    let decoded3 = russh::keys::decode_secret_key(&repaired_indented, None).unwrap();
    assert_eq!(decoded3.comment().as_str_lossy(), "repair-me");

    // 4. Encrypted legacy PEM headers (Proc-Type / DEK-Info) must NOT be rewritten
    let legacy_enc = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,0123456789ABCDEF\n\nAAAA\n-----END RSA PRIVATE KEY-----\n";
    assert!(repair_malformed_pem(legacy_enc).is_none());
}

#[test]
fn traditional_rsa_pem_uses_dek_info_and_retries_only_unlock_failures() {
    use pem_cbc::cipher::{block_padding::Pkcs7, BlockModeEncrypt, KeyIvInit};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rsa");
    let status = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "rsa", "-b", "2048", "-m", "PEM", "-N", "", "-f"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let plain = Zeroizing::new(std::fs::read_to_string(path).unwrap());
    let expected = russh::keys::decode_secret_key(&plain, None).unwrap();
    let body = Zeroizing::new(
        plain
            .lines()
            .filter(|line| !line.starts_with('-'))
            .collect::<String>(),
    );
    let mut bytes = Zeroizing::new(BASE64.decode(body.as_bytes()).unwrap());
    let len = bytes.len();
    bytes.resize(len + 16, 0);

    // Independent compatibility vector from OpenSSL enc -aes-256-cbc -md md5
    // -S 0102030405060708 -pass pass:fixture-only -P. No static private key.
    let key =
        decode_hex("CC8BFFEE1217F049DBA28CC225CCB4AE90D14EA3DD2FE04411934A28AA1CE036").unwrap();
    let iv = "0102030405060708090A0B0C0D0E0F10";
    let ct = pem_cbc::Encryptor::<pem_aes::Aes256>::new_from_slices(&key, &decode_hex(iv).unwrap())
        .unwrap()
        .encrypt_padded::<Pkcs7>(&mut bytes, len)
        .unwrap();
    let pem = format!(
        "\u{feff}-----BEGIN RSA PRIVATE KEY-----\r\nProc-Type: 4,ENCRYPTED\r\nDEK-Info: AES-256-CBC,{iv}\r\n\r\n{}\r\n-----END RSA PRIVATE KEY-----\r\n",
        BASE64.encode(ct)
    );
    for pass in [None, Some("wrong")] {
        assert!(matches!(
            normalize_private_key_for_ssh(&pem, pass),
            Err(PrivateKeyNormalizeError::Passphrase(_))
        ));
    }
    let (normalized, pass) = normalize_private_key_for_ssh(&pem, Some("fixture-only")).unwrap();
    assert!(pass.is_none());
    let decoded = russh::keys::decode_secret_key(&normalized, None).unwrap();
    assert_eq!(
        decoded.public_key().key_data(),
        expected.public_key().key_data()
    );
    for malformed in [
        pem.replace(iv, "00"),
        pem.replace(iv, &"zz".repeat(16)),
        pem.replace("Proc-Type: 4,ENCRYPTED", ""),
        pem.replace("-----END RSA PRIVATE KEY-----", ""),
    ] {
        assert!(matches!(
            normalize_private_key_for_ssh(&malformed, None),
            Err(PrivateKeyNormalizeError::Invalid(_))
        ));
    }
    assert!(matches!(
        normalize_private_key_for_ssh(&pem.replace("AES-256-CBC", "UNKNOWN"), None),
        Err(PrivateKeyNormalizeError::Unsupported(_))
    ));
}

#[test]
fn pkcs8_passphrase_follows_the_key_after_pem_repair() {
    let key: ssh_key::PrivateKey = ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]).into();
    let mut encrypted = Vec::new();
    russh::keys::encode_pkcs8_pem_encrypted(&key, b"fixture", 2048, &mut encrypted).unwrap();
    let encrypted = String::from_utf8(encrypted).unwrap().replace('\n', "\\n");
    assert!(matches!(
        normalize_private_key_for_ssh(&encrypted, None),
        Err(PrivateKeyNormalizeError::Passphrase(_))
    ));
    let (pem, pass) = normalize_private_key_for_ssh(&encrypted, Some("fixture")).unwrap();
    let decoded = russh::keys::decode_secret_key(&pem, pass.as_deref()).unwrap();
    assert_eq!(decoded.public_key(), key.public_key());

    let mut plain = Vec::new();
    russh::keys::encode_pkcs8_pem(&key, &mut plain).unwrap();
    let plain = String::from_utf8(plain).unwrap();
    let (pem, pass) = normalize_private_key_for_ssh(&plain, Some("stale")).unwrap();
    assert!(pass.is_none());
    assert_eq!(russh::keys::decode_secret_key(&pem, None).unwrap().public_key(), key.public_key());

    let invalid = "-----BEGIN ENCRYPTED PRIVATE KEY-----\nMAA=\n-----END ENCRYPTED PRIVATE KEY-----";
    assert!(!matches!(
        normalize_private_key_for_ssh(invalid, None),
        Err(PrivateKeyNormalizeError::Passphrase(_))
    ));
}
