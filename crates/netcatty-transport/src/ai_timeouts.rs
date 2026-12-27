use super::{AiPermissionMode, Duration};
use tokio::time::Instant;

/// The transport idle deadline is independent of the SDK-style budgets for a
/// whole step, the interval between events (including tool activity), and a turn.
pub(super) struct StreamTimeouts {
    pub idle: Duration,
    step: Duration,
    chunk: Duration,
    tool: Duration,
    total: Option<Duration>,
}

impl StreamTimeouts {
    pub fn new(
        response: Option<u64>,
        command: Option<u64>,
        mode: AiPermissionMode,
        steps: u32,
    ) -> Self {
        const APPROVAL_HARD_SECONDS: u64 = 15 * 60;
        const GRACE: u64 = 90;
        let idle = response.unwrap_or(120).clamp(1, 86_400);
        let command = command.filter(|v| *v > 0).map_or(0, |v| {
            v.min(86_400)
                + if mode == AiPermissionMode::Confirm {
                    APPROVAL_HARD_SECONDS
                } else {
                    0
                }
                + GRACE
        });
        let step = (10 * 60).max(idle + GRACE + command);
        let total = (30 * 60).max(step * u64::from(steps.max(1)));
        Self {
            idle: Duration::from_secs(idle),
            step: Duration::from_secs(step),
            chunk: Duration::from_secs(idle.max(command)),
            tool: Duration::from_secs((APPROVAL_HARD_SECONDS + GRACE).max(command)),
            total: (total * 1000 <= i32::MAX as u64).then(|| Duration::from_secs(total)),
        }
    }

    pub fn turn_end(&self, start: Instant) -> Option<Instant> {
        self.total.map(|v| start + v)
    }

    pub fn step_end(&self, now: Instant, turn_end: Option<Instant>) -> Instant {
        let end = now + self.step;
        turn_end.map_or(end, |turn| turn.min(end))
    }

    pub fn tool_end(&self, now: Instant, step_end: Instant) -> Instant {
        step_end.min(now + self.tool.min(self.chunk))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_allow_approval_and_sequential_steps_and_keep_provider_idle_independent() {
        let d = StreamTimeouts::new(Some(1200), Some(600), AiPermissionMode::Confirm, 3);
        assert_eq!(d.idle.as_secs(), 1200);
        assert_eq!(d.chunk.as_secs(), 1590);
        assert_eq!(d.tool.as_secs(), 1590);
        assert_eq!(d.step.as_secs(), 2880);
        assert_eq!(d.total.unwrap().as_secs(), 8640);
        let now = Instant::now();
        let turn = d.turn_end(now);
        let step = d.step_end(now, turn);
        assert_eq!(d.tool_end(now, step) - now, Duration::from_secs(1590));
        assert_eq!(
            d.step_end(turn.unwrap() - Duration::from_secs(1), turn),
            turn.unwrap()
        );
        let simple = StreamTimeouts::new(None, None, AiPermissionMode::Observer, 1);
        assert_eq!(
            (
                simple.step.as_secs(),
                simple.chunk.as_secs(),
                simple.tool.as_secs(),
                simple.total.unwrap().as_secs()
            ),
            (600, 120, 990, 1800)
        );
        let long = StreamTimeouts::new(None, Some(86400), AiPermissionMode::Auto, 100);
        assert!(long.total.is_none());
    }
}
