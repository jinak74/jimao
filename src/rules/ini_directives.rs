use super::{IniFile, IniSection};
use std::collections::{HashMap, HashSet};

const ARES: &str = "#include";
const PHOBOS: &str = "$Include";
const INHERITS: &str = "$Inherits";

const ARES_INCLUDE_NAME_CAPACITY: usize = 0x80;

const MAX_INCLUDE_REFERENCES: usize = 1024;

const MAX_INHERITED_TEXT_RATIO: usize = 64;
const MIN_INHERITED_TEXT_BYTES: usize = 1024 * 1024;
const MAX_INHERITED_TEXT_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IncludeDialect {
    Ares,
    Phobos,
}

impl IncludeDialect {
    fn section(self) -> &'static str {
        match self {
            Self::Ares => ARES,
            Self::Phobos => PHOBOS,
        }
    }

    fn reference(self) -> Reference {
        match self {
            Self::Ares => Reference::AresInclude,
            Self::Phobos => Reference::PhobosInclude,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DirectiveOptions {

    pub max_depth: usize,
    pub strict: bool,

    pub ares: bool,

    pub phobos: bool,
}

impl Default for DirectiveOptions {
    fn default() -> Self {
        Self {
            max_depth: 64,
            strict: false,
            ares: true,
            phobos: true,
        }
    }
}

impl DirectiveOptions {

    pub fn production() -> Self {
        Self {
            ares: crate::rules::ares_switch::ares_way(),
            phobos: crate::rules::PHOBOS_ENABLED,
            ..Self::default()
        }
    }

    pub(crate) fn expands_includes(self, ini: &IniFile) -> bool {
        select_include_dialect(ini, self).is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticKind {
    InvalidDepth,
    IncludeCycle,
    IncludeDepthLimit,
    IncludeWorkLimit,
    IncludeMissing,
    IncludeLoadFailed,
    InheritanceCycle,
    InheritanceDepthLimit,
    InheritanceParentMissing,

    InheritanceWorkLimit,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DirectiveDiagnostic {
    pub kind: DiagnosticKind,
    pub source_name: String,
    pub reference_chain: Vec<String>,
    pub message: String,
}

impl std::fmt::Display for DirectiveDiagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:?} in {}: {} (chain: {})",
            self.kind,
            self.source_name,
            self.message,
            self.reference_chain.join(" -> ")
        )
    }
}

impl std::error::Error for DirectiveDiagnostic {}

pub struct ExpandedIni {
    pub ini: IniFile,
    pub diagnostics: Vec<DirectiveDiagnostic>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reference {
    AresInclude,
    PhobosInclude,
    Inheritance,
}

impl Reference {
    fn identity(self, name: &str) -> String {
        match self {
            Self::AresInclude | Self::PhobosInclude => include_identity(name),
            Self::Inheritance => name.to_owned(),
        }
    }

    fn cycle_kind(self) -> DiagnosticKind {
        match self {
            Self::AresInclude | Self::PhobosInclude => DiagnosticKind::IncludeCycle,
            Self::Inheritance => DiagnosticKind::InheritanceCycle,
        }
    }

    fn depth_kind(self) -> DiagnosticKind {
        match self {
            Self::AresInclude | Self::PhobosInclude => DiagnosticKind::IncludeDepthLimit,
            Self::Inheritance => DiagnosticKind::InheritanceDepthLimit,
        }
    }
}

struct Traversal<'a> {
    source: &'a str,
    options: DirectiveOptions,
    path: Vec<String>,
    identities: Vec<String>,

    included: HashSet<String>,
    diagnostics: Vec<DirectiveDiagnostic>,
    include_references: usize,

    inherited_text_bytes: usize,

    text_budget: usize,
}

impl Traversal<'_> {
    fn report(
        &mut self,
        kind: DiagnosticKind,
        target: Option<&str>,
        message: String,
    ) -> Result<(), DirectiveDiagnostic> {
        let mut chain = self.path.clone();
        chain.extend(target.map(str::to_owned));
        let diagnostic = DirectiveDiagnostic {
            kind,
            source_name: self.source.to_owned(),
            reference_chain: chain,
            message,
        };
        if self.options.strict {
            return Err(diagnostic);
        }
        self.diagnostics.push(diagnostic);
        Ok(())
    }

    fn missing_is_fatal(&self, reference: Reference) -> bool {
        reference == Reference::PhobosInclude
    }

    fn enter(&mut self, name: &str, reference: Reference) -> Result<bool, DirectiveDiagnostic> {
        let identity = reference.identity(name);

        if reference == Reference::Inheritance && self.identities.contains(&identity) {
            self.report(
                reference.cycle_kind(),
                Some(name),
                "Circular reference skipped".into(),
            )?;
            return Ok(false);
        }
        if self.path.len() > self.options.max_depth {
            self.report(
                reference.depth_kind(),
                Some(name),
                format!(
                    "Maximum active reference depth {} exceeded",
                    self.options.max_depth
                ),
            )?;
            return Ok(false);
        }
        self.path.push(name.to_owned());
        self.identities.push(identity);
        Ok(true)
    }

    fn exit(&mut self) {
        self.path.pop();
        self.identities.pop();
    }

    fn reserve_inherited_text(&mut self, bytes: usize) -> Result<(), DirectiveDiagnostic> {
        let retained = self.inherited_text_bytes.saturating_add(bytes);
        let budget = self.text_budget;
        if retained > budget {
            return Err(DirectiveDiagnostic {
                kind: DiagnosticKind::InheritanceWorkLimit,
                source_name: self.source.to_owned(),
                reference_chain: self.path.clone(),
                message: format!(
                    "Maximum expanded inheritance text {budget} bytes exceeded: {retained} bytes"
                ),
            });
        }
        self.inherited_text_bytes = retained;
        Ok(())
    }
}

pub(crate) fn include_identity(name: &str) -> String {
    let name = name.replace('\\', "/");
    let mut parts = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|part| *part != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/").to_ascii_lowercase()
}

fn inherited_text_budget(ini: &IniFile) -> usize {
    copied_text_budget(
        ini.sections
            .iter()
            .map(|section| {
                section
                    .key_order
                    .iter()
                    .map(|key| key.len() + section.entries[key].len())
                    .sum::<usize>()
            })
            .sum(),
    )
}

pub(super) fn copied_text_budget(authored: usize) -> usize {
    authored
        .saturating_mul(MAX_INHERITED_TEXT_RATIO)
        .clamp(MIN_INHERITED_TEXT_BYTES, MAX_INHERITED_TEXT_BYTES)
}

fn select_include_dialect(ini: &IniFile, options: DirectiveOptions) -> Option<IncludeDialect> {

    if options.phobos && ini.section(PHOBOS).is_some() {
        Some(IncludeDialect::Phobos)
    } else if options.ares && ini.section(ARES).is_some() {
        Some(IncludeDialect::Ares)
    } else {
        None
    }
}

pub fn process_directives(
    ini: IniFile,
    source_name: &str,
    mut load: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>,
    options: DirectiveOptions,
) -> Result<ExpandedIni, DirectiveDiagnostic> {
    if options.max_depth == 0 {
        return Err(DirectiveDiagnostic {
            kind: DiagnosticKind::InvalidDepth,
            source_name: source_name.into(),
            reference_chain: Vec::new(),
            message: "max_depth must be positive".into(),
        });
    }
    let dialect = select_include_dialect(&ini, options);
    let inheritance = ini
        .sections
        .iter()
        .any(|section| section.is_present(INHERITS));
    if dialect.is_none() && !inheritance {
        return Ok(ExpandedIni {
            ini,
            diagnostics: Vec::new(),
        });
    }
    let mut traversal = Traversal {
        source: source_name,
        options,
        path: Vec::new(),
        identities: Vec::new(),
        included: HashSet::new(),
        diagnostics: Vec::new(),
        include_references: 0,
        inherited_text_bytes: 0,

        text_budget: 0,
    };
    let mut ini = ini;
    if let Some(dialect) = dialect {

        if dialect == IncludeDialect::Ares {
            traversal.included.insert(include_identity(source_name));
        }
        traversal.enter(source_name, dialect.reference())?;
        match dialect {
            IncludeDialect::Ares => {
                ini = including_ini(ini);
                walk_ares_includes(&mut ini, &mut load, &mut traversal)?;
            }
            IncludeDialect::Phobos => {
                let listed = include_list(ini.section(PHOBOS), &mut traversal)?;
                ini = including_ini(ini);
                load_listed(listed, &mut ini, &mut load, &mut traversal)?;
            }
        }
        traversal.exit();
    }
    traversal.text_budget = inherited_text_budget(&ini);
    let mut completed = HashSet::new();

    let names: Vec<String> = ini.section_names().into_iter().map(str::to_owned).collect();
    for name in names {
        inherit(&mut ini, &name, &mut completed, &mut traversal)?;
    }
    Ok(ExpandedIni {
        ini,
        diagnostics: traversal.diagnostics,
    })
}

fn include_list(
    section: Option<&IniSection>,
    traversal: &mut Traversal<'_>,
) -> Result<Vec<String>, DirectiveDiagnostic> {
    let Some(section) = section else {
        return Ok(Vec::new());
    };
    let remaining = MAX_INCLUDE_REFERENCES - traversal.include_references;
    let includes: Vec<String> = section
        .physical_entries()
        .filter(|(_, value)| !value.is_empty())
        .map(|(_, value)| value.to_owned())
        .take(remaining + 1)
        .collect();
    if includes.len() > remaining {
        return Err(include_work_limit(traversal));
    }

    traversal.include_references += includes.len();
    Ok(includes)
}

fn include_work_limit(traversal: &Traversal<'_>) -> DirectiveDiagnostic {
    DirectiveDiagnostic {
        kind: DiagnosticKind::IncludeWorkLimit,
        source_name: traversal.source.into(),
        reference_chain: traversal.path.clone(),
        message: format!("Maximum total include references {MAX_INCLUDE_REFERENCES} exceeded"),
    }
}

fn including_ini(root: IniFile) -> IniFile {
    if crate::rules::ares_switch::ares_way() {
        root
    } else {
        let mut merged = IniFile::empty();
        merged.merge(&root);
        merged
    }
}

fn load_included(
    merged: &mut IniFile,
    bytes: &[u8],
    list: &str,
) -> Result<Option<IniSection>, crate::rules::error::RulesError> {
    if crate::rules::ares_switch::ares_way() {
        return Ok(Some(merged.merge_load(bytes, list)));
    }
    let child = IniFile::from_bytes(bytes)?;
    merged.merge(&child);
    Ok(child.section(list).cloned())
}

enum IncludeRead {

    Skipped,

    Entered(Option<IniSection>),
}

fn read_include(
    name: &str,
    merged: &mut IniFile,
    dialect: IncludeDialect,
    load: &mut impl FnMut(&str) -> Result<Option<Vec<u8>>, String>,
    traversal: &mut Traversal<'_>,
) -> Result<IncludeRead, DirectiveDiagnostic> {
    let reference = dialect.reference();

    let identity = include_identity(name);
    let repeated = match dialect {
        IncludeDialect::Phobos => !traversal.included.insert(identity.clone()),
        IncludeDialect::Ares => traversal.included.contains(&identity),
    };
    if repeated {

        if dialect == IncludeDialect::Ares && traversal.identities.contains(&identity) {
            traversal.report(
                reference.cycle_kind(),
                Some(name),
                "Circular reference skipped".into(),
            )?;
        }
        return Ok(IncludeRead::Skipped);
    }
    if !traversal.enter(name, reference)? {
        return Ok(IncludeRead::Skipped);
    }
    let own = match load(name) {
        Ok(Some(bytes)) => {
            traversal.included.insert(identity);
            match load_included(merged, &bytes, dialect.section()) {
                Ok(own) => own,
                Err(error) => {
                    traversal.report(
                        DiagnosticKind::IncludeLoadFailed,
                        None,
                        format!("Unable to load '{name}': {error}"),
                    )?;
                    None
                }
            }
        }
        Ok(None) if traversal.missing_is_fatal(reference) => {

            let reference_chain = traversal.path.clone();
            let message = format!("Included file '{name}' is missing");
            return Err(DirectiveDiagnostic {
                kind: DiagnosticKind::IncludeMissing,
                source_name: traversal.source.to_owned(),
                reference_chain,
                message,
            });
        }
        Ok(None) => {
            traversal.report(
                DiagnosticKind::IncludeMissing,
                None,
                format!("Included file '{name}' is missing"),
            )?;
            None
        }
        Err(reason) => {
            traversal.report(
                DiagnosticKind::IncludeLoadFailed,
                None,
                format!("Unable to load '{name}': {reason}"),
            )?;
            None
        }
    };
    Ok(IncludeRead::Entered(own))
}

fn load_listed(
    includes: Vec<String>,
    merged: &mut IniFile,
    load: &mut impl FnMut(&str) -> Result<Option<Vec<u8>>, String>,
    traversal: &mut Traversal<'_>,
) -> Result<(), DirectiveDiagnostic> {
    for name in includes {
        if let IncludeRead::Entered(own) =
            read_include(&name, merged, IncludeDialect::Phobos, load, traversal)?
        {
            let listed = include_list(own.as_ref(), traversal)?;
            load_listed(listed, merged, load, traversal)?;
            traversal.exit();
        }
    }
    Ok(())
}

fn walk_ares_includes(
    merged: &mut IniFile,
    load: &mut impl FnMut(&str) -> Result<Option<Vec<u8>>, String>,
    traversal: &mut Traversal<'_>,
) -> Result<(), DirectiveDiagnostic> {
    let root = (traversal.path.clone(), traversal.identities.clone());

    let mut written: HashMap<String, (u32, Vec<String>, Vec<String>)> = HashMap::new();
    let mut read: HashMap<String, u32> = HashMap::new();
    loop {
        let Some(section) = merged.section(ARES) else {
            break;
        };
        let generation = |key: &str| written.get(key).map_or(0, |(generation, ..)| *generation);
        let mut unread = section
            .physical_keys()
            .filter(|key| read.get(*key) != Some(&generation(key)));
        let Some(key) = unread.next() else {
            break;
        };
        if traversal.include_references + 1 + unread.count() > MAX_INCLUDE_REFERENCES {
            return Err(include_work_limit(traversal));
        }
        traversal.include_references += 1;
        let key = key.to_owned();
        let name = section
            .read_name(&key, ARES_INCLUDE_NAME_CAPACITY)
            .map(str::to_owned);
        read.insert(key.clone(), generation(&key));
        let Some(name) = name else {
            continue;
        };
        (traversal.path, traversal.identities) = written.get(&key).map_or_else(
            || root.clone(),
            |(_, path, identities)| (path.clone(), identities.clone()),
        );
        if let IncludeRead::Entered(own) =
            read_include(&name, merged, IncludeDialect::Ares, load, traversal)?
        {
            for listed in own.iter().flat_map(IniSection::keys) {
                let entry = written.entry(listed.to_owned()).or_default();
                entry.0 += 1;
                entry.1 = traversal.path.clone();
                entry.2 = traversal.identities.clone();
            }
            traversal.exit();
        }
    }
    (traversal.path, traversal.identities) = root;
    Ok(())
}

fn inherit(
    ini: &mut IniFile,
    name: &str,
    completed: &mut HashSet<String>,
    traversal: &mut Traversal<'_>,
) -> Result<bool, DirectiveDiagnostic> {
    if completed.contains(name) {
        return Ok(true);
    }
    if !traversal.enter(name, Reference::Inheritance)? {
        return Ok(false);
    }
    let Some(index) = ini.section_position(name) else {

        completed.insert(name.to_owned());
        traversal.exit();
        return Ok(true);
    };
    let parents = ini.sections[index]
        .read_list(INHERITS, usize::MAX)
        .unwrap_or_default()
        .into_iter()
        .map(|name| name.trim().to_owned())
        .collect::<Vec<_>>();
    let mut success = true;
    for parent in parents {

        let Some(parent_index) = ini.section_position(&parent) else {
            traversal.report(
                DiagnosticKind::InheritanceParentMissing,
                Some(&parent),
                format!("Parent section '{parent}' is missing"),
            )?;
            continue;
        };
        if !inherit(ini, &parent, completed, traversal)? {
            success = false;
            continue;
        }

        let (entries, copied) = {
            let parent = &ini.sections[parent_index];
            let child = &ini.sections[index];
            let mut entries = Vec::new();
            let mut copied = 0;
            for key in &parent.key_order {
                if matches!(key.as_str(), INHERITS | PHOBOS | ARES) || child.is_present(key) {
                    continue;
                }
                let value = &parent.entries[key];
                copied += key.len() + value.len();
                entries.push((key.clone(), value.clone()));
            }
            (entries, copied)
        };
        traversal.reserve_inherited_text(copied)?;
        let child = &mut ini.sections[index];
        for (key, value) in entries {
            child.set(&key, &value);
        }
    }
    if success {
        completed.insert(name.to_owned());
    }
    traversal.exit();
    Ok(success)
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "ini_directives_tests.rs"]
mod tests;
