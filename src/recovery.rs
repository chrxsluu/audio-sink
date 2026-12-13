use std::time::{Duration, Instant};

pub const SILENCE_PEAK: f32 = 0.00001;
pub const SAMPLE_INTERVAL: Duration = Duration::from_millis(1000);
pub const SESSION_SETTLE: Duration = Duration::from_millis(1000);
pub const MUTE_HOLD: Duration = Duration::from_millis(1000);
pub const UNMUTE_SETTLE: Duration = Duration::from_millis(1500);
pub const SILENT_SAMPLES_BEFORE_KICK: u8 = 3;
pub const MAX_SILENCE_KICKS: u8 = 3;
pub const SILENCE_KICK_GAPS: [Duration; 2] = [Duration::from_millis(3000), Duration::from_millis(10000)];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub endpoint_found: bool,
    pub session_found: bool,
    pub session_muted: bool,
    pub is_streaming: Option<bool>,
    pub peak: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Mute,
    Unmute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KickReason {
    Connected,
    Silence,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    None,
    KickStarted { reason: KickReason, attempt: u8 },
    Recovered,
    Exhausted,
    ManualSkipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Observing,
    KickMuted,
    KickSettling,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decision {
    pub action: Action,
    pub event: Event,
    pub next_wake: Duration,
}

pub struct Recovery {
    phase: Phase,
    phase_since: Option<Instant>,
    last_reason: Option<KickReason>,
    next_silence_kick_at: Option<Instant>,
    session_seen_at: Option<Instant>,
    silent_samples: u8,
    silence_kicks: u8,
    connect_kick_pending: bool,
    was_streaming: bool,
    heard_audio: bool,
    awaiting_recovery: bool,
    exhausted: bool,
}

impl Recovery {
    pub fn new() -> Self {
        Recovery {
            phase: Phase::Observing,
            phase_since: None,
            last_reason: None,
            next_silence_kick_at: None,
            session_seen_at: None,
            silent_samples: 0,
            silence_kicks: 0,
            connect_kick_pending: true,
            was_streaming: false,
            heard_audio: false,
            awaiting_recovery: false,
            exhausted: false,
        }
    }

    pub fn step(&mut self, sample: &Sample, now: Instant, manual: bool, auto_enabled: bool) -> Decision {
        let present = sample.endpoint_found && sample.session_found;
        let elapsed = self.phase_since.map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        match self.phase {
            Phase::KickMuted => {
                if elapsed < MUTE_HOLD && present {
                    return decision(Action::None, Event::None, MUTE_HOLD - elapsed);
                }
                self.enter(Phase::KickSettling, now);
                decision(Action::Unmute, Event::None, UNMUTE_SETTLE)
            }
            Phase::KickSettling => {
                if elapsed < UNMUTE_SETTLE {
                    return decision(Action::None, Event::None, UNMUTE_SETTLE - elapsed);
                }
                self.enter(Phase::Observing, now);
                self.silent_samples = 0;
                if self.last_reason == Some(KickReason::Silence) {
                    self.awaiting_recovery = true;
                    if self.silence_kicks < MAX_SILENCE_KICKS {
                        self.next_silence_kick_at = Some(now + SILENCE_KICK_GAPS[self.silence_kicks as usize - 1]);
                    }
                }
                self.observe(sample, now, manual, auto_enabled)
            }
            Phase::Observing => self.observe(sample, now, manual, auto_enabled),
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn kick_reason(&self) -> Option<KickReason> {
        if self.phase == Phase::Observing { None } else { self.last_reason }
    }

    pub fn heard_audio(&self) -> bool {
        self.heard_audio
    }

    pub fn kicks(&self) -> u8 {
        self.silence_kicks
    }

    pub fn restarting(&self) -> Option<u8> {
        let kicking = self.kick_reason() == Some(KickReason::Silence);
        let waiting = self.awaiting_recovery && self.silence_kicks > 0 && !self.exhausted();
        (kicking || waiting).then_some(self.silence_kicks)
    }

    pub fn exhausted(&self) -> bool {
        self.exhausted && self.was_streaming
    }

    fn enter(&mut self, phase: Phase, now: Instant) {
        self.phase = phase;
        self.phase_since = Some(now);
    }

    fn reset_budget(&mut self) {
        self.silence_kicks = 0;
        self.exhausted = false;
        self.next_silence_kick_at = None;
    }

    fn begin_kick(&mut self, now: Instant, reason: KickReason) -> Decision {
        self.enter(Phase::KickMuted, now);
        self.last_reason = Some(reason);
        self.silent_samples = 0;
        self.connect_kick_pending = false;
        match reason {
            KickReason::Silence => self.silence_kicks += 1,
            KickReason::Manual => self.reset_budget(),
            KickReason::Connected => {}
        }
        decision(Action::Mute, Event::KickStarted { reason, attempt: self.silence_kicks }, MUTE_HOLD)
    }

    fn observe(&mut self, sample: &Sample, now: Instant, manual: bool, auto_enabled: bool) -> Decision {
        let idle = decision(Action::None, Event::None, SAMPLE_INTERVAL);
        let skipped = decision(Action::None, if manual { Event::ManualSkipped } else { Event::None }, SAMPLE_INTERVAL);
        if !(sample.endpoint_found && sample.session_found) {
            self.session_seen_at = None;
            self.silent_samples = 0;
            self.was_streaming = false;
            return skipped;
        }
        let seen_at = *self.session_seen_at.get_or_insert(now);
        let streaming = sample.is_streaming.unwrap_or(false);
        if streaming && !self.was_streaming {
            self.heard_audio = false;
            self.reset_budget();
        }
        self.was_streaming = streaming;
        if sample.session_muted {
            self.silent_samples = 0;
            self.connect_kick_pending = false;
            self.awaiting_recovery = false;
            return skipped;
        }
        if sample.peak > SILENCE_PEAK {
            self.silent_samples = 0;
            self.reset_budget();
            self.connect_kick_pending = false;
            self.heard_audio = true;
            let recovered = std::mem::take(&mut self.awaiting_recovery);
            if manual {
                return self.begin_kick(now, KickReason::Manual);
            }
            return if recovered { decision(Action::None, Event::Recovered, SAMPLE_INTERVAL) } else { idle };
        }
        if manual {
            return self.begin_kick(now, KickReason::Manual);
        }
        if !auto_enabled {
            return idle;
        }
        if self.connect_kick_pending {
            if now.saturating_duration_since(seen_at) >= SESSION_SETTLE {
                return self.begin_kick(now, KickReason::Connected);
            }
            return idle;
        }
        if !streaming {
            self.silent_samples = 0;
            self.awaiting_recovery = false;
            return idle;
        }
        if self.heard_audio {
            self.silent_samples = 0;
            return idle;
        }
        self.silent_samples += 1;
        if self.silent_samples < SILENT_SAMPLES_BEFORE_KICK {
            return idle;
        }
        if self.silence_kicks >= MAX_SILENCE_KICKS {
            self.silent_samples = SILENT_SAMPLES_BEFORE_KICK;
            self.awaiting_recovery = false;
            if !std::mem::replace(&mut self.exhausted, true) {
                return decision(Action::None, Event::Exhausted, SAMPLE_INTERVAL);
            }
            return idle;
        }
        if self.next_silence_kick_at.is_some_and(|t| now < t) {
            self.silent_samples = SILENT_SAMPLES_BEFORE_KICK;
            return idle;
        }
        self.begin_kick(now, KickReason::Silence)
    }
}

#[derive(Default)]
pub struct Tracker {
    current: Option<(String, Recovery)>,
}

impl Tracker {
    pub fn follow(&mut self, playing: Option<&str>) -> Option<String> {
        if self.current.as_ref().map(|(id, _)| id.as_str()) == playing {
            return None;
        }
        let left = self.current.take().filter(|(_, r)| r.phase() == Phase::KickMuted).map(|(id, _)| id);
        self.current = playing.map(|id| (id.to_string(), Recovery::new()));
        left
    }

    pub fn id(&self) -> Option<&str> {
        self.current.as_ref().map(|(id, _)| id.as_str())
    }

    pub fn recovery_mut(&mut self) -> Option<&mut Recovery> {
        self.current.as_mut().map(|(_, r)| r)
    }

    pub fn recovery(&self) -> Option<&Recovery> {
        self.current.as_ref().map(|(_, r)| r)
    }
}

fn decision(action: Action, event: Event, next_wake: Duration) -> Decision {
    Decision { action, event, next_wake }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_SESSION: Sample = Sample { endpoint_found: false, session_found: false, session_muted: false, is_streaming: None, peak: 0.0 };
    const PAUSED: Sample = Sample { endpoint_found: true, session_found: true, session_muted: false, is_streaming: Some(false), peak: 0.0 };
    const STALLED: Sample = Sample { endpoint_found: true, session_found: true, session_muted: false, is_streaming: Some(true), peak: 0.0 };
    const PLAYING: Sample = Sample { endpoint_found: true, session_found: true, session_muted: false, is_streaming: Some(true), peak: 0.05 };
    const USER_MUTED: Sample = Sample { endpoint_found: true, session_found: true, session_muted: true, is_streaming: Some(true), peak: 0.0 };

    struct Harness {
        r: Recovery,
        now: Instant,
        auto: bool,
    }

    impl Harness {
        fn new() -> Self {
            Harness { r: Recovery::new(), now: Instant::now(), auto: true }
        }

        fn step(&mut self, s: Sample) -> Decision {
            self.step_m(s, false)
        }

        fn step_m(&mut self, s: Sample, manual: bool) -> Decision {
            let d = self.r.step(&s, self.now, manual, self.auto);
            self.now += d.next_wake;
            d
        }

        fn finish_kick(&mut self, s: Sample) {
            assert_eq!(self.step(s).action, Action::Unmute);
            assert_eq!(self.r.phase(), Phase::KickSettling);
        }

        fn skip_connect_kick(&mut self) {
            assert_eq!(self.step(PLAYING).action, Action::None);
        }

        fn end_episode(&mut self) {
            assert_eq!(self.step(PAUSED).action, Action::None);
        }
    }

    fn started(d: &Decision) -> Option<KickReason> {
        match d.event {
            Event::KickStarted { reason, .. } if d.action == Action::Mute => Some(reason),
            _ => None,
        }
    }

    #[test]
    fn connect_kick_waits_for_the_session() {
        let mut h = Harness::new();
        for _ in 0..5 {
            assert_eq!(h.step(NO_SESSION).action, Action::None);
        }
        assert_eq!(h.step(PAUSED).action, Action::None);
        let kick = h.step(PAUSED);
        assert_eq!(started(&kick), Some(KickReason::Connected));
        assert_eq!(kick.next_wake, MUTE_HOLD);
        h.finish_kick(PAUSED);
        for _ in 0..21 {
            assert_eq!(h.step(PAUSED).action, Action::None);
        }
    }

    #[test]
    fn audible_audio_skips_the_connect_kick() {
        let mut h = Harness::new();
        h.skip_connect_kick();
        for _ in 0..10 {
            assert_eq!(h.step(PLAYING).action, Action::None);
        }
        for _ in 0..5 {
            assert_eq!(h.step(PAUSED).action, Action::None);
        }
    }

    #[test]
    fn user_muted_session_is_never_touched() {
        let mut h = Harness::new();
        for _ in 0..10 {
            assert_eq!(h.step(USER_MUTED).action, Action::None);
        }
        let manual = h.step_m(USER_MUTED, true);
        assert_eq!((manual.action, manual.event), (Action::None, Event::ManualSkipped));
        assert_eq!(h.step(STALLED).action, Action::None);
        assert_eq!(h.step(STALLED).action, Action::None);
        assert_eq!(started(&h.step(STALLED)), Some(KickReason::Silence));
    }

    #[test]
    fn stalled_stream_is_kicked_and_recovers() {
        let mut h = Harness::new();
        h.skip_connect_kick();
        h.end_episode();
        assert_eq!(h.step(STALLED).action, Action::None);
        assert_eq!(h.step(STALLED).action, Action::None);
        let kick = h.step(STALLED);
        assert_eq!(kick.event, Event::KickStarted { reason: KickReason::Silence, attempt: 1 });
        assert_eq!(h.r.kicks(), 1);
        h.finish_kick(STALLED);
        let recovered = h.step(PLAYING);
        assert_eq!((recovered.action, recovered.event), (Action::None, Event::Recovered));
        assert_eq!(h.r.kicks(), 0);
    }

    #[test]
    fn silence_after_audio_is_content() {
        let mut h = Harness::new();
        h.skip_connect_kick();
        for _ in 0..60 {
            assert_eq!(h.step(STALLED).action, Action::None);
        }
        assert!(h.r.heard_audio());
        h.end_episode();
        assert_eq!(h.step(STALLED).action, Action::None);
        assert_eq!(h.step(STALLED).action, Action::None);
        assert_eq!(h.step(STALLED).action, Action::Mute);
    }

    #[test]
    fn recovery_is_not_reported_across_episodes() {
        let mut h = Harness::new();
        h.skip_connect_kick();
        h.end_episode();
        for _ in 0..3 {
            h.step(STALLED);
        }
        assert_eq!(h.r.phase(), Phase::KickMuted);
        h.finish_kick(STALLED);
        assert_eq!(h.step(PAUSED).event, Event::None);
        for _ in 0..5 {
            h.step(PAUSED);
        }
        assert_eq!(h.step(PLAYING).event, Event::None);
    }

    #[test]
    fn digital_silence_exhausts_the_budget() {
        let mut h = Harness::new();
        h.skip_connect_kick();
        h.end_episode();
        let (mut kicks, mut exhausted) = (0, 0);
        let mut last_kick_at = h.now;
        for _ in 0..400 {
            let before = h.now;
            let d = h.step(STALLED);
            if d.action == Action::Mute {
                if kicks == 1 {
                    assert!(before - last_kick_at >= Duration::from_secs(3));
                }
                if kicks == 2 {
                    assert!(before - last_kick_at >= Duration::from_secs(10));
                }
                last_kick_at = before;
                kicks += 1;
            }
            if d.event == Event::Exhausted {
                exhausted += 1;
            }
        }
        assert_eq!(kicks, MAX_SILENCE_KICKS);
        assert_eq!(exhausted, 1);
        assert!(h.r.exhausted());
        assert_eq!(h.r.phase(), Phase::Observing);
        for _ in 0..3 {
            assert_eq!(h.step(PAUSED).action, Action::None);
        }
        assert!(!h.r.exhausted());
        assert!((0..10).any(|_| h.step(STALLED).action == Action::Mute));
    }

    #[test]
    fn manual_request() {
        let mut h = Harness::new();
        let no_session = h.step_m(NO_SESSION, true);
        assert_eq!((no_session.action, no_session.event), (Action::None, Event::ManualSkipped));
        h.skip_connect_kick();
        let manual = h.step_m(PLAYING, true);
        assert_eq!(started(&manual), Some(KickReason::Manual));
        assert_eq!(h.r.kick_reason(), Some(KickReason::Manual));
        assert_ne!(h.step_m(PLAYING, true).action, Action::Mute);
    }

    #[test]
    fn lost_session_ends_the_mute_hold_immediately() {
        let mut h = Harness::new();
        h.skip_connect_kick();
        assert_eq!(h.step_m(PLAYING, true).action, Action::Mute);
        h.now -= MUTE_HOLD - Duration::from_millis(100);
        assert_eq!(h.step(NO_SESSION).action, Action::Unmute);
    }

    #[test]
    fn unknown_streaming_state_is_not_a_stall() {
        let mut h = Harness::new();
        h.skip_connect_kick();
        let unknown = Sample { endpoint_found: true, session_found: true, ..Sample::default() };
        for _ in 0..20 {
            assert_eq!(h.step(unknown).action, Action::None);
        }
    }

    #[test]
    fn restarting_holds_between_silence_kicks() {
        let mut h = Harness::new();
        h.skip_connect_kick();
        h.end_episode();
        for _ in 0..3 {
            h.step(STALLED);
        }
        assert_eq!(h.r.restarting(), Some(1));
        h.finish_kick(STALLED);
        for _ in 0..2 {
            h.step(STALLED);
            assert_eq!(h.r.restarting(), Some(1));
        }
        h.step(PLAYING);
        assert_eq!(h.r.restarting(), None);
    }

    #[test]
    fn connect_kick_then_silence_kicks_then_exhausted() {
        let mut h = Harness::new();
        let mut reasons = vec![];
        let mut exhausted = 0;
        for _ in 0..120 {
            let d = h.step(STALLED);
            if let Some(r) = started(&d) {
                reasons.push(r);
            }
            if d.event == Event::Exhausted {
                exhausted += 1;
            }
        }
        assert_eq!(reasons, vec![KickReason::Connected, KickReason::Silence, KickReason::Silence, KickReason::Silence]);
        assert_eq!(exhausted, 1);
    }

    #[test]
    fn tracker_keeps_recovery_when_playing_device_is_unchanged() {
        let mut t = Tracker::default();
        assert_eq!(t.follow(Some("fire")), None);
        let now = Instant::now();
        let r = t.recovery_mut().unwrap();
        r.step(&PLAYING, now, false, true);
        r.step(&PLAYING, now + SAMPLE_INTERVAL, true, true);
        assert_eq!(t.follow(Some("fire")), None);
        assert_eq!(t.recovery_mut().unwrap().phase(), Phase::KickMuted);
    }

    #[test]
    fn tracker_reports_a_device_left_muted() {
        let mut t = Tracker::default();
        t.follow(Some("fire"));
        let now = Instant::now();
        let r = t.recovery_mut().unwrap();
        r.step(&PLAYING, now, false, true);
        assert_eq!(r.step(&PLAYING, now + SAMPLE_INTERVAL, true, true).action, Action::Mute);
        assert_eq!(t.follow(Some("phone")), Some("fire".to_string()));
        assert_eq!(t.id(), Some("phone"));
        assert_eq!(t.follow(None), None);
        assert_eq!(t.id(), None);
    }

    #[test]
    fn auto_off_only_manual() {
        let mut h = Harness::new();
        h.auto = false;
        for _ in 0..30 {
            assert_eq!(h.step(STALLED).action, Action::None);
        }
        assert_eq!(started(&h.step_m(STALLED, true)), Some(KickReason::Manual));
    }
}
