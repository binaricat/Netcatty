use super::*;

#[derive(Default)]
struct Fake {
    user: Pair,
    machine: Pair,
    fail_second: bool,
    writes: usize,
}
impl Registry for Fake {
    fn read(&self, machine: bool) -> Result<Pair, String> {
        Ok(if machine {
            self.machine.clone()
        } else {
            self.user.clone()
        })
    }
    fn write_user(&mut self, _: &Pair, next: &Pair) -> Result<(), String> {
        self.writes += 1;
        self.user[0] = next[0].clone();
        if std::mem::take(&mut self.fail_second) {
            return Err("denied".into());
        }
        self.user[1] = next[1].clone();
        Ok(())
    }
}
const EXE: &str = r"C:\Program Files\Netcatty.exe";

#[test]
fn explorer_default_probe_repair_move_and_remove() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut reg = Fake::default();
    assert!(!reconcile(&mut reg, root, EXE, None).unwrap());
    assert!(!root.join(PREFERENCE).exists());
    assert!(root.join(PROBE).exists());
    reg.user[1] = desired("old").unwrap()[1].clone();
    assert!(reconcile(&mut reg, root, EXE, None).unwrap());
    for (verb, token) in reg.user.iter().zip(["%1", "%V"]) {
        let item = verb.as_ref().unwrap();
        assert_eq!(
            item.command.as_deref(),
            Some(
                format!(r#""C:\Program Files\Netcatty.exe" -- --open-terminal-path="{token}.""#)
                    .as_str()
            )
        );
        assert_eq!(item.icon.as_deref(), Some(format!("{EXE},0").as_str()));
    }
    assert!(reconcile(&mut reg, root, EXE, None).unwrap());
    assert_eq!(reg.writes, 1);
    assert!(reconcile(&mut reg, root, "new", None).unwrap());
    assert_eq!(reg.user, desired("new").unwrap());
    assert!(!reconcile(&mut reg, root, EXE, Some(false)).unwrap());
    assert_eq!(reg.user, [None, None]);
    reg.user = desired(EXE).unwrap();
    assert!(!reconcile(&mut reg, root, EXE, None).unwrap());
    assert!(!current(&reg).unwrap());
}

#[test]
fn explorer_machine_hiding_and_partial_failure_preserve_existing_commands() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let old = desired("portable").unwrap();
    let mut reg = Fake {
        user: old.clone(),
        machine: desired(EXE).unwrap(),
        fail_second: true,
        ..Default::default()
    };
    assert!(reconcile(&mut reg, root, EXE, Some(false)).is_err());
    assert_eq!(reg.user, old);
    assert!(!root.join(PREFERENCE).exists());
    assert!(!reconcile(&mut reg, root, EXE, Some(false)).unwrap());
    assert!(!current(&reg).unwrap());
    assert!(reg
        .user
        .iter()
        .flatten()
        .all(|v| v.hidden && v.command.is_some()));
    assert!(reconcile(&mut reg, root, EXE, Some(true)).unwrap());
    assert_eq!(reg.user, [None, None]);
    assert_eq!(reg.machine, desired(EXE).unwrap());
    assert!(reconcile(&mut reg, root, "portable", None).unwrap());
    assert_eq!(reg.user, old);
    assert_eq!(reg.machine, desired(EXE).unwrap());
}
