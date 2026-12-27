use std::time::{Duration, Instant};

pub(super) struct Guard {
    tokens: u32,
    refill: Instant,
    overloaded: Option<Instant>,
    last_suppressed: Option<Instant>,
    suppressed: usize,
}

impl Default for Guard {
    fn default() -> Self {
        Self {
            tokens: 10,
            refill: Instant::now(),
            overloaded: None,
            last_suppressed: None,
            suppressed: 0,
        }
    }
}

impl Guard {
    pub(super) fn process(&mut self, now: Instant, text: &mut String) -> bool {
        if self
            .last_suppressed
            .is_some_and(|t| now.duration_since(t) > Duration::from_secs(4))
        {
            self.overloaded = None;
            self.last_suppressed = None;
            self.suppressed = 0;
        }
        if self
            .overloaded
            .is_some_and(|t| now.duration_since(t) >= Duration::from_secs(30))
        {
            *text = format!("[monitor stop requested after sustained overload; {} batches were suppressed. Narrow the command with grep/awk before restarting it.]", self.suppressed + 1);
            return true;
        }
        let refill = now.duration_since(self.refill).as_secs() / 2;
        self.refill += Duration::from_secs(refill * 2);
        self.tokens = (self.tokens + refill.min(10) as u32).min(10);
        if self.tokens == 0 {
            self.overloaded.get_or_insert(now);
            self.last_suppressed = Some(now);
            self.suppressed += 1;
            *text = format!(
                "[monitor batch suppressed by rate limit; suppressed={}]",
                self.suppressed
            );
        } else {
            self.tokens -= 1;
            if self.suppressed != 0 {
                text.insert_str(
                    0,
                    &format!("[{} monitor batches suppressed]\n", self.suppressed),
                );
                self.suppressed = 0;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_refill_recovery_and_sustained_overload() {
        let mut guard = Guard::default();
        let now = guard.refill;
        let mut text = "line".to_string();
        for _ in 0..10 {
            assert!(!guard.process(now, &mut text));
            assert_eq!(text, "line");
        }
        assert!(!guard.process(now, &mut text));
        assert!(text.contains("suppressed=1"));
        let mut next = "line".to_string();
        assert!(!guard.process(now + Duration::from_secs(2), &mut next));
        assert_eq!(next, "[1 monitor batches suppressed]\nline");
        for i in 10..40 {
            let t = now + Duration::from_secs(i);
            for _ in 0..6 {
                assert!(!guard.process(t, &mut text));
            }
        }
        assert!(guard.process(now + Duration::from_secs(40), &mut text));
        assert!(text.contains("stop requested"));
    }
}
