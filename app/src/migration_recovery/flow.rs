//! Retain the normal startup continuation until the real import gate succeeds.
//! A failed attempt must never construct the shell or advance its storage state.
pub(super) fn advance<T, R, E>(
    pending: &mut Option<T>,
    check: impl FnOnce() -> Result<R, E>,
) -> Result<Option<(T, R)>, E> {
    if pending.is_none() {
        return Ok(None);
    }
    let route = check()?;
    Ok(pending.take().map(|boot| (boot, route)))
}

#[cfg(test)]
mod tests {
    use super::advance;

    #[test]
    fn failure_keeps_continuation_and_retry_runs_it_once() {
        let mut pending = Some("normal shell");
        for reason in ["source locked", "receipt incomplete"] {
            assert_eq!(advance(&mut pending, || Err::<(), _>(reason)), Err(reason));
            assert_eq!(pending, Some("normal shell"));
        }
        assert_eq!(
            advance(&mut pending, || Ok::<_, &str>("ready")),
            Ok(Some(("normal shell", "ready")))
        );
        assert_eq!(
            advance(&mut pending, || -> Result<&str, &str> {
                panic!("gate already consumed")
            }),
            Ok(None)
        );
    }

    #[test]
    fn successful_first_attempt_has_no_recovery_continuation() {
        let mut pending = Some(42);
        assert_eq!(
            advance(&mut pending, || Ok::<_, ()>(true)),
            Ok(Some((42, true)))
        );
        assert!(pending.is_none());
    }
}
