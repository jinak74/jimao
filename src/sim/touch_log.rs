#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touched {

    All,

    Ids(Vec<u64>),
}

impl Touched {

    pub fn absorb(&mut self, later: Touched) {
        match (&mut *self, later) {
            (Touched::All, _) => {}
            (this, Touched::All) => *this = Touched::All,
            (Touched::Ids(ids), Touched::Ids(more)) => ids.extend(more),
        }
    }
}

#[derive(Debug)]
struct TouchLog {
    ids: Vec<u64>,

    all: bool,

    narrow: bool,
}

impl TouchLog {

    fn everything() -> Self {
        Self {
            ids: Vec::new(),
            all: true,
            narrow: false,
        }
    }

    fn note(&mut self, id: u64, broad: bool, stored: usize) {
        if self.all || (broad && self.narrow) || self.ids.last() == Some(&id) {
            return;
        }

        if self.ids.len() > stored.saturating_mul(4) + 4096 {
            self.note_all();
            return;
        }
        self.ids.push(id);
    }

    fn note_all(&mut self) {
        self.ids = Vec::new();
        self.all = true;
    }

    fn take(&mut self) -> Touched {
        let log = std::mem::replace(
            self,
            Self {
                ids: Vec::new(),
                all: false,
                narrow: self.narrow,
            },
        );
        if log.all {
            Touched::All
        } else {
            Touched::Ids(log.ids)
        }
    }
}

#[derive(Debug)]
pub(crate) struct TouchLogs<const N: usize> {
    logs: [TouchLog; N],

    #[cfg(any(test, feature = "test-support"))]
    hand_outs: u64,
}

impl<const N: usize> TouchLogs<N> {

    pub(crate) fn everything() -> Self {
        Self {
            logs: std::array::from_fn(|_| TouchLog::everything()),
            #[cfg(any(test, feature = "test-support"))]
            hand_outs: 0,
        }
    }

    pub(crate) fn note(&mut self, id: u64, stored: usize) {
        self.note_kind(id, false, stored);
    }

    pub(crate) fn note_kind(&mut self, id: u64, broad: bool, stored: usize) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.hand_outs += 1;
        }
        for log in &mut self.logs {
            log.note(id, broad, stored);
        }
    }

    pub(crate) fn set_narrow(&mut self, reader: usize, narrow: bool) {
        self.logs[reader].narrow = narrow;
    }

    pub(crate) fn note_all(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.hand_outs += 1;
        }
        for log in &mut self.logs {
            log.note_all();
        }
    }

    pub(crate) fn take(&mut self, reader: usize) -> Touched {
        self.logs[reader].take()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn hand_outs(&self) -> u64 {
        self.hand_outs
    }
}

impl<const N: usize> Default for TouchLogs<N> {
    fn default() -> Self {
        Self::everything()
    }
}

impl<const N: usize> Clone for TouchLogs<N> {
    fn clone(&self) -> Self {
        Self::everything()
    }
}

impl<const N: usize> PartialEq for TouchLogs<N> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<const N: usize> Eq for TouchLogs<N> {}

pub use crate::util::debug_checks::live_read_check_enabled;
