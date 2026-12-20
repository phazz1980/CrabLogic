use std::time::{Duration, Instant};

/// One Join edge opens a 60s window that pairs all pending unpaired stacks
/// sequentially (with a brief pause between them so the coordinator finishes
/// interviewing each device). Saved memberships have their own restore queue.
pub(crate) struct JoinQueue {
    pending: std::collections::VecDeque<usize>,
    restore: std::collections::VecDeque<usize>,
    selected: Option<usize>,
    active: Option<usize>,
    deadline: Instant,
    exchange: bool,
    until: Option<Instant>,
    exclusive_until: Instant,
}

impl JoinQueue {
    pub(crate) fn new(saved: impl IntoIterator<Item = bool>, now: Instant) -> Self {
        let mut pending = std::collections::VecDeque::new();
        let mut restore = std::collections::VecDeque::new();
        for (i, paired) in saved.into_iter().enumerate() {
            if paired {
                restore.push_back(i)
            } else {
                pending.push_back(i)
            }
        }
        Self {
            pending,
            restore,
            selected: None,
            active: None,
            deadline: now,
            exchange: false,
            until: None,
            exclusive_until: now,
        }
    }

    pub(crate) fn open(&mut self, now: Instant) -> Option<usize> {
        if self.selected.is_some() {
            return None;
        }
        let i = self.pending.pop_front()?;
        self.selected = Some(i);
        self.until = Some(now + Duration::from_secs(60));
        Some(i)
    }

    pub(crate) fn close(&mut self) {
        self.until = None;
        if self.selected.is_some() && self.selected != self.active {
            self.pending.push_back(self.selected.take().unwrap());
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.active.is_some() || self.selected.is_some() || !self.restore.is_empty()
    }

    pub(crate) fn window_expired(&self, now: Instant) -> bool {
        self.until.is_some_and(|end| now >= end)
    }

    pub(crate) fn next(&mut self, now: Instant) -> Option<usize> {
        if self.active.is_some() || now < self.deadline {
            return None;
        }
        self.active = self.restore.pop_front().or_else(|| {
            self.selected
                .filter(|_| self.until.is_some() && !self.window_expired(now))
        });
        let index = self.active?;
        self.exchange = false;
        self.deadline = now + Duration::from_secs(12);
        Some(index)
    }

    pub(crate) fn running(&self, index: usize) -> bool {
        self.active == Some(index)
    }

    pub(crate) fn disconnected(&mut self, index: usize, saved: bool) {
        if saved {
            self.restore.push_back(index)
        } else {
            self.pending.push_back(index)
        }
    }

    /// Keep only the first short exchange exclusive. Let joined siblings
    /// service their parent between long retries on the same channel.
    pub(crate) fn radio_owner(&self, stage: &str, now: Instant) -> Option<usize> {
        self.active
            .filter(|_| self.exchange && now < self.exclusive_until && stage != "complete")
    }

    pub(crate) fn active_index(&self) -> Option<usize> {
        self.active
    }

    pub(crate) fn extend_exchange(&mut self, now: Instant) {
        if !self.exchange {
            self.exchange = true;
            self.exclusive_until = now + Duration::from_secs(6);
            self.deadline = now + Duration::from_secs(60);
        }
    }

    pub(crate) fn expired(&self, now: Instant) -> Option<usize> {
        self.active.filter(|_| now >= self.deadline)
    }

    pub(crate) fn finish(&mut self, index: usize, success: bool, now: Instant) {
        debug_assert!(self.running(index));
        self.active = None;
        self.deadline = now + Duration::from_millis(if success { 6000 } else { 1200 });
        if self.selected == Some(index) {
            if success {
                if self.until.is_some() && !self.window_expired(now) {
                    self.selected = self.pending.pop_front();
                    if self.selected.is_none() {
                        self.until = None;
                    }
                } else {
                    self.selected = None;
                    self.until = None;
                }
            } else if self.until.is_none() || self.window_expired(now) {
                self.close();
            }
        } else if !success {
            // Restore failed. Keep the stored membership intact; a new edge
            // can retry this slot without affecting any healthy sibling.
            self.pending.push_back(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_slot_per_press_even_on_retry() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut q = JoinQueue::new([false, false, false], t);
        assert_eq!(q.next(t), None);
        assert_eq!(q.open(t), Some(0));
        assert_eq!(q.next(t), Some(0));
        assert_eq!(q.open(at(1)), None);
        q.finish(0, false, at(2));
        assert_eq!(q.next(at(4)), Some(0));
        q.finish(0, true, at(5));
        assert!(q.busy());
        assert_eq!(q.next(at(10)), None);
        assert_eq!(q.next(at(12)), Some(1));
        q.finish(1, true, at(13));
        assert_eq!(q.next(at(20)), Some(2));
        q.finish(2, true, at(21));
        assert!(!q.busy());
        assert_eq!(q.next(at(30)), None);
    }
    #[test]
    fn saved_slots_resume_without_pairing_new_ones() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut q = JoinQueue::new([true, false, true], t);
        assert_eq!(q.next(t), Some(0));
        q.finish(0, true, t);
        assert_eq!(q.next(at(6)), Some(2));
        q.finish(2, true, at(6));
        assert_eq!(q.next(at(13)), None);
        assert_eq!(q.open(at(14)), Some(1));
        assert_eq!(q.next(at(14)), Some(1));
        q.disconnected(0, false);
        q.finish(1, true, at(15));
        assert_eq!(q.next(at(22)), None);
        assert_eq!(q.open(at(22)), Some(0));
    }
    #[test]
    fn timeout_requires_new_edge() {
        let t = Instant::now();
        let later = t + Duration::from_secs(61);
        let mut q = JoinQueue::new([false, false], t);
        q.open(t);
        assert!(q.window_expired(later));
        q.close();
        assert_eq!(q.next(later), None);
        assert_eq!(q.open(later), Some(1));
        assert_eq!(q.next(later), Some(1));
        q.extend_exchange(later);
        assert_eq!(q.expired(later + Duration::from_secs(61)), Some(1));
        q.finish(1, false, later + Duration::from_secs(61));
        assert!(!q.busy());
    }
    #[test]
    fn no_press_disturbs_paired_slots() {
        let t = Instant::now();
        let mut q = JoinQueue::new([true, true], t);
        assert_eq!(q.open(t), None);
        q.next(t);
        q.finish(0, true, t);
        q.next(t + Duration::from_secs(6));
        q.finish(1, true, t + Duration::from_secs(6));
        assert_eq!(q.open(t + Duration::from_secs(13)), None);
        assert!(!q.busy());
    }
}
