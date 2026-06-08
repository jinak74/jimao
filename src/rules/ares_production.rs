use crate::rules::ini_parser::IniSection;
use crate::rules::superweapon_type::TechnoTypeReference;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct ProductionTypeRules {
    cloneable: bool,

    cloned_at: Vec<String>,
    cloned_as: Option<TechnoTypeReference>,
    factory_plant_multiplier: NativeF64Bits,
    build_time_speed: Option<NativeF64Bits>,
    build_time_cost: Option<i32>,
    build_time_low_power_penalty: Option<NativeF64Bits>,
    build_time_min_low_power: Option<NativeF64Bits>,
    build_time_max_low_power: Option<NativeF64Bits>,
    build_time_multiple_factory: Option<NativeF64Bits>,

    cloning_facility: bool,
}

impl Default for ProductionTypeRules {
    fn default() -> Self {

        Self {
            cloneable: true,
            cloned_at: Vec::new(),
            cloned_as: None,
            factory_plant_multiplier: NativeF64Bits::ONE,
            build_time_speed: None,
            build_time_cost: None,
            build_time_low_power_penalty: None,
            build_time_min_low_power: None,
            build_time_max_low_power: None,
            build_time_multiple_factory: None,
            cloning_facility: false,
        }
    }
}

impl ProductionTypeRules {

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        cloned_at: Option<Vec<String>>,
        cloned_as: Option<Option<TechnoTypeReference>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.cloneable = section.read_ares_bool("Cloneable", self.cloneable);
        if let Some(cloned_at) = cloned_at {
            self.cloned_at = cloned_at;
        }
        if let Some(cloned_as) = cloned_as {
            self.cloned_as = cloned_as;
        }
        self.factory_plant_multiplier =
            section.read_ares_double_bits("FactoryPlant.Multiplier", self.factory_plant_multiplier);
        self.build_time_speed =
            section.read_ares_nullable_double_bits("BuildTime.Speed", self.build_time_speed);
        self.build_time_cost =
            section.read_ares_nullable_int("BuildTime.Cost", self.build_time_cost);
        self.build_time_low_power_penalty = section.read_ares_nullable_double_bits(
            "BuildTime.LowPowerPenalty",
            self.build_time_low_power_penalty,
        );
        self.build_time_min_low_power = section
            .read_ares_nullable_double_bits("BuildTime.MinLowPower", self.build_time_min_low_power);
        self.build_time_max_low_power = section
            .read_ares_nullable_double_bits("BuildTime.MaxLowPower", self.build_time_max_low_power);
        self.build_time_multiple_factory = section.read_ares_nullable_double_bits(
            "BuildTime.MultipleFactory",
            self.build_time_multiple_factory,
        );
    }

    pub(crate) fn read_building_pass(&mut self, section: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.cloning_facility = section.read_ares_bool("CloningFacility", self.cloning_facility);
    }

    pub(crate) fn validate(&mut self, factory: bool, source_has_factory: impl Fn(&str) -> bool) {
        self.cloned_at.retain(|source| !source_has_factory(source));
        if factory {
            self.cloning_facility = false;
        }
    }

    pub(crate) fn cloning_facility(&self) -> bool {
        self.cloning_facility
    }

    pub(crate) fn cloneable(&self) -> bool {
        self.cloneable
    }

    pub(crate) fn cloned_at(&self) -> &[String] {
        &self.cloned_at
    }

    pub(crate) fn cloned_as(&self) -> Option<&TechnoTypeReference> {
        self.cloned_as.as_ref()
    }

    pub(crate) fn factory_plant_multiplier(&self) -> NativeF64Bits {
        self.factory_plant_multiplier
    }

    pub(crate) fn build_time_speed(&self) -> Option<NativeF64Bits> {
        self.build_time_speed
    }

    pub(crate) fn build_time_cost(&self) -> Option<i32> {
        self.build_time_cost
    }

    pub(crate) fn build_time_low_power_penalty(&self) -> Option<NativeF64Bits> {
        self.build_time_low_power_penalty
    }

    pub(crate) fn build_time_min_low_power(&self) -> Option<NativeF64Bits> {
        self.build_time_min_low_power
    }

    pub(crate) fn build_time_max_low_power(&self) -> Option<NativeF64Bits> {
        self.build_time_max_low_power
    }

    pub(crate) fn build_time_multiple_factory(&self) -> Option<NativeF64Bits> {
        self.build_time_multiple_factory
    }
}
