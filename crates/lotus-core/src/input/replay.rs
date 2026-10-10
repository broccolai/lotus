use super::{AltFallback, AltKey, KeyEvent, PressedKeys, Transition, key};

/// Maximum number of events delivered before yielding to the input message loop.
pub const REPLAY_BATCH_CAPACITY: usize = 16;
type ReplayBatch = [Option<ReplayKey>; REPLAY_BATCH_CAPACITY];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplayKey {
    pub key: u16,
    pub transition: Transition,
}

/// A resumable native Alt+Tab session. Only delivered Tab presses consume cycles;
/// modifiers belong to replay until a physical press takes over their ownership.
#[derive(Clone, Copy)]
pub struct AltTabReplay {
    remaining: u32,
    reverse: bool,
    alt_key: AltKey,
    physical: PressedKeys,
    owned_alt: Option<u16>,
    owned_shift: Option<u16>,
    released_alt: u8,
    released_shift: u8,
    tab_down: bool,
    session_started: bool,
    physical_alt_session: bool,
}

impl AltTabReplay {
    pub fn new(fallback: AltFallback) -> Self {
        let mut physical = PressedKeys::default();
        physical.set(fallback.alt_key.virtual_key(), fallback.alt_is_held);
        for (bit, key) in shift_keys() {
            physical.set(key, fallback.shift_mask & bit != 0);
        }
        Self {
            remaining: fallback.steps.unsigned_abs(),
            reverse: fallback.steps < 0,
            alt_key: fallback.alt_key,
            physical,
            owned_alt: None,
            owned_shift: None,
            released_alt: 0,
            released_shift: 0,
            tab_down: false,
            session_started: false,
            physical_alt_session: fallback.alt_is_held,
        }
    }

    /// Reconcile physical input immediately before sending a batch. Injected
    /// events must be excluded from this snapshot by the native adapter.
    pub fn refresh_modifiers(&mut self, physical: PressedKeys) {
        self.physical = physical;
        self.released_alt &= alt_mask(physical);
        self.released_shift &= self.physical.shift_mask();
        if self.owned_alt.is_some_and(|key| physical.is_down(key)) {
            self.owned_alt = None;
            self.physical_alt_session = true;
        }
        if self.owned_shift.is_some_and(|key| physical.is_down(key)) {
            self.owned_shift = None;
        }
        if !self.session_started {
            self.physical_alt_session = physical.alt_down();
        } else if self.physical_alt_session && !physical.alt_down() {
            // The physical release committed the native session. Further Tab
            // presses would be delivered to the foreground application.
            self.remaining = 0;
        }
    }

    /// Observe every physical transition, including release/repress pairs whose
    /// final held-key snapshot is unchanged. Own injected events are ignored.
    pub fn observe_key(&mut self, event: KeyEvent) {
        if !event.self_injected {
            let mut physical = self.physical;
            physical.set(event.key, event.transition == Transition::Down);
            self.refresh_modifiers(physical);
        }
    }

    /// Freeze the submitted events while the native call can reenter the hook.
    pub fn begin_batch(self) -> AltTabReplayBatch {
        AltTabReplayBatch {
            keys: self.pending_keys(),
            observed: 0,
            replay: self,
        }
    }

    /// Events to send next. Reading the batch does not advance the replay.
    pub fn pending_keys(&self) -> ReplayBatch {
        let mut batch = BatchBuilder::new(*self);
        if batch.state.tab_down {
            batch.push(key::TAB, Transition::Up);
        }
        if batch.state.remaining != 0 {
            batch.prepare_modifiers();
            while batch.state.remaining != 0 && batch.len + 2 <= REPLAY_BATCH_CAPACITY {
                batch.push(key::TAB, Transition::Down);
                batch.push(key::TAB, Transition::Up);
            }
        }
        if batch.state.remaining == 0 {
            batch.finish_modifiers();
        }
        batch.keys
    }

    /// Record the prefix actually delivered by the native input API.
    pub fn acknowledge(&mut self, delivered: usize) {
        for event in self.pending_keys().into_iter().flatten().take(delivered) {
            self.apply(event);
        }
    }

    pub fn is_complete(&self) -> bool {
        self.remaining == 0
            && !self.tab_down
            && self.owned_alt.is_none()
            && self.owned_shift.is_none()
            && self.released_alt == 0
            && self.released_shift == 0
    }

    /// Release replay-owned keys and restore held physical modifiers without
    /// walking any remaining windows. This also respects transferred ownership.
    pub fn abort_keys(&self, physical: PressedKeys) -> ReplayBatch {
        let mut cancelled = *self;
        cancelled.refresh_modifiers(physical);
        cancelled.cancel();
        cancelled.pending_keys()
    }

    /// Keep only modifier and partially delivered Tab cleanup work.
    pub const fn cancel(&mut self) {
        self.remaining = 0;
    }

    fn apply(&mut self, event: ReplayKey) {
        let down = event.transition == Transition::Down;
        match event.key {
            key::TAB => {
                self.tab_down = down;
                if down {
                    self.remaining = self.remaining.saturating_sub(1);
                    self.session_started = true;
                }
            }
            key::LEFT_ALT | key::RIGHT_ALT => {
                let bit = if event.key == key::LEFT_ALT {
                    1
                } else {
                    2
                };
                if down {
                    self.released_alt &= !bit;
                    self.owned_alt =
                        (!self.physical.is_down(event.key)).then_some(event.key);
                } else {
                    if self.owned_alt == Some(event.key) {
                        self.owned_alt = None;
                    }
                    if self.physical.is_down(event.key) {
                        self.released_alt |= bit;
                    }
                }
            }
            key::LEFT_SHIFT | key::RIGHT_SHIFT => {
                let bit = if event.key == key::LEFT_SHIFT {
                    1
                } else {
                    2
                };
                if down {
                    self.released_shift &= !bit;
                    if !self.physical.is_down(event.key) {
                        self.owned_shift = Some(event.key);
                    }
                } else {
                    if self.owned_shift == Some(event.key) {
                        self.owned_shift = None;
                    }
                    if self.physical.is_down(event.key) {
                        self.released_shift |= bit;
                    }
                }
            }
            _ => {}
        }
    }
}

/// An immutable submission and its ordered hook observations. A physical press
/// can transfer ownership without changing which events `SendInput` submitted.
pub struct AltTabReplayBatch {
    keys: ReplayBatch,
    observed: usize,
    replay: AltTabReplay,
}

impl AltTabReplayBatch {
    pub const fn keys(&self) -> &ReplayBatch {
        &self.keys
    }

    pub fn observe_key(&mut self, event: KeyEvent) {
        if event.self_injected {
            let injected = ReplayKey {
                key: event.key,
                transition: event.transition,
            };
            if self.keys.get(self.observed).copied().flatten() == Some(injected) {
                self.replay.apply(injected);
                self.observed += 1;
            }
        } else {
            self.replay.observe_key(event);
        }
    }

    /// Complete the actual submitted prefix, never a newly generated batch.
    /// Observed injected events have already been applied in physical-input order.
    pub fn finish(mut self, delivered: usize) -> AltTabReplay {
        for event in self
            .keys
            .into_iter()
            .take(delivered)
            .skip(self.observed)
            .flatten()
        {
            self.replay.apply(event);
        }
        self.replay
    }
}

struct BatchBuilder {
    state: AltTabReplay,
    keys: ReplayBatch,
    len: usize,
}

impl BatchBuilder {
    fn new(state: AltTabReplay) -> Self {
        Self {
            state,
            keys: [None; REPLAY_BATCH_CAPACITY],
            len: 0,
        }
    }

    fn push(&mut self, key: u16, transition: Transition) {
        if self.len == REPLAY_BATCH_CAPACITY {
            return;
        }
        let event = ReplayKey { key, transition };
        self.keys[self.len] = Some(event);
        self.len += 1;
        self.state.apply(event);
    }

    fn prepare_modifiers(&mut self) {
        if !self.state.reverse {
            for (bit, key) in shift_keys() {
                if self.state.physical.is_down(key) && self.state.released_shift & bit == 0
                {
                    self.push(key, Transition::Up);
                }
            }
        }
        if self.state.owned_alt.is_none() && !self.state.physical.alt_down() {
            self.push(self.state.alt_key.virtual_key(), Transition::Down);
        }
        if self.state.reverse
            && self.state.owned_shift.is_none()
            && self.state.physical.shift_mask() == 0
        {
            self.push(key::LEFT_SHIFT, Transition::Down);
        }
    }

    fn finish_modifiers(&mut self) {
        for key in [self.state.owned_shift, self.state.owned_alt]
            .into_iter()
            .flatten()
        {
            self.push(key, Transition::Up);
        }
        for (bit, key) in shift_keys() {
            if self.state.released_shift & bit != 0 {
                self.push(key, Transition::Down);
            }
        }
        for (bit, key) in alt_keys() {
            if self.state.released_alt & bit != 0 {
                self.push(key, Transition::Down);
            }
        }
    }
}

const fn shift_keys() -> [(u8, u16); 2] {
    [(1, key::LEFT_SHIFT), (2, key::RIGHT_SHIFT)]
}

const fn alt_keys() -> [(u8, u16); 2] {
    [(1, key::LEFT_ALT), (2, key::RIGHT_ALT)]
}

fn alt_mask(physical: PressedKeys) -> u8 {
    u8::from(physical.is_down(key::LEFT_ALT))
        | (u8::from(physical.is_down(key::RIGHT_ALT)) << 1)
}
