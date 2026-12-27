use std::collections::VecDeque;
use std::time::Duration;

use tokio::time::Instant;

pub(crate) struct RateWindow {
    span: Duration,
    samples: VecDeque<(Instant, u64)>,
    total: u64,
}

impl RateWindow {
    pub(crate) fn new(span: Duration) -> Self {
        Self {
            span,
            samples: VecDeque::new(),
            total: 0,
        }
    }

    pub(crate) fn push(&mut self, at: Instant, amount: u64) {
        self.samples.push_back((at, amount));
        self.total = self.total.saturating_add(amount);
    }

    pub(crate) fn total_at(&mut self, now: Instant) -> u64 {
        while let Some(&(at, amount)) = self.samples.front() {
            if now.duration_since(at) <= self.span {
                break;
            }
            self.samples.pop_front();
            self.total = self.total.saturating_sub(amount);
        }
        self.total
    }

    #[cfg(test)]
    pub(crate) fn retained(&self) -> usize {
        self.samples.len()
    }
}
#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const SPAN: Duration = Duration::from_secs(10);
    const STEP: Duration = Duration::from_secs(1);

    #[test]
    fn empty_window_totals_zero() {
        let mut window = RateWindow::new(SPAN);

        assert_eq!(window.total_at(Instant::now()), 0);
    }

    #[rstest]
    #[case::inside_add_up(STEP, STEP * 2, 12)]
    #[case::older_dropped(SPAN, SPAN + STEP, 7)]
    #[case::aged_out(STEP, SPAN * 3, 0)]
    fn totals_only_samples_inside_span(
        #[case] second_sample_at: Duration,
        #[case] read_at: Duration,
        #[case] total: u64,
    ) {
        let start = Instant::now();
        let mut window = RateWindow::new(SPAN);
        window.push(start, 5);
        window.push(start + second_sample_at, 7);

        assert_eq!(window.total_at(start + read_at), total);
    }

    #[test]
    fn forgets_samples_that_left_span() {
        let start = Instant::now();
        let mut window = RateWindow::new(SPAN);
        window.push(start, 5);
        window.push(start + SPAN, 7);

        window.total_at(start + SPAN + STEP);

        assert_eq!(window.retained(), 1);
    }

    #[test]
    fn counts_sample_exactly_one_span_old() {
        let start = Instant::now();
        let mut window = RateWindow::new(SPAN);
        window.push(start, 5);

        assert_eq!(window.total_at(start + SPAN), 5);
    }

    #[test]
    fn total_saturates_instead_of_overflowing() {
        let start = Instant::now();
        let mut window = RateWindow::new(SPAN);
        window.push(start, u64::MAX);
        window.push(start + STEP, 1);

        assert_eq!(window.total_at(start + STEP), u64::MAX);
    }
}
