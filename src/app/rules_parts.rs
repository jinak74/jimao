use serde::Serialize;

pub(crate) const VERSION: u8 = 1;

pub(crate) const MAX_BYTES: usize = 8192;

const LISTED: usize = 20;

const TEXT: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RulesParts {
    v: u8,

    #[serde(skip_serializing_if = "String::is_empty")]
    digest: String,
    files: Vec<RulesFile>,
    settings: RulesSettings,
    mod_check: Option<ModCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RulesFile {

    pub(crate) id: String,

    pub(crate) name: String,

    pub(crate) digest: String,

    pub(crate) source: String,

    pub(crate) changed: bool,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sections: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sections_more: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RulesSettings {
    pub(crate) terrain_deformation: bool,
    pub(crate) superweapon_limit: u8,

    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) building_production_queue: bool,

    pub(crate) ares: &'static str,

    pub(crate) ares_mix: bool,

    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) kratos: bool,

    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) npatch: bool,

    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) npatch_fixes: bool,

    pub(crate) ini_roots_stock: bool,

    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) ra2: bool,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) resources: Option<ResourceSelection>,
    #[serde(rename = "mod")]
    pub(crate) mod_in_use: Option<ModIdentity>,

    pub(crate) ini: AgreedIni,
}

pub(crate) type AgreedIni =
    std::collections::BTreeMap<&'static str, std::collections::BTreeMap<&'static str, String>>;

pub(crate) fn agreed_ini(
    ares: crate::util::ares_launch::AresSetting,
    kratos: crate::util::kratos_launch::KratosSetting,
    npatch: crate::util::npatch_launch::NpatchSetting,
    ra2: bool,
    personal: &crate::rules::personal_rules::PersonalRules,
) -> AgreedIni {
    let yes_no = |on: bool| if on { "yes" } else { "no" }.to_owned();
    let jim = std::collections::BTreeMap::from([
        ("Ares", ares.ini_value().to_owned()),
        ("Kratos", kratos.ini_value().to_owned()),
        ("NPatch", npatch.ini_value().to_owned()),
        ("RA2Mode", yes_no(ra2)),
        ("TerrainDeformation", yes_no(personal.terrain_deformation())),
        ("SuperweaponLimit", personal.superweapon_limit().to_string()),
    ]);
    AgreedIni::from([("JIM", jim)])
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ModIdentity {
    pub(crate) title: String,

    pub(crate) version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ResourceSelection {

    pub(crate) requires_ares: bool,

    pub(crate) roots: Vec<String>,

    pub(crate) archives: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ModCheck {
    pub(crate) changed: Vec<String>,
    pub(crate) missing: Vec<String>,
    pub(crate) extra: Vec<String>,
}

pub(crate) fn short_digest(digest: Option<&str>) -> String {
    digest.map_or_else(
        || "absent".to_owned(),
        |digest| digest.get(..16).unwrap_or(digest).to_owned(),
    )
}

impl RulesFile {

    pub(crate) fn set_sections(&mut self, mut sections: Vec<String>) {
        let more = sections.len().saturating_sub(LISTED);
        sections.truncate(LISTED);
        self.sections = Some(sections);
        self.sections_more = Some(more);
    }
}

impl RulesParts {
    pub(crate) fn new(
        files: Vec<RulesFile>,
        settings: RulesSettings,
        mod_check: Option<ModCheck>,
    ) -> Self {
        let mut parts = Self {
            v: VERSION,
            digest: String::new(),
            files,
            settings,
            mod_check,
        };

        for limit in [LISTED, 10, 5, 2, 0] {
            parts.limit_lists(limit);
            if parts.fits() {
                return parts;
            }
        }
        parts.shorten_text();
        while !parts.fits() && parts.files.pop().is_some() {}
        parts
    }

    fn fits(&mut self) -> bool {
        self.digest = self.canonical_digest();
        self.json().len() <= MAX_BYTES
    }

    fn shorten_text(&mut self) {
        let shorten = |text: &mut String| {
            if let Some((cut, _)) = text.char_indices().nth(TEXT) {
                text.truncate(cut);
                text.push('…');
            }
        };
        for file in &mut self.files {
            shorten(&mut file.name);
            shorten(&mut file.source);
        }
        if let Some(identity) = &mut self.settings.mod_in_use {
            shorten(&mut identity.title);
            shorten(&mut identity.version);
        }
        if let Some(selection) = &mut self.settings.resources {
            selection
                .roots
                .iter_mut()
                .chain(&mut selection.archives)
                .for_each(shorten);
        }
    }

    pub(crate) fn json(&self) -> String {
        serde_json::to_string(self).expect("rules parts serialize")
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> Self {
        Self::new(
            Vec::new(),
            RulesSettings {
                terrain_deformation: false,
                superweapon_limit: 0,
                building_production_queue: false,
                ares: "auto",
                ares_mix: false,
                kratos: false,
                npatch: false,
                npatch_fixes: false,
                ini_roots_stock: true,
                ra2: false,
                resources: None,
                mod_in_use: None,
                ini: AgreedIni::new(),
            },
            None,
        )
    }

    fn canonical_digest(&self) -> String {
        let canonical = Self {
            digest: String::new(),
            ..self.clone()
        };
        short_digest(Some(&crate::util::sha256::sha256_hex(
            canonical.json().as_bytes(),
        )))
    }

    fn limit_lists(&mut self, limit: usize) {
        for file in &mut self.files {
            if let (Some(sections), Some(more)) = (&mut file.sections, &mut file.sections_more) {
                *more += sections.len().saturating_sub(limit);
                sections.truncate(limit);
            }
        }
        if let Some(check) = &mut self.mod_check {
            for list in [&mut check.changed, &mut check.missing, &mut check.extra] {
                list.truncate(limit);
            }
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn settings() -> RulesSettings {
        RulesParts::for_test().settings
    }

    fn file(id: &str, changed: bool) -> RulesFile {
        RulesFile {
            id: id.into(),
            name: format!("{id}md.ini"),
            digest: "0123456789abcdef".into(),
            source: if changed { "loose" } else { "retail" }.into(),
            changed,
            sections: None,
            sections_more: None,
        }
    }

    #[test]
    fn the_digest_hashes_the_canonical_form_without_itself() {
        let parts = RulesParts::new(vec![file("rules", false)], settings(), None);
        let canonical = r#"{"v":1,"files":[{"id":"rules","name":"rulesmd.ini","digest":"0123456789abcdef","source":"retail","changed":false}],"settings":{"terrain_deformation":false,"superweapon_limit":0,"ares":"auto","ares_mix":false,"ini_roots_stock":true,"mod":null,"ini":{}},"mod_check":null}"#;
        assert_eq!(
            parts.digest,
            &crate::util::sha256::sha256_hex(canonical.as_bytes())[..16]
        );
        assert_eq!(
            parts.json(),
            canonical.replacen(
                r#""v":1,"#,
                &format!(r#""v":1,"digest":"{}","#, parts.digest),
                1
            )
        );
        let mut deformation = settings();
        deformation.terrain_deformation = true;
        assert_ne!(
            RulesParts::new(vec![file("rules", false)], deformation, None).digest,
            parts.digest
        );
        let mut queue = settings();
        queue.building_production_queue = true;
        let queue = RulesParts::new(vec![file("rules", false)], queue, None);
        assert_ne!(queue.digest, parts.digest);
        assert!(queue.json().contains(r#""superweapon_limit":0,"building_production_queue":true,"#));
        let mut ra2 = settings();
        ra2.ra2 = true;
        let ra2 = RulesParts::new(vec![file("rules", false)], ra2, None);
        assert_ne!(ra2.digest, parts.digest);
        assert!(ra2.json().contains(r#""ini_roots_stock":true,"ra2":true,"#));
    }

    #[test]
    fn every_personal_rules_switch_is_a_setting() {
        let mut all = settings();
        all.building_production_queue = true;
        let settings = serde_json::to_value(&all).unwrap();
        let personal = serde_json::to_value(
            crate::rules::personal_rules::PersonalRules::default(),
        )
        .unwrap();
        for key in personal.as_object().unwrap().keys() {
            assert!(
                settings.get(key).is_some(),
                "PersonalRules::{key} changes the rules digest but is not in RulesSettings"
            );
        }
    }

    #[test]
    fn lists_are_cut_to_twenty_names_and_then_to_the_size_cap() {
        let mut changed = file("art", true);
        changed.set_sections((0..25).map(|index| format!("Section{index:02}")).collect());
        let parts = RulesParts::new(vec![changed.clone()], settings(), None);
        let value: serde_json::Value = serde_json::from_str(&parts.json()).unwrap();
        assert_eq!(value["files"][0]["sections"].as_array().unwrap().len(), 20);
        assert_eq!(value["files"][0]["sections"][19], "Section19");
        assert_eq!(value["files"][0]["sections_more"], 5);

        let long = |prefix: &str| -> Vec<String> {
            (0..20)
                .map(|index| format!("{prefix}/{index}/{}", "x".repeat(150)))
                .collect()
        };
        changed.set_sections(long("Section"));
        let check = ModCheck {
            changed: long("Art"),
            missing: long("Maps"),
            extra: long("Notes"),
        };
        let parts = RulesParts::new(vec![changed], settings(), Some(check));
        let json = parts.json();
        assert!(json.len() <= MAX_BYTES, "{}", json.len());
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let sections = value["files"][0]["sections"].as_array().unwrap().len();
        assert!(sections < 20);
        assert_eq!(value["files"][0]["sections_more"], 20 - sections);
        assert_eq!(
            value["mod_check"]["changed"].as_array().unwrap().len(),
            sections
        );
    }

    #[test]
    fn the_cap_holds_past_the_lists_with_the_digest_of_what_is_emitted() {
        let long = |name: &str| format!("{name}{}", "x".repeat(3000));
        let mut settings = settings();
        settings.mod_in_use = Some(ModIdentity {
            title: long("Title"),
            version: long("1."),
        });
        let mut additions = file("map_additions", true);
        additions.name = long("Additions");
        let parts = RulesParts::new(vec![additions], settings.clone(), None);
        let value: serde_json::Value = serde_json::from_str(&parts.json()).unwrap();
        assert_eq!(value["files"].as_array().unwrap().len(), 1);
        assert_eq!(
            value["files"][0]["name"].as_str().unwrap().chars().count(),
            TEXT + 1
        );
        assert_eq!(
            value["settings"]["mod"]["title"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            TEXT + 1
        );

        let files: Vec<RulesFile> = (0..200)
            .map(|index| file(&format!("theater:{index}"), false))
            .collect();
        let parts = RulesParts::new(files, settings, None);
        let json = parts.json();
        assert!(json.len() <= MAX_BYTES, "{}", json.len());
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value["files"].as_array().unwrap().len() < 200);
        let canonical = json.replacen(&format!(r#""digest":"{}","#, parts.digest), "", 1);
        assert_eq!(
            parts.digest,
            &crate::util::sha256::sha256_hex(canonical.as_bytes())[..16]
        );
    }
}
