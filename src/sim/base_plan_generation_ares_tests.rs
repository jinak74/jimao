use super::*;
use crate::rules::ini_parser::IniFile;

#[test]
fn generic_stock_groups_replace_ai_families_and_ignore_alternates() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=MEMBER\n1=AI_POWER\n2=ALTERNATE\n3=Q\n\
         [AI]\nBuildPower=AI_POWER\n\
         [General]\nPrerequisitePower=MEMBER\nPrerequisitePowerAlternate=ALTERNATE\n\
         [Q]\nPrerequisite=POWER\n",
    ))
    .unwrap();
    let candidate = rules.object("Q").unwrap();
    for (name, expected) in [("MEMBER", true), ("AI_POWER", false), ("ALTERNATE", false)] {
        assert_eq!(
            prerequisites_satisfied(candidate, &[rules.object(name).unwrap()], &rules),
            expected,
            "{name}"
        );
    }
}

#[test]
fn planned_group_keeps_same_pass_boundary() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=A\n1=B\n2=Q\n\
         [GenericPrerequisites]\ncustom=B\n[Q]\nPrerequisite=custom\n",
    ))
    .unwrap();
    let candidate = rules.object("Q").unwrap();
    let mut priority = vec![rules.object("A").unwrap()];
    let pass_start_len = priority.len();
    priority.push(rules.object("B").unwrap());
    assert!(!prerequisites_satisfied(
        candidate,
        &priority[..pass_start_len],
        &rules
    ));
    assert!(prerequisites_satisfied(candidate, &priority, &rules));
}

#[test]
fn planned_members_do_not_recurse_into_another_group() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=A\n1=Q\n\
         [GenericPrerequisites]\ninner=A\nouter=inner\n[Q]\nPrerequisite=outer\n",
    ))
    .unwrap();
    assert!(!prerequisites_satisfied(
        rules.object("Q").unwrap(),
        &[rules.object("A").unwrap()],
        &rules
    ));
}

#[test]
fn planner_admits_any_prerequisite_list() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=A\n1=B\n2=Q\n\
         [Q]\nPrerequisite=A\nPrerequisite.Lists=1\nPrerequisite.List1=B\n",
    ))
    .unwrap();
    let candidate = rules.object("Q").unwrap();
    let planned = rules.object("B").unwrap();
    assert!(prerequisites_satisfied(candidate, &[planned], &rules));
    assert!(!prerequisites_satisfied(candidate, &[], &rules));
}
