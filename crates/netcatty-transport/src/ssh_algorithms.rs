//! Algorithm names and UI order from Netcatty domain/sshAlgorithmList.ts.
//! Both the per-category editor and SSH negotiation use these defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Kex,
    Cipher,
    Hmac,
    ServerHostKey,
    Compress,
}
pub const CATEGORIES: [Category; 5] = [
    Category::Kex,
    Category::Cipher,
    Category::Hmac,
    Category::ServerHostKey,
    Category::Compress,
];
impl Category {
    pub fn key(self) -> &'static str {
        match self {
            Self::Kex => "kex",
            Self::Cipher => "cipher",
            Self::Hmac => "hmac",
            Self::ServerHostKey => "serverHostKey",
            Self::Compress => "compress",
        }
    }
    pub fn supported(self) -> &'static [&'static str] {
        match self {
            Self::Kex => &[
                "mlkem768x25519-sha256",
                "curve25519-sha256",
                "curve25519-sha256@libssh.org",
                "ecdh-sha2-nistp256",
                "ecdh-sha2-nistp384",
                "ecdh-sha2-nistp521",
                "diffie-hellman-group-exchange-sha256",
                "diffie-hellman-group14-sha256",
                "diffie-hellman-group15-sha512",
                "diffie-hellman-group16-sha512",
                "diffie-hellman-group17-sha512",
                "diffie-hellman-group18-sha512",
                "diffie-hellman-group-exchange-sha1",
                "diffie-hellman-group14-sha1",
                "diffie-hellman-group1-sha1",
            ],
            Self::Cipher => &[
                "chacha20-poly1305@openssh.com",
                "aes128-gcm@openssh.com",
                "aes256-gcm@openssh.com",
                "aes128-gcm",
                "aes256-gcm",
                "aes128-ctr",
                "aes192-ctr",
                "aes256-ctr",
                "aes128-cbc",
                "aes192-cbc",
                "aes256-cbc",
                "3des-cbc",
            ],
            Self::Hmac => &[
                "hmac-sha2-256-etm@openssh.com",
                "hmac-sha2-512-etm@openssh.com",
                "hmac-sha1-etm@openssh.com",
                "hmac-sha2-256",
                "hmac-sha2-512",
                "hmac-sha1",
                "hmac-sha2-256-96",
                "hmac-sha2-512-96",
                "hmac-sha1-96",
                "hmac-md5",
                "hmac-md5-96",
                "hmac-ripemd160",
            ],
            Self::ServerHostKey => &[
                "ssh-ed25519-cert-v01@openssh.com",
                "ecdsa-sha2-nistp256-cert-v01@openssh.com",
                "ecdsa-sha2-nistp384-cert-v01@openssh.com",
                "ecdsa-sha2-nistp521-cert-v01@openssh.com",
                "rsa-sha2-512-cert-v01@openssh.com",
                "rsa-sha2-256-cert-v01@openssh.com",
                "ssh-rsa-cert-v01@openssh.com",
                "ssh-ed25519",
                "ecdsa-sha2-nistp256",
                "ecdsa-sha2-nistp384",
                "ecdsa-sha2-nistp521",
                "rsa-sha2-512",
                "rsa-sha2-256",
                "ssh-rsa",
                "ssh-dss",
            ],
            Self::Compress => &["none", "zlib@openssh.com", "zlib"],
        }
    }
    pub fn modern(self) -> &'static [&'static str] {
        match self {
            Self::Kex => &[
                "mlkem768x25519-sha256",
                "curve25519-sha256",
                "curve25519-sha256@libssh.org",
                "ecdh-sha2-nistp256",
                "ecdh-sha2-nistp384",
                "ecdh-sha2-nistp521",
                "diffie-hellman-group14-sha256",
                "diffie-hellman-group16-sha512",
                "diffie-hellman-group18-sha512",
                "diffie-hellman-group-exchange-sha256",
            ],
            Self::Cipher => &[
                "aes128-gcm@openssh.com",
                "aes256-gcm@openssh.com",
                "aes128-ctr",
                "aes192-ctr",
                "aes256-ctr",
                "chacha20-poly1305@openssh.com",
            ],
            Self::Hmac => &[
                "hmac-sha2-256-etm@openssh.com",
                "hmac-sha2-512-etm@openssh.com",
                "hmac-sha1-etm@openssh.com",
                "hmac-sha2-256",
                "hmac-sha2-512",
                "hmac-sha1",
            ],
            Self::ServerHostKey => &[
                "ssh-ed25519-cert-v01@openssh.com",
                "ecdsa-sha2-nistp256-cert-v01@openssh.com",
                "ecdsa-sha2-nistp384-cert-v01@openssh.com",
                "ecdsa-sha2-nistp521-cert-v01@openssh.com",
                "rsa-sha2-512-cert-v01@openssh.com",
                "rsa-sha2-256-cert-v01@openssh.com",
                "ssh-rsa-cert-v01@openssh.com",
                "ssh-ed25519",
                "ecdsa-sha2-nistp256",
                "ecdsa-sha2-nistp384",
                "ecdsa-sha2-nistp521",
                "rsa-sha2-512",
                "rsa-sha2-256",
                "ssh-rsa",
            ],
            Self::Compress => &["none"],
        }
    }
    pub fn legacy_additions(self) -> &'static [&'static str] {
        match self {
            Self::Kex => &[
                "diffie-hellman-group14-sha1",
                "diffie-hellman-group1-sha1",
                "diffie-hellman-group-exchange-sha1",
            ],
            Self::Cipher => &["aes128-cbc", "aes256-cbc", "3des-cbc"],
            Self::Hmac => &["hmac-md5"],
            Self::ServerHostKey => &["ssh-dss"],
            Self::Compress => &[],
        }
    }
    pub fn defaults(self, legacy_enabled: bool) -> impl Iterator<Item = &'static str> {
        self.modern()
            .iter()
            .chain(if legacy_enabled {
                self.legacy_additions()
            } else {
                &[]
            })
            .copied()
    }
}
