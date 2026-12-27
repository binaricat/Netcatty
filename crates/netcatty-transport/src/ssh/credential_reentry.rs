use super::*;
use netcatty_domain::credentials::is_encrypted_credential_placeholder as encrypted;
use netcatty_domain::ssh_login::LoginPromptReason;

fn has_placeholder(host: &SshConnectConfig) -> bool {
    encrypted(host.password.as_deref())
        || host.keys.iter().any(|key| {
            encrypted(key.private_key_pem.as_deref()) || encrypted(key.passphrase.as_deref())
        })
}

async fn prepare_host(
    host: &mut SshConnectConfig,
    events: &async_channel::Sender<TransportEvent>,
    interactive: bool,
) -> Result<(), TransportError> {
    let encrypted_password = encrypted(host.password.as_deref());
    let encrypted_key = host
        .keys
        .iter()
        .any(|key| encrypted(key.private_key_pem.as_deref()));
    if encrypted_password {
        host.password = None;
    }
    for key in &mut host.keys {
        if encrypted(key.private_key_pem.as_deref()) {
            key.private_key_pem = None;
        }
        if encrypted(key.passphrase.as_deref()) {
            key.passphrase = None;
        }
    }
    host.keys
        .retain(|key| key.private_key_pem.is_some() || key.private_key_path.is_some());
    let needs_reentry = match host.auth_method {
        SshAuthMethod::Password => encrypted_password,
        SshAuthMethod::Key | SshAuthMethod::Certificate => {
            encrypted_key
                && host.keys.is_empty()
                && !host.use_ssh_agent
                && host.password.as_deref().is_none_or(str::is_empty)
        }
        _ => false,
    };
    if !needs_reentry {
        return Ok(());
    }
    if !interactive {
        return Err(TransportError::Auth(
            "Saved credentials cannot be decrypted on this device.".into(),
        ));
    }
    let (respond, response) = async_channel::bounded(1);
    events
        .send(TransportEvent::Prompt(AuthPrompt::Password {
            reason: LoginPromptReason::Unavailable,
            prompt: format!("Credentials for {}@{}:", host.username, host.hostname),
            username: host.username.clone(),
            hostname: host.hostname.clone(),
            port: host.port,
            respond,
        }))
        .await
        .map_err(|_| TransportError::Cancelled)?;
    let answer = response
        .recv()
        .await
        .ok()
        .flatten()
        .ok_or(TransportError::Cancelled)?;
    host.set_login(&answer);
    if has_placeholder(host) {
        return Err(TransportError::Auth(
            "The selected credential is unavailable on this device.".into(),
        ));
    }
    Ok(())
}

pub(super) async fn prepare<'a>(
    config: &'a SshConnectConfig,
    events: &async_channel::Sender<TransportEvent>,
    interactive: bool,
) -> Result<Cow<'a, SshConnectConfig>, TransportError> {
    if !std::iter::once(config)
        .chain(config.jump_chain.iter())
        .any(has_placeholder)
    {
        return Ok(Cow::Borrowed(config));
    }
    let mut config = config.clone();
    prepare_host(&mut config, events, interactive).await?;
    for jump in &mut config.jump_chain {
        prepare_host(jump, events, interactive).await?;
    }
    Ok(Cow::Owned(config))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD_DEVICE_SECRET: &str = "enc:v1:djEwAAAAAAAAAAAAAAAAAAAAAA==";

    #[tokio::test]
    async fn leaves_literal_prefixes_and_usable_alternate_keys_alone() {
        let (tx, rx) = async_channel::unbounded();
        let mut config = SshConnectConfig::default();
        config.password = Some("enc:v1:literal user password".into());
        assert!(matches!(
            prepare(&config, &tx, true).await.unwrap(),
            Cow::Borrowed(_)
        ));
        config.auth_method = SshAuthMethod::Key;
        config.password = None;
        config.keys = vec![SshKeyMaterial {
            key_id: None,
            label: "Referenced key".into(),
            private_key_pem: Some(OLD_DEVICE_SECRET.into()),
            private_key_path: Some("fixture-key".into()),
            certificate_openssh: None,
            passphrase: Some(OLD_DEVICE_SECRET.into()),
        }];
        let prepared = prepare(&config, &tx, true).await.unwrap();
        assert_eq!(
            prepared.keys[0].private_key_path,
            config.keys[0].private_key_path
        );
        assert!(
            prepared.keys[0].private_key_pem.is_none() && prepared.keys[0].passphrase.is_none()
        );
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn unavailable_jump_key_identifies_its_endpoint_and_never_reuses_the_target_login() {
        let (tx, rx) = async_channel::unbounded();
        let mut jump = SshConnectConfig::default();
        jump.hostname = "jump.invalid".into();
        jump.port = 2222;
        jump.auth_method = SshAuthMethod::Key;
        jump.use_ssh_agent = false;
        jump.keys = vec![SshKeyMaterial {
            key_id: None,
            label: "Imported".into(),
            private_key_pem: Some(OLD_DEVICE_SECRET.into()),
            private_key_path: None,
            certificate_openssh: None,
            passphrase: None,
        }];
        let config = SshConnectConfig {
            hostname: "target.invalid".into(),
            username: "target-user".into(),
            password: Some("target-only".into()),
            jump_chain: vec![jump],
            ..Default::default()
        };
        assert!(matches!(
            prepare(&config, &tx, false).await,
            Err(TransportError::Auth(_))
        ));
        assert!(rx.try_recv().is_err());
        let answer = async {
            let TransportEvent::Prompt(AuthPrompt::Password {
                hostname,
                port,
                reason,
                respond,
                ..
            }) = rx.recv().await.unwrap()
            else {
                panic!("expected a credential prompt")
            };
            assert_eq!(
                (hostname.as_str(), port, reason),
                ("jump.invalid", 2222, LoginPromptReason::Unavailable)
            );
            respond
                .send(Some(netcatty_domain::ssh_login::SshLogin::password(
                    "jump-user".into(),
                    "jump-only".into(),
                    false,
                )))
                .await
                .unwrap();
        };
        let (corrected, ()) = tokio::join!(prepare(&config, &tx, true), answer);
        let corrected = corrected.unwrap();
        assert_eq!(corrected.username, "target-user");
        assert_eq!(corrected.password.as_deref(), Some("target-only"));
        assert_eq!(
            corrected.jump_chain[0].password.as_deref(),
            Some("jump-only")
        );
        assert_eq!(corrected.jump_chain[0].username, "jump-user");
        assert!(corrected.jump_chain[0].keys.is_empty());
        assert!(config.jump_chain[0].password.is_none());
    }
}
