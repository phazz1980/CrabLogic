//! Portable bounded queue for retained values; no NVS or device I/O.
pub const MAX_TEXT: usize = 128;
const INTS: usize = 32;
const TEXTS: usize = 4;
#[derive(Clone, Copy)]
struct IntEntry {
    used: bool,
    key: i32,
    value: u32,
    /// The write number of the value: the thread removes the entry only if it is still the one
    /// it wrote.
    gen: u32,
}

#[derive(Clone, Copy)]
pub struct TextEntry {
    used: bool,
    pub key: i32,
    /// Bytes in `data`: the text and the marker byte.
    pub len: u8,
    pub data: [u8; MAX_TEXT + 1],
    pub gen: u32,
}

const NO_INT: IntEntry = IntEntry {
    used: false,
    key: 0,
    value: 0,
    gen: 0,
};
const NO_TEXT: TextEntry = TextEntry {
    used: false,
    key: 0,
    len: 0,
    data: [0; MAX_TEXT + 1],
    gen: 0,
};

/// What the thread takes from the table (a copy; the entry stays until it is written).
#[derive(Clone, Copy)]
pub enum Job {
    Int { key: i32, value: u32, gen: u32 },
    Text(TextEntry),
}

/// Writes waiting for the thread. A "ceiling" lock (`board/spin.rs`): the scan puts and looks up,
/// the thread copies one entry out and later marks it done; the flash is touched outside it.
pub struct Pending {
    ints: [IntEntry; INTS],
    texts: [TextEntry; TEXTS],
    gen: u32,
}

impl Pending {
    pub const fn new() -> Self {
        Self {
            ints: [NO_INT; INTS],
            texts: [NO_TEXT; TEXTS],
            gen: 0,
        }
    }
    pub fn drained(&self) -> bool {
        !self.ints.iter().any(|e| e.used) && !self.texts.iter().any(|e| e.used)
    }
    pub fn text(&self, key: i32) -> Option<TextEntry> {
        self.texts.iter().find(|e| e.used && e.key == key).copied()
    }
    /// Only confirmed persistence removes a job; if a newer generation appeared
    /// while writing, keep it queued regardless of the older result.
    pub fn finish(&mut self, job: Job, confirmed: bool) {
        if !confirmed {
            return;
        }
        match job {
            Job::Int { key, gen, .. } => self.done_int(key, gen),
            Job::Text(e) => self.done_text(e.key, e.gen),
        }
    }

    fn next_gen(&mut self) -> u32 {
        self.gen = self.gen.wrapping_add(1);
        self.gen
    }

    /// Queues a word, or replaces the pending value of its key; `false` when the table is full.
    pub fn put_int(&mut self, key: i32, value: u32) -> bool {
        let gen = self.next_gen();
        let slot = match self.ints.iter().position(|e| e.used && e.key == key) {
            Some(i) => i,
            None => match self.ints.iter().position(|e| !e.used) {
                Some(i) => i,
                None => return false,
            },
        };
        self.ints[slot] = IntEntry {
            used: true,
            key,
            value,
            gen,
        };
        true
    }

    /// Queues a text (with its marker byte), as `put_int`.
    pub fn put_text(&mut self, key: i32, text: &[u8]) -> bool {
        if text.len() > MAX_TEXT {
            return false;
        }
        let gen = self.next_gen();
        let slot = match self.texts.iter().position(|e| e.used && e.key == key) {
            Some(i) => i,
            None => match self.texts.iter().position(|e| !e.used) {
                Some(i) => i,
                None => return false,
            },
        };
        let e = &mut self.texts[slot];
        e.used = true;
        e.key = key;
        e.gen = gen;
        e.data[..text.len()].copy_from_slice(text);
        e.data[text.len()] = 1;
        e.len = (text.len() + 1) as u8;
        true
    }

    pub fn int(&self, key: i32) -> Option<u32> {
        self.ints
            .iter()
            .find(|e| e.used && e.key == key)
            .map(|e| e.value)
    }

    pub fn next_job(&self) -> Option<Job> {
        if let Some(e) = self.ints.iter().find(|e| e.used) {
            return Some(Job::Int {
                key: e.key,
                value: e.value,
                gen: e.gen,
            });
        }
        self.texts.iter().find(|e| e.used).map(|e| Job::Text(*e))
    }

    /// The thread wrote the entry of `gen`; a newer value of the key stays for the next round.
    fn done_int(&mut self, key: i32, gen: u32) {
        if let Some(e) = self
            .ints
            .iter_mut()
            .find(|e| e.used && e.key == key && e.gen == gen)
        {
            e.used = false;
        }
    }

    fn done_text(&mut self, key: i32, gen: u32) {
        if let Some(e) = self
            .texts
            .iter_mut()
            .find(|e| e.used && e.key == key && e.gen == gen)
        {
            e.used = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_commit_keeps_pending_and_success_removes() {
        let mut p = Pending::new();
        assert!(p.put_int(1, 10));
        let first = p.next_job().unwrap();
        p.finish(first, false);
        assert!(!p.drained());
        assert_eq!(p.int(1), Some(10));
        p.finish(first, true);
        assert!(p.drained());
    }
    #[test]
    fn new_generation_survives_old_commit() {
        let mut p = Pending::new();
        assert!(p.put_int(1, 10));
        let first = p.next_job().unwrap();
        assert!(p.put_int(1, 20));
        p.finish(first, true);
        assert_eq!(p.int(1), Some(20));
        let next = p.next_job().unwrap();
        p.finish(next, true);
        assert!(p.drained());
    }
    #[test]
    fn text_retry_and_full() {
        let mut p = Pending::new();
        for k in 0..TEXTS as i32 {
            assert!(p.put_text(k, b"x"));
        }
        assert!(!p.put_text(10, b"x"));
        let first = p.next_job().unwrap();
        p.finish(first, false);
        assert!(!p.drained());
        assert!(p.text(0).is_some());
        assert!(p.put_text(0, b""));
        p.finish(first, true);
        assert_eq!(p.text(0).unwrap().len, 1);
        while let Some(job) = p.next_job() {
            p.finish(job, true);
        }
        assert!(p.drained());
        assert!(!p.put_text(0, &[0; MAX_TEXT + 1]));
    }
}
