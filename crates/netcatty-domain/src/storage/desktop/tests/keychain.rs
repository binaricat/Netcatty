use super::*;
use std::process::Command;

struct Lab(PathBuf);

impl Lab {
    fn run(&self, args: &[&str]) -> std::process::Output {
        Command::new("/usr/bin/security")
            .args(args)
            .arg(&self.0)
            .output()
            .unwrap()
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        assert!(self.run(&["delete-keychain"]).status.success());
    }
}

impl SecretStore for Lab {
    fn get_secret(&self, name: &str) -> Result<Option<String>, DomainError> {
        assert_eq!(name, "netcatty Key");
        let out = self.run(&[
            "find-generic-password",
            "-s",
            "netcatty Safe Storage",
            "-a",
            name,
            "-w",
        ]);
        if !out.status.success() {
            return Err(invalid());
        }
        Ok(Some(
            String::from_utf8(out.stdout).unwrap().trim_end().into(),
        ))
    }
    fn set_secret(&self, _: &str, _: &str) -> Result<(), DomainError> {
        panic!("must not replace the key")
    }
    fn delete_secret(&self, _: &str) -> Result<(), DomainError> {
        panic!("must not remove the key")
    }
}

#[test]
#[ignore = "creates a disposable macOS keychain; run explicitly"]
fn isolated_keychain_reopen_and_missing_item() {
    let f = Fixture::new(&[]);
    let lab = Arc::new(Lab(f.0.join("lab.keychain-db")));
    let password = Uuid::new_v4().to_string();
    assert!(
        lab.run(&["create-keychain", "-p", &password])
            .status
            .success()
    );
    let add = |account: &str| {
        assert!(
            lab.run(&[
                "add-generic-password",
                "-s",
                "netcatty Safe Storage",
                "-a",
                account,
                "-w",
                "synthetic-only",
            ])
            .status
            .success()
        );
    };
    // Even an otherwise valid password under the wrong account must not help.
    add("netcatty");
    assert!(Fields::new(lab.clone()).seal("synthetic passphrase").is_err());
    add("netcatty Key");
    let sealed = Fields::new(lab.clone())
        .seal("synthetic passphrase")
        .unwrap();
    assert!(
        lab.run(&[
            "delete-generic-password",
            "-s",
            "netcatty Safe Storage",
            "-a",
            "netcatty Key",
        ])
        .status
        .success()
    );
    assert!(Fields::new(lab.clone()).open(&sealed).is_err());
    add("netcatty Key");
    assert_eq!(
        Fields::new(lab.clone()).open(&sealed).unwrap(),
        "synthetic passphrase"
    );
}
