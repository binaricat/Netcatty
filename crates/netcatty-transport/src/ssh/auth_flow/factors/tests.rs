use super::*;
use crate::ssh::{HostKeyStore, InMemoryHostKeyStore, SshClientConnection};
use crate::types::*;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, Handler, Response};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn password_autofill_tracks_successful_factors_and_rejected_methods() {
    let ki = MethodSet::from(&[MethodKind::KeyboardInteractive][..]);
    let partial = AuthResult::Failure {
        remaining_methods: ki.clone(),
        partial_success: true,
    };
    let mut key = NextAuthFactor::default();
    key.observe(&partial);
    assert!(key.keyboard);
    assert!(!key.skip_keyboard_password());
    assert!(!key.permits(&AuthStep::SavedPassword, false));
    assert!(!key.permits(&AuthStep::SshAgent, false));
    key.observe_ki_failure(&ki, false);
    key.observe(&partial);
    assert!(
        !key.keyboard,
        "a rejected challenge must not be offered again"
    );

    let mut password = NextAuthFactor::default();
    password.observe_password(&partial);
    assert!(password.skip_keyboard_password());
    assert!(password.keyboard);
    assert!(!password.password);
}

#[derive(Clone, Copy, PartialEq)]
enum Case {
    ManualThenTotp,
    MultiFieldThenPassword,
    OnlyInteractive,
    AfterPassword,
    Cancel,
    TooMany,
    Withdraw,
    ChangePeer,
    Background,
    PasswordOnly,
    CancelRetry,
    PasswordAfterRetry,
}

#[derive(Clone)]
struct ServerFixture {
    case: Case,
    calls: Arc<Mutex<Vec<&'static str>>>,
}

impl Handler for ServerFixture {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, Self::Error> {
        self.calls.lock().unwrap().push("password");
        Ok(Auth::Reject {
            proceed_with_methods: Some(MethodSet::from(
                &[if self.case == Case::AfterPassword {
                    MethodKind::KeyboardInteractive
                } else {
                    MethodKind::Password
                }][..],
            )),
            partial_success: false,
        })
    }

    async fn auth_keyboard_interactive(
        &mut self,
        _: &str,
        _: &str,
        response: Option<Response<'_>>,
    ) -> Result<Auth, Self::Error> {
        let mut calls = self.calls.lock().unwrap();
        let login = self.case != Case::AfterPassword
            && self.case != Case::Cancel
            && !calls.contains(&"interactive");
        let Some(mut response) = response else {
            let prompt = if self.case == Case::ManualThenTotp {
                if login {
                    "Other challenge:"
                } else {
                    "Verification code:"
                }
            } else if login {
                "Password:"
            } else {
                "Secondary authentication password:"
            };
            calls.push("interactive");
            let mut prompts = vec![(prompt.into(), false)];
            if self.case == Case::MultiFieldThenPassword {
                prompts.push(("Verification code:".into(), false));
            }
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: prompts.into(),
            });
        };
        if self.case == Case::MultiFieldThenPassword && calls.len() == 1 {
            if response.next().as_deref() != Some(b"login-answer".as_slice())
                || response.next().as_deref() != Some(b"123456".as_slice())
                || response.next().is_some()
            {
                return Ok(Auth::reject());
            }
            calls.push("interactive");
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password:".into(), false)].into(),
            });
        }
        let first_retry_factor = matches!(
            self.case,
            Case::Withdraw | Case::CancelRetry | Case::PasswordAfterRetry
        ) && calls.len() == 2;
        let expected = if first_retry_factor
            || self.case == Case::OnlyInteractive
            || (self.case == Case::TooMany && calls.len() == 1)
        {
            "login-answer"
        } else {
            "secondary-answer"
        };
        if self.case != Case::ManualThenTotp
            && response.next().as_deref() != Some(expected.as_bytes())
        {
            return Ok(Auth::reject());
        }
        if first_retry_factor
            || self.case == Case::TooMany
            || (self.case == Case::ManualThenTotp && calls.len() == 1)
        {
            Ok(Auth::Reject {
                proceed_with_methods: Some(MethodSet::from(
                    &[if self.case == Case::PasswordAfterRetry {
                        MethodKind::Password
                    } else {
                        MethodKind::KeyboardInteractive
                    }][..],
                )),
                partial_success: true,
            })
        } else {
            Ok(Auth::Accept)
        }
    }
}

async fn run(case: Case, method: SshAuthMethod) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let fixture = ServerFixture {
        case,
        calls: calls.clone(),
    };
    let methods = match case {
        Case::PasswordOnly => vec![MethodKind::Password],
        Case::MultiFieldThenPassword | Case::ManualThenTotp | Case::OnlyInteractive | Case::Cancel | Case::TooMany => {
            vec![MethodKind::KeyboardInteractive]
        }
        _ => vec![MethodKind::KeyboardInteractive, MethodKind::Password],
    };
    let dials = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let dial_count = dials.clone();
    let server = tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let number = dial_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let seed = if case == Case::ChangePeer && number > 0 {
                37
            } else {
                36
            };
            let config = Arc::new(russh::server::Config {
                keys: vec![Ed25519Keypair::from_seed(&[seed; 32]).into()],
                methods: MethodSet::from(methods.as_slice()),
                auth_rejection_time: Duration::ZERO,
                ..Default::default()
            });
            let handler = fixture.clone();
            tokio::spawn(async move {
                let _ = russh::server::run_stream(config, socket, handler).await;
            });
        }
    });
    let (tx, rx) = async_channel::unbounded();
    let prompts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = prompts.clone();
    let answer = tokio::spawn(async move {
        while let Ok(event) = rx.recv().await {
            if let TransportEvent::Prompt(AuthPrompt::Password { respond, .. }) = event {
                let _ = respond.send(None).await;
            } else if let TransportEvent::Prompt(AuthPrompt::KeyboardInteractive {
                respond, allow_login_password, prompts, ..
            }) = event
            {
                let round = count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if case == Case::MultiFieldThenPassword {
                    assert_eq!(allow_login_password, round == 0);
                    assert_eq!(prompts[0], ("Password:".into(), false));
                    assert_eq!(prompts.len(), if round == 0 { 2 } else { 1 });
                    if round == 0 {
                        let _ = respond.send(Some(vec!["login-answer".into(), "123456".into()])).await;
                        continue;
                    }
                }
                let value = (!matches!(case, Case::Cancel | Case::CancelRetry))
                    .then(|| vec!["secondary-answer".into()]);
                let _ = respond.send(value).await;
            }
        }
    });
    let config = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "fixture".into(),
        totp_secret: (case == Case::ManualThenTotp)
            .then(|| format!("otpauth://totp/fixture?secret={}", "A".repeat(32))),
        totp_auto_submit: Some(true),
        auth_method: method,
        password: Some("login-answer".into()),
        use_ssh_agent: false,
        identities_only: true,
        host_key_policy: HostKeyPolicy::AcceptAll,
        auth_timeout_secs: 5,
        connect_timeout_secs: 5,
        ..Default::default()
    };
    let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::default());
    let interactive = !matches!(case, Case::Background | Case::TooMany);
    let result = SshClientConnection::connect_with_login_prompt(
        &config,
        store.clone(),
        tx.clone(),
        interactive,
    )
    .await;
    let redial = matches!(
        case,
        Case::Withdraw | Case::ChangePeer | Case::CancelRetry | Case::PasswordAfterRetry
    );
    assert_eq!(
        dials.load(std::sync::atomic::Ordering::Relaxed),
        1 + usize::from(redial)
    );
    let expected: &[&str] = match case {
        Case::Withdraw | Case::CancelRetry => &["password", "interactive", "interactive"],
        Case::ChangePeer | Case::Background | Case::PasswordOnly => &["password"],
        Case::PasswordAfterRetry | Case::AfterPassword => &["password", "interactive"],
        Case::MultiFieldThenPassword | Case::ManualThenTotp | Case::TooMany => &["interactive", "interactive"],
        _ => &["interactive"],
    };
    assert_eq!(calls.lock().unwrap().as_slice(), expected);
    assert_eq!(
        prompts.load(std::sync::atomic::Ordering::Relaxed),
        match case {
            Case::ManualThenTotp | Case::MultiFieldThenPassword => 2,
            Case::PasswordAfterRetry
            | Case::OnlyInteractive
            | Case::ChangePeer
            | Case::Background
            | Case::PasswordOnly => 0,
            _ => 1,
        }
    );
    match case {
        Case::ChangePeer => assert!(result.is_err()),
        Case::PasswordAfterRetry | Case::PasswordOnly | Case::CancelRetry | Case::Cancel => {
            assert!(matches!(result, Err(TransportError::Cancelled)))
        }
        Case::Background | Case::TooMany => assert!(matches!(result, Err(TransportError::Auth(_)))),
        _ => {
            let _ = result.expect("expected login").disconnect().await;
        }
    }
    if case == Case::ManualThenTotp {
        // The same host now starts a fresh connection with a matching challenge.
        let next = SshClientConnection::connect_with_login_prompt(&config, store, tx, interactive)
            .await
            .unwrap();
        assert_eq!(calls.lock().unwrap().len(), 3);
        assert_eq!(prompts.load(std::sync::atomic::Ordering::Relaxed), 2);
        let _ = next.disconnect().await;
    }
    server.abort();
    answer.abort();
}

#[tokio::test]
async fn manual_challenge_keeps_the_next_totp_factor_interactive() {
    run(Case::ManualThenTotp, SshAuthMethod::Auto).await;
}

#[tokio::test]
async fn saved_password_respects_server_methods_and_secondary_prompt() {
    for method in [SshAuthMethod::Auto, SshAuthMethod::Password] {
        run(Case::OnlyInteractive, method).await;
        run(Case::AfterPassword, method).await;
        run(Case::MultiFieldThenPassword, method).await;
    }
}

#[tokio::test]
async fn interactive_password_cancels_and_never_starts_a_third_factor() {
    run(Case::Cancel, SshAuthMethod::Auto).await;
    run(Case::TooMany, SshAuthMethod::Auto).await;
}

#[tokio::test]
async fn withdrawn_keyboard_redials_once_and_retains_peer_and_prompt_boundaries() {
    for method in [SshAuthMethod::Auto, SshAuthMethod::Password] {
        for case in [
            Case::PasswordAfterRetry,
            Case::Withdraw,
            Case::ChangePeer,
            Case::CancelRetry,
            Case::Background,
            Case::PasswordOnly,
        ] {
            run(case, method).await;
        }
    }
}

struct RejectAllAuth;

impl Handler for RejectAllAuth {
    type Error = russh::Error;
}

async fn auto_connect(
    methods: &[MethodKind],
    interactive: bool,
) -> (Result<SshClientConnection, TransportError>, bool) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let advertised = MethodSet::from(methods);
    let server = tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let config = Arc::new(russh::server::Config {
                keys: vec![Ed25519Keypair::from_seed(&[41; 32]).into()],
                methods: advertised.clone(),
                auth_rejection_time: Duration::ZERO,
                ..Default::default()
            });
            tokio::spawn(async move {
                let _ = russh::server::run_stream(config, socket, RejectAllAuth).await;
            });
        }
    });
    let (tx, rx) = async_channel::unbounded();
    let saw_password = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let password_prompt = saw_password.clone();
    let answer = tokio::spawn(async move {
        while let Ok(event) = rx.recv().await {
            if let TransportEvent::Prompt(AuthPrompt::Password { respond, .. }) = event {
                password_prompt.store(true, std::sync::atomic::Ordering::Relaxed);
                let _ = respond.send(None).await;
            }
        }
    });
    let config = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "root".into(),
        auth_method: SshAuthMethod::Auto,
        use_ssh_agent: false,
        identities_only: true,
        host_key_policy: HostKeyPolicy::AcceptAll,
        auth_timeout_secs: 5,
        connect_timeout_secs: 5,
        ..Default::default()
    };
    let result = tokio::time::timeout(
        Duration::from_secs(8),
        SshClientConnection::connect_with_login_prompt(
            &config,
            Arc::new(InMemoryHostKeyStore::default()),
            tx,
            interactive,
        ),
    )
    .await
    .expect("Auto auth must not hang on a password prompt");
    server.abort();
    answer.abort();
    (
        result,
        saw_password.load(std::sync::atomic::Ordering::Relaxed),
    )
}

#[tokio::test]
async fn noninteractive_auto_auth_skips_password_prompt_on_publickey_only_server() {
    let (result, saw_password) = auto_connect(&[MethodKind::PublicKey], false).await;
    assert!(
        !saw_password,
        "publickey-only servers must not trigger a password-only prompt"
    );
    assert!(
        matches!(result, Err(TransportError::Auth(_))),
        "auth should fail cleanly when no key or agent succeeds"
    );
}

#[tokio::test]
async fn noninteractive_auto_auth_still_prompts_when_server_advertises_password() {
    let (result, saw_password) = auto_connect(&[MethodKind::Password], false).await;
    assert!(
        saw_password,
        "servers that advertise password must still emit AuthPrompt::Password"
    );
    assert!(matches!(result, Err(TransportError::Cancelled)));
}

#[tokio::test]
async fn interactive_auto_auth_still_prompts_on_publickey_only_server() {
    let (result, saw_password) = auto_connect(&[MethodKind::PublicKey], true).await;
    assert!(
        saw_password,
        "interactive retry must still offer another account or key"
    );
    assert!(matches!(result, Err(TransportError::Cancelled)));
}
