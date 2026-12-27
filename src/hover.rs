use pricelens::Offer;
use std::time::{Duration, Instant};

#[cfg(test)]
const DELAY: Duration = Duration::from_millis(300);
const RECHECK: Duration = Duration::from_millis(100);

#[derive(PartialEq)]
enum Job {
    Idle,
    Current,
    Obsolete,
}

pub struct Capture<F> {
    pub frame: F,
    pub region: F,
}

#[derive(Debug, PartialEq)]
pub struct Step<F> {
    pub redraw: bool,
    pub accepted: bool,
    pub frame: Option<F>,
}

pub struct Hover<T, F> {
    target: Option<T>,
    enabled: bool,
    delay: Duration,
    started: Option<Instant>,
    deadline: Option<Instant>,
    pending: Option<F>,
    region: Option<(F, Instant)>,
    job: Job,
    offer: Option<Offer>,
}

impl<T: Copy + PartialEq, F> Hover<T, F> {
    pub fn new(delay: Duration) -> Self {
        Self {
            target: None,
            enabled: true,
            delay,
            started: None,
            deadline: None,
            pending: None,
            region: None,
            job: Job::Idle,
            offer: None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn started(&self) -> Option<Instant> {
        self.started
    }

    pub fn recognizing(&self) -> bool {
        self.job == Job::Current || self.pending.is_some()
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.invalidate();
        }
    }

    pub fn set_delay(&mut self, delay: Duration) {
        self.delay = delay;
    }

    pub fn offer(&self) -> Option<&Offer> {
        self.offer.as_ref()
    }

    pub fn region(&self) -> Option<&F> {
        self.region.as_ref().map(|(frame, _)| frame)
    }

    // Keep the stationary target so unloading cannot trigger a new capture.
    pub fn dismiss_offer(&mut self) {
        if self.offer.take().is_some() {
            self.region = None;
        }
    }

    pub fn invalidate(&mut self) {
        self.target = None;
        self.started = None;
        self.deadline = None;
        self.pending = None;
        self.region = None;
        self.offer = None;
        if self.job == Job::Current {
            self.job = Job::Obsolete;
        }
    }

    // At most one job runs. A completed job can itself have no offer.
    // Return whether to redraw and the next frame to send to OCR.
    pub fn advance(
        &mut self,
        target: Option<T>,
        now: Instant,
        completed: Option<Option<Offer>>,
        capture: impl FnOnce(T) -> Option<Capture<F>>,
        unchanged: impl FnOnce(T, &F) -> bool,
    ) -> Step<F> {
        let mut accepted = false;
        let target = target.filter(|_| self.enabled);
        // Check before accepting a result, even if OCR beat the next timer tick.
        let mut redraw = self.target != target;
        if !redraw
            && let (Some(t), Some((region, next))) = (target, &mut self.region)
            && (completed.is_some() || now >= *next)
        {
            *next = now + RECHECK;
            redraw = !unchanged(t, region);
        }
        if redraw {
            self.invalidate();
            self.target = target;
            self.started = target.map(|_| now);
            self.deadline = self.started.map(|start| start + self.delay);
        }
        if let Some(result) = completed {
            if self.job == Job::Current {
                accepted = true;
                self.offer = result;
                if self.offer.is_none() {
                    self.region = None;
                }
                redraw = true;
            }
            self.job = Job::Idle;
        }
        // Capture at the deadline even while an obsolete job is finishing.
        if self.deadline.is_some_and(|deadline| now >= deadline) {
            self.deadline = None;
            if let Some(Capture { frame, region }) = target.and_then(capture) {
                self.pending = Some(frame);
                self.region = Some((region, now + RECHECK));
            }
        }
        let frame = if self.job == Job::Idle {
            self.pending.take()
        } else {
            None
        };
        if frame.is_some() {
            self.job = Job::Current;
        }
        Step {
            redraw,
            accepted,
            frame,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricelens::{Amount, Currency};

    fn capture<T: Copy>(frame: T) -> Option<Capture<T>> {
        Some(Capture {
            frame,
            region: frame,
        })
    }

    fn unchanged<T>(_: T, _: &T) -> bool {
        true
    }

    fn dollars() -> Offer {
        Offer::Single(pricelens::Reading {
            amount: Amount {
                minor: 1000,
                currency: Currency::USD,
            },
            warning: None,
        })
    }

    #[test]
    fn tray_invalidation_cancels_recognition_without_a_target_change_on_next_tick() {
        let mut hover = Hover::new(Duration::ZERO);
        let now = Instant::now();
        hover.advance(Some(1), now, None, capture, unchanged);
        assert!(hover.recognizing());
        hover.invalidate();
        hover.advance(None, now, None, capture, unchanged);
        assert!(!hover.recognizing());
    }

    #[test]
    fn tooltip_time_includes_the_delay_for_the_latest_target() {
        let mut hover = Hover::new(DELAY);
        let t = Instant::now();
        hover.advance(Some(1), t, None, capture, unchanged);
        hover.advance(Some(2), t + DELAY, None, capture, unchanged);
        hover.advance(Some(2), t + DELAY * 2, None, capture, unchanged);
        let shown = t + DELAY * 2 + Duration::from_millis(80);
        let result = hover.advance(Some(2), shown, Some(Some(dollars())), capture, |_, _| true);
        assert!(result.accepted);
        assert_eq!(shown - hover.started().unwrap(), Duration::from_millis(380));
    }

    #[test]
    fn diagnostics_accept_only_the_current_request_even_without_an_offer() {
        let mut hover = Hover::new(Duration::ZERO);
        let now = Instant::now();
        hover.advance(Some(1), now, None, capture, unchanged);
        hover.advance(Some(2), now, None, capture, unchanged);
        assert!(hover.recognizing());
        let late = hover.advance(Some(2), now, Some(Some(dollars())), capture, |_, _| true);
        assert!(!late.accepted);
        assert_eq!(late.frame, Some(2));
        let current = hover.advance(Some(2), now, Some(None), capture, |_, _| true);
        assert!(current.accepted);
        assert!(hover.offer().is_none());
    }

    #[test]
    fn pause_cancels_wait_and_discards_late_offer_after_resume() {
        let mut hover = Hover::new(DELAY);
        let t = Instant::now();
        hover.advance(Some(1), t, None, capture, unchanged);
        hover.set_enabled(false);
        assert_eq!(
            hover
                .advance(Some(1), t + DELAY, None, capture, unchanged)
                .frame,
            None
        );
        hover.set_enabled(true);
        hover.advance(Some(1), t + DELAY, None, capture, unchanged);
        assert_eq!(
            hover
                .advance(Some(1), t + DELAY * 2, None, capture, unchanged)
                .frame,
            Some(1)
        );
        hover.set_enabled(false);
        hover.set_enabled(true);
        hover.advance(
            Some(1),
            t + DELAY * 3,
            Some(Some(dollars())),
            capture,
            unchanged,
        );
        assert_eq!(hover.offer(), None);
        assert_eq!(
            hover
                .advance(Some(1), t + DELAY * 4, None, capture, unchanged)
                .frame,
            Some(1)
        );
    }
    #[test]
    fn movement_restarts_the_configured_delay() {
        let mut hover = Hover::new(DELAY);
        hover.set_delay(Duration::from_millis(450));
        let start = Instant::now();
        for (ms, point, expected) in [
            (0, 1, None),
            (400, 2, None),
            (849, 2, None),
            (850, 2, Some(2)),
        ] {
            let now = start + Duration::from_millis(ms);
            assert_eq!(
                hover
                    .advance(Some(point), now, None, capture, unchanged)
                    .frame,
                expected
            );
        }
    }
    #[test]
    fn cancelled_paint_requires_a_fresh_hover_even_after_return_to_the_same_point() {
        let mut hover = Hover::new(DELAY);
        let t = Instant::now();
        hover.advance(Some(1), t, None, capture, unchanged);
        hover.advance(Some(1), t + DELAY, None, capture, unchanged);
        hover.advance(
            Some(1),
            t + DELAY,
            Some(Some(dollars())),
            capture,
            unchanged,
        );
        assert!(hover.offer().is_some());
        hover.invalidate();
        hover.advance(Some(1), t + DELAY, None, capture, unchanged);
        assert_eq!(hover.offer(), None);
        assert_eq!(
            hover
                .advance(Some(1), t + DELAY * 2, None, capture, unchanged)
                .frame,
            Some(1)
        );
    }

    #[test]
    fn changed_content_rejects_late_ocr_and_hides_a_visible_offer() {
        let mut hover = Hover::new(DELAY);
        let t = Instant::now();
        let changed = |_, _: &i32| false;
        hover.advance(Some(1), t, None, capture, unchanged);
        assert_eq!(
            hover
                .advance(Some(1), t + DELAY, None, capture, unchanged)
                .frame,
            Some(1)
        );
        let done = Some(Some(dollars()));
        hover.advance(Some(1), t + DELAY, done, capture, changed);
        assert_eq!(hover.offer(), None);
        assert_eq!(
            hover
                .advance(Some(1), t + DELAY * 2, None, capture, unchanged)
                .frame,
            Some(1)
        );
        hover.advance(
            Some(1),
            t + DELAY * 2,
            Some(Some(dollars())),
            capture,
            unchanged,
        );
        assert_eq!(hover.offer(), Some(&dollars()));
        assert_eq!(
            hover.advance(Some(1), t + DELAY * 3, None, capture, changed),
            Step {
                redraw: true,
                accepted: false,
                frame: None
            }
        );
        assert_eq!(hover.offer(), None);
    }

    #[test]
    fn captures_on_time_and_only_runs_the_latest_pending_frame() {
        let mut hover = Hover::new(DELAY);
        let start = Instant::now();
        let mut captured = String::new();
        for (ms, target, expected) in [
            (0, 'A', None),
            (299, 'A', None),
            (300, 'A', Some('A')),
            (400, 'B', None),
            (700, 'B', None),
            (800, 'C', None),
            (1100, 'C', None),
        ] {
            let step = hover.advance(
                Some(target),
                start + Duration::from_millis(ms),
                None,
                |t| {
                    captured.push(t);
                    capture(t)
                },
                unchanged,
            );
            assert_eq!(step.frame, expected);
        }
        assert_eq!(captured, "ABC");
        let later = start + Duration::from_secs(2);
        let done = hover.advance(
            Some('C'),
            later,
            Some(Some(dollars())),
            |_| panic!(),
            unchanged,
        );
        assert_eq!(
            done,
            Step {
                redraw: false,
                accepted: false,
                frame: Some('C')
            }
        );
        assert_eq!(hover.offer(), None);
        hover.advance(
            Some('C'),
            later,
            Some(Some(dollars())),
            |_| panic!(),
            unchanged,
        );
        assert_eq!(hover.offer(), Some(&dollars()));
        hover.advance(None, later, None, |_| panic!(), unchanged);
        assert_eq!(hover.offer(), None);
    }

    #[test]
    fn failed_capture_and_empty_offer_wait_for_a_new_target() {
        let mut hover = Hover::new(DELAY);
        let t = Instant::now();
        hover.advance(Some(1), t, None, capture, unchanged);
        assert_eq!(
            hover
                .advance(Some(1), t + DELAY, None, |_| None, unchanged)
                .frame,
            None
        );
        hover.advance(Some(1), t + DELAY * 2, None, |_| panic!(), unchanged);
        hover.advance(Some(2), t + DELAY * 2, None, capture, unchanged);
        assert_eq!(
            hover
                .advance(Some(2), t + DELAY * 3, None, capture, unchanged)
                .frame,
            Some(2)
        );
        hover.advance(Some(2), t + DELAY * 4, Some(None), |_| panic!(), unchanged);
        assert_eq!(hover.offer(), None);
        hover.advance(Some(3), t + DELAY * 4, None, capture, unchanged);
        assert_eq!(
            hover
                .advance(Some(3), t + DELAY * 5, None, capture, unchanged)
                .frame,
            Some(3)
        );
    }

    #[test]
    fn leaving_steam_invalidates_ocr_even_if_the_pointer_returns() {
        let mut hover = Hover::new(DELAY);
        let t = Instant::now();
        hover.advance(Some(1), t, None, capture, unchanged);
        assert_eq!(
            hover
                .advance(Some(1), t + DELAY, None, capture, unchanged)
                .frame,
            Some(1)
        );
        hover.advance(None, t + DELAY, None, capture, unchanged);
        hover.advance(
            Some(1),
            t + DELAY,
            Some(Some(dollars())),
            capture,
            unchanged,
        );
        assert_eq!(hover.offer(), None);
        assert_eq!(
            hover
                .advance(Some(1), t + DELAY * 2, None, capture, unchanged)
                .frame,
            Some(1)
        );
    }
}
