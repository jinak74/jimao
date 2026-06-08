#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AresCountryParadrop {

    pub parachute_anim: Option<String>,

    pub aircraft: Option<String>,

    pub types: Vec<String>,

    pub counts: Vec<i32>,
}

impl AresCountryParadrop {

    pub(crate) fn inherit_from(&mut self, parent: &Self) {
        self.parachute_anim = parent.parachute_anim.clone();
        self.aircraft = parent.aircraft.clone();
        self.types = parent.types.clone();
        self.counts = parent.counts.clone();
    }

    pub fn lists(&self) -> Option<(&[String], &[i32])> {
        (!self.types.is_empty()).then_some((self.types.as_slice(), self.counts.as_slice()))
    }
}
