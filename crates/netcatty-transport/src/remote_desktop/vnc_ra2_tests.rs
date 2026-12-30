use super::*;
use crate::remote_desktop::{DesktopRoute, VncSession};
use crate::traits::RemoteDesktopSession;
use tokio::net::TcpListener;

fn hex_decode(s: &str) -> Vec<u8> {
    assert_eq!(s.len() % 2, 0);
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn eax_aes128_matches_official_brw_test_vectors() {
    // Official Bellare-Rogaway-Wagner EAX paper Appendix G test vectors:
    // Vector 1: empty message
    let key = hex_decode("233952dee4d5ed5f9b9c6d6ff80ff478");
    let nonce: [u8; 16] = hex_decode("62ec67f9c3a4a407fcb2a8c49031a8b3")
        .try_into()
        .unwrap();
    let header = hex_decode("6bfb914fd07eae6b");
    let eax = EaxCipher::new(&key).unwrap();
    let (ct, tag) = eax.encrypt(&nonce, &header, &[]);
    assert!(ct.is_empty());
    assert_eq!(hex_encode(&tag), "e037830e8389f27b025a2d6527e79d01");
    assert_eq!(eax.decrypt(&nonce, &header, &ct, &tag), Some(Vec::new()));

    // Vector 4: 5-byte message
    let key = hex_decode("d07cf6cbb7f313bdde66b727afd3c5e8");
    let nonce: [u8; 16] = hex_decode("8408dfff3c1a2b1292dc199e46b7d617")
        .try_into()
        .unwrap();
    let header = hex_decode("33cce2eabff5a79d");
    let msg = hex_decode("90d9104e5a");
    let eax = EaxCipher::new(&key).unwrap();
    let (ct, tag) = eax.encrypt(&nonce, &header, &msg);
    let mut combined = ct.clone();
    combined.extend_from_slice(&tag);
    assert_eq!(
        hex_encode(&combined),
        "bbef1364f14ba56d751df4b1c42b7f909db689f585"
    );
    assert_eq!(eax.decrypt(&nonce, &header, &ct, &tag), Some(msg.clone()));

    // Tampered tag or ciphertext must fail authentication.
    let mut bad_tag = tag;
    bad_tag[0] ^= 0x01;
    assert_eq!(eax.decrypt(&nonce, &header, &ct, &bad_tag), None);
    let mut bad_ct = ct;
    bad_ct[0] ^= 0x80;
    assert_eq!(eax.decrypt(&nonce, &header, &bad_ct, &tag), None);
}

#[test]
fn eax_aes256_roundtrip_multi_block_and_tamper_rejection() {
    let key = [0x5au8; 32];
    let nonce = [0x11u8; 16];
    let header = 42u16.to_be_bytes();
    let plain = b"RealVNC RA2-256 AES-256-EAX multi-block payload check 0123456789";
    let eax = EaxCipher::new(&key).unwrap();
    let (ct, tag) = eax.encrypt(&nonce, &header, plain);
    assert_eq!(ct.len(), plain.len());
    assert_ne!(ct, plain);
    assert_eq!(
        eax.decrypt(&nonce, &header, &ct, &tag).as_deref(),
        Some(plain.as_slice())
    );
    let bad_header = 43u16.to_be_bytes();
    assert_eq!(eax.decrypt(&nonce, &bad_header, &ct, &tag), None);
}

#[test]
fn rsa_pkcs1_v15_encrypt_decrypt_roundtrip_with_aws_lc_rs() {
    let priv_key = PrivateDecryptingKey::generate(KeySize::Rsa2048).unwrap();
    let spki = AsDer::<PublicKeyX509Der>::as_der(&priv_key.public_key()).unwrap();
    let pub_key = PublicKey::from_der(spki.as_ref()).unwrap();
    let (n, e) = parse_pkcs1_rsa_public_key_der(pub_key.as_ref()).unwrap();

    let wire = encode_ra2_public_key(&n, &e, 2048).unwrap();
    assert_eq!(wire.len(), 4 + 2 * 256);
    assert_eq!(u32::from_be_bytes(wire[..4].try_into().unwrap()), 2048);

    let secret = [0x3cu8; 32];
    let ct = rsa_pkcs1_v15_encrypt(&n, &e, 256, &secret).unwrap();
    assert_eq!(ct.len(), 256);

    let dec = Pkcs1PrivateDecryptingKey::new(priv_key).unwrap();
    let mut out = vec![0u8; dec.min_output_size()];
    let plain = dec.decrypt(&ct, &mut out).unwrap();
    assert_eq!(plain, &secret);
}

async fn run_mock_ra2_server(
    listener: TcpListener,
    sec_type: u8,
    subtype: u8,
    expected_user: &'static str,
    expected_pass: &'static str,
    corrupt_server_hash: bool,
) {
    let wide = matches!(sec_type, SEC_RA2_256 | SEC_RA2_NE_256);
    let random_size = if wide { 32 } else { 16 };
    let hash_len = if wide { 32 } else { 20 };

    // Generate server RSA-2048 keypair.
    let server_priv = PrivateDecryptingKey::generate(KeySize::Rsa2048).unwrap();
    let server_spki = AsDer::<PublicKeyX509Der>::as_der(&server_priv.public_key()).unwrap();
    let server_pub = PublicKey::from_der(server_spki.as_ref()).unwrap();
    let (server_n, server_e) = parse_pkcs1_rsa_public_key_der(server_pub.as_ref()).unwrap();
    let server_key_wire = encode_ra2_public_key(&server_n, &server_e, 2048).unwrap();
    let server_dec = Pkcs1PrivateDecryptingKey::new(server_priv).unwrap();

    let (mut tcp, _) = listener.accept().await.unwrap();
    tcp.write_all(b"RFB 003.008\n").await.unwrap();
    let mut cv = [0u8; 12];
    tcp.read_exact(&mut cv).await.unwrap();

    // Offer plaintext VNCAuth (2) alongside the requested RA2 variant so priority selection is exercised too.
    tcp.write_all(&[2, super::super::SEC_VNC_AUTH, sec_type])
        .await
        .unwrap();
    let mut chosen = [0u8; 1];
    tcp.read_exact(&mut chosen).await.unwrap();
    assert_eq!(chosen[0], sec_type);

    // 1. Send server public key.
    tcp.write_all(&server_key_wire).await.unwrap();
    tcp.flush().await.unwrap();

    // 2. Receive client public key + encrypted client random.
    let mut c_bits_buf = [0u8; 4];
    tcp.read_exact(&mut c_bits_buf).await.unwrap();
    let c_bits = u32::from_be_bytes(c_bits_buf);
    assert_eq!(c_bits, 2048);
    let c_size = (c_bits as usize).div_ceil(8);
    let mut c_key_data = vec![0u8; 2 * c_size];
    tcp.read_exact(&mut c_key_data).await.unwrap();
    let mut client_key_wire = Vec::with_capacity(4 + c_key_data.len());
    client_key_wire.extend_from_slice(&c_bits_buf);
    client_key_wire.extend_from_slice(&c_key_data);

    let mut enc_c_len = [0u8; 2];
    tcp.read_exact(&mut enc_c_len).await.unwrap();
    let enc_c_len = u16::from_be_bytes(enc_c_len) as usize;
    let mut enc_c_rand = vec![0u8; enc_c_len];
    tcp.read_exact(&mut enc_c_rand).await.unwrap();

    let mut plain_buf = vec![0u8; server_dec.min_output_size()];
    let client_random = server_dec.decrypt(&enc_c_rand, &mut plain_buf).unwrap().to_vec();
    assert_eq!(client_random.len(), random_size);

    // 3. Encrypt server_random under client's public key and send it.
    let mut server_random = vec![0u8; random_size];
    fill_csprng(&mut server_random).unwrap();
    let enc_s_rand =
        rsa_pkcs1_v15_encrypt(&c_key_data[..c_size], &c_key_data[c_size..], c_size, &server_random)
            .unwrap();
    tcp.write_all(&(enc_s_rand.len() as u16).to_be_bytes())
        .await
        .unwrap();
    tcp.write_all(&enc_s_rand).await.unwrap();
    tcp.flush().await.unwrap();

    // 4. Enable server-side Ra2Stream (swapped keys: server writes with server_key, reads with client_key).
    let client_key = ra2_hash(wide, &[&server_random, &client_random])[..random_size].to_vec();
    let server_key = ra2_hash(wide, &[&client_random, &server_random])[..random_size].to_vec();
    let mut ra2 = Ra2Stream::new(Box::new(tcp), &server_key, &client_key).unwrap();

    // 5. Verify client hash and send server hash.
    let mut client_hash = vec![0u8; hash_len];
    ra2.read_exact(&mut client_hash).await.unwrap();
    let expected_client_hash = ra2_hash(wide, &[&client_key_wire, &server_key_wire]);
    assert_eq!(client_hash, expected_client_hash);

    let mut server_hash = ra2_hash(wide, &[&server_key_wire, &client_key_wire]);
    if corrupt_server_hash {
        server_hash[0] ^= 0xff;
    }
    ra2.write_all(&server_hash).await.unwrap();
    ra2.flush().await.unwrap();
    if corrupt_server_hash {
        return;
    }

    // 6. Send subtype and verify credentials.
    ra2.write_all(&[subtype]).await.unwrap();
    ra2.flush().await.unwrap();

    let mut ulen = [0u8; 1];
    ra2.read_exact(&mut ulen).await.unwrap();
    let mut user = vec![0u8; ulen[0] as usize];
    ra2.read_exact(&mut user).await.unwrap();
    let mut plen = [0u8; 1];
    ra2.read_exact(&mut plen).await.unwrap();
    let mut pass = vec![0u8; plen[0] as usize];
    ra2.read_exact(&mut pass).await.unwrap();
    assert_eq!(String::from_utf8(user).unwrap(), expected_user);
    assert_eq!(String::from_utf8(pass).unwrap(), expected_pass);

    // 7. Switch to plaintext for RA2ne / RA2ne-256 or keep Ra2Stream for RA2 / RA2-256.
    let mut post_stream: Box<dyn DesktopIo> = if matches!(sec_type, SEC_RA2_NE | SEC_RA2_NE_256) {
        ra2.into_inner_checked().unwrap()
    } else {
        Box::new(ra2)
    };

    // 8. SecurityResult OK + RFB ServerInit over the post-auth stream.
    post_stream.write_all(&0u32.to_be_bytes()).await.unwrap();
    post_stream.flush().await.unwrap();

    let mut client_init = [0u8; 1];
    post_stream.read_exact(&mut client_init).await.unwrap();
    let mut init = Vec::new();
    init.extend_from_slice(&800u16.to_be_bytes());
    init.extend_from_slice(&600u16.to_be_bytes());
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16, 0, 0, 0]);
    let name = b"ra2-desktop";
    init.extend_from_slice(&(name.len() as u32).to_be_bytes());
    init.extend_from_slice(name);
    post_stream.write_all(&init).await.unwrap();
    post_stream.flush().await.unwrap();

    // Keep connection open briefly while VncSession sends SetPixelFormat / SetEncodings.
    let mut drain = [0u8; 64];
    let _ = tokio::time::timeout(Duration::from_millis(80), post_stream.read(&mut drain)).await;
}

#[tokio::test]
async fn vnc_ra2_128_full_encrypted_session_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(run_mock_ra2_server(
        listener,
        SEC_RA2,
        1,
        "ra2-user",
        "ra2-secret",
        false,
    ));

    let cfg = VncConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: Some("ra2-user".into()),
        password: Some("ra2-secret".into()),
        connect_timeout_secs: 5,
        ..Default::default()
    };
    let session = VncSession::connect_over(cfg, None, DesktopRoute::Direct)
        .await
        .unwrap();
    assert_eq!(session.security_label(), Some("RA2"));
    assert_eq!(session.dimensions(), (800, 600));
    let _ = session.close().await;
    server.await.unwrap();
}

#[tokio::test]
async fn vnc_ra2_256_password_only_encrypted_session_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(run_mock_ra2_server(
        listener,
        SEC_RA2_256,
        2,
        "",
        "pass-256",
        false,
    ));

    let cfg = VncConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: Some("ignored-for-subtype-2".into()),
        password: Some("pass-256".into()),
        connect_timeout_secs: 5,
        ..Default::default()
    };
    let session = VncSession::connect_over(cfg, None, DesktopRoute::Direct)
        .await
        .unwrap();
    assert_eq!(session.security_label(), Some("RA2-256"));
    assert_eq!(session.dimensions(), (800, 600));
    let _ = session.close().await;
    server.await.unwrap();
}

#[tokio::test]
async fn vnc_ra2ne_and_ra2ne_256_drop_cipher_after_credentials() {
    for (sec_type, expected_label) in [(SEC_RA2_NE, "RA2ne"), (SEC_RA2_NE_256, "RA2ne-256")] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(run_mock_ra2_server(
            listener,
            sec_type,
            1,
            "alice",
            "wonderland",
            false,
        ));
        let cfg = VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: Some("alice".into()),
            password: Some("wonderland".into()),
            connect_timeout_secs: 5,
            ..Default::default()
        };
        let session = VncSession::connect_over(cfg, None, DesktopRoute::Direct)
            .await
            .unwrap();
        assert_eq!(session.security_label(), Some(expected_label));
        assert_eq!(session.dimensions(), (800, 600));
        let _ = session.close().await;
        server.await.unwrap();
    }
}

#[tokio::test]
async fn vnc_ra2_rejects_mismatched_server_key_hash() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(run_mock_ra2_server(
        listener,
        SEC_RA2,
        1,
        "alice",
        "secret",
        true,
    ));

    let cfg = VncConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: Some("alice".into()),
        password: Some("secret".into()),
        connect_timeout_secs: 5,
        ..Default::default()
    };
    let err = VncSession::connect_over(cfg, None, DesktopRoute::Direct)
        .await
        .err()
        .expect("corrupted server hash must fail handshake");
    assert!(
        matches!(err, TransportError::Protocol(ref msg) if msg.contains("server hash")),
        "unexpected error: {err:?}"
    );
    server.await.unwrap();
}
