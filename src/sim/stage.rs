use crate::sim::timer::CdTimer;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct StageClass {
    value: i32,
    changed: u8,
    timer: CdTimer,
    rate: i32,
    increment: i32,
}

impl StageClass {

    pub const fn constructed(now: i32) -> Self {
        Self {
            value: 0,
            changed: 0,
            timer: CdTimer::started(now, 0),
            rate: 0,
            increment: 1,
        }
    }

    pub fn advances(&self, now: i32) -> bool {
        (self.timer.expired(now) && self.rate != 0) || self.changed != 0
    }

    pub fn rests(&self) -> bool {
        self.rate == 0 && self.changed == 0
    }

    pub fn advance(&mut self, now: i32) -> bool {
        let stepped = self.timer.expired(now) && self.rate != 0;
        self.changed = u8::from(stepped);
        if stepped {
            self.value = self.value.wrapping_add(self.increment);
            self.timer.start(now, self.rate);
        }
        stepped
    }

    pub fn restart(&mut self, value: i32, now: i32, rate: i32) {
        self.value = value;
        self.timer.start(now, rate);
        self.rate = rate;
    }

    pub(crate) fn set_value(&mut self, value: i32) {
        self.value = value;
    }

    pub const fn value(&self) -> i32 {
        self.value
    }

    pub const fn changed(&self) -> bool {
        self.changed != 0
    }

    #[cfg(any(test, feature = "test-support"))]
    pub const fn timer(&self) -> CdTimer {
        self.timer
    }

    pub(crate) fn set_rate(&mut self, rate: i32) {
        self.rate = rate;
    }

    pub const fn rate(&self) -> i32 {
        self.rate
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn from_native_fixture(
        value: i32,
        changed: u8,
        timer: CdTimer,
        rate: i32,
        increment: i32,
    ) -> Self {
        Self {
            value,
            changed,
            timer,
            rate,
            increment,
        }
    }
}
