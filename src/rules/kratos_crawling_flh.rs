use super::{flh::Flh, ini_parser::IniSection};

pub(super) fn read(art: &IniSection, base: &mut [[i32; 3]; 4], elite: &mut [[i32; 3]; 4]) {
    for (slot, fire, elite_fire, prone) in [
        (
            0,
            "PrimaryFireFLH",
            "ElitePrimaryFireFLH",
            "PrimaryCrawlingFLH",
        ),
        (
            1,
            "SecondaryFireFLH",
            "EliteSecondaryFireFLH",
            "SecondaryCrawlingFLH",
        ),
    ] {
        let standing = art.read_kratos_coord3(fire, [0; 3]);
        let elite_standing = art.read_kratos_coord3(elite_fire, standing);
        base[2 + slot] = standing;
        elite[2 + slot] = elite_standing;
        base[slot] = crate::rules::kratos_switch::kratos_read(|| {
            art.read_kratos_coord3(prone, [standing[0], standing[1], 20])
        });
        let elite_default = [elite_standing[0], elite_standing[1], 20];
        elite[slot] = if slot == 0 {
            crate::rules::kratos_switch::kratos_read(|| {
                art.read_kratos_coord3("ElitePrimaryCrawlingFLH", elite_default)
            })
        } else {

            art.read_kratos_coord3(elite_fire, elite_default)
        };
    }
}

pub(crate) struct CrawlingFlh<'a> {
    pub(super) base: &'a [[i32; 3]; 4],
    pub(super) elite: &'a [[i32; 3]; 4],
}

impl<'a> CrawlingFlh<'a> {

    pub(crate) fn flh(&self, slot: usize, elite: bool, prone: bool) -> Flh {
        let offsets = if elite { self.elite } else { self.base };
        offsets[if prone { slot } else { 2 + slot }].into()
    }

    pub(crate) fn arrays(&self) -> [&'a [[i32; 3]; 4]; 2] {
        [self.base, self.elite]
    }
}
