//! The single registry of audit mechanisms (spec `criteria-coverage-expansion` §5,
//! issue #261).
//!
//! One declarative table, `data/rgaa-4.1.2/mechanisms.toml`, says which mechanisms
//! decide which RGAA criteria, and how far. It replaces the former
//! `axe_mapping.json` (axe coverage) and `GapFixRules::COMPLETE_COVERAGE`.
//!
//! The registry is *data plus invariants*: [`MechanismRegistry::check`] returns every
//! violated invariant so CI can fail on any of them; nothing here touches a browser.

use crate::catalog::{AxeCoverage, AxeProvenance};
use crate::RgaaError;
use serde::Deserialize;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::OnceLock;

const MECHANISMS_TOML: &str = include_str!("../data/rgaa-4.1.2/mechanisms.toml");

/// How a mechanism reaches its verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MechanismKind {
    /// An axe-core rule, mapped as is.
    AxeNative,
    /// A static JS probe over the rendered DOM.
    JsStatic,
    /// A JS probe that interacts with the page.
    JsBehavioural,
    /// Analysis of media content.
    MediaAnalysis,
    /// A verdict computed across pages.
    Site,
}

/// The browser engine a mechanism needs. Chrome is only admitted with proof that a
/// fixture fails under Obscura and passes under Chrome (spec §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Obscura,
    Chrome,
}

/// A verdict a mechanism may emit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    Fail,
    Review,
}

/// One registry entry.
#[derive(Debug, Clone, Deserialize)]
pub struct Mechanism {
    pub id: String,
    /// Criterion id, e.g. `"11.6"`.
    pub criterion: String,
    pub kind: MechanismKind,
    pub engine: Engine,
    pub coverage: AxeCoverage,
    /// RGAA tests covered, e.g. `["11.6.1"]` (or local key `"1"`). An explicit
    /// list restricts test routes. When empty, only `complete` coverage declares
    /// all tests of the criterion covered; partial coverage declares no test route.
    #[serde(default)]
    pub tests: Vec<String>,
    pub outcomes: Vec<Outcome>,
    /// Plafond de verdict (#279). `Some(Review)` : une violation de ce mécanisme ne
    /// produit jamais `fail`, seulement `review` (indice « suspect », spec §7.1).
    /// Absent : comportement inchangé.
    #[serde(default)]
    pub outcome_cap: Option<Outcome>,
    /// Fixture names (file stems in `rgaa-test-corpus/criteria/`).
    #[serde(default)]
    pub fixtures: Vec<String>,
    /// Inherited entry, exempt from the fixture requirement.
    pub legacy: bool,
    /// Axe rule ids, for `axe-native` mechanisms.
    #[serde(default)]
    pub axe_rules: Vec<String>,
    #[serde(default)]
    pub provenance: Option<AxeProvenance>,
    /// Preuve exigée de tout mécanisme `engine = "chrome"` (#502) : sans elle, le
    /// registre le refuse. Chrome n'est jamais un repli global « par précaution ».
    #[serde(default)]
    pub chrome_proof: Option<ChromeProof>,
}

/// Pourquoi un mécanisme a besoin de Chrome : une fixture non conforme qui échoue
/// (ou reste indécidable) sous Obscura et se classe correctement sous Chrome.
#[derive(Debug, Clone, Deserialize)]
pub struct ChromeProof {
    /// Nom de la fixture de divergence (fichier de `rgaa-test-corpus/criteria/`),
    /// aussi listée dans `fixtures`.
    pub fixture: String,
    /// Le test qui exécute la fixture sous les deux moteurs.
    pub divergence_test: String,
    pub justification: String,
}

/// Statut d'un écart Obscura connu (#371, #502).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapStatus {
    /// Corrigé dans le binaire Obscura épinglé.
    FixedUpstream,
    /// Contourné côté Holo, avec un test qui le prouve.
    Mitigated,
    /// Ni corrigé ni contourné : les critères touchés restent `NeedsReview`.
    NeedsReview,
}

/// Un écart de conformité d'Obscura et son statut explicite.
#[derive(Debug, Clone, Deserialize)]
pub struct ObscuraGap {
    pub id: String,
    pub issue: u32,
    pub capability: String,
    pub status: GapStatus,
    pub criteria: Vec<String>,
    /// Test(s) qui prouvent le statut.
    pub evidence: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RegistryFile {
    mechanism: Vec<Mechanism>,
    #[serde(default)]
    obscura_gap: Vec<ObscuraGap>,
}

/// The parsed registry, in file order (deterministic).
#[derive(Debug, Clone)]
pub struct MechanismRegistry {
    mechanisms: Vec<Mechanism>,
    gaps: Vec<ObscuraGap>,
}

impl MechanismRegistry {
    /// Parse a registry from TOML text.
    #[must_use = "le registre parsé doit être utilisé"]
    pub fn from_toml_str(text: &str) -> Result<Self, RgaaError> {
        let file: RegistryFile = toml::from_str(text)
            .map_err(|e| RgaaError::MissingField(format!("mechanism registry: {e}")))?;
        Ok(Self {
            mechanisms: file.mechanism,
            gaps: file.obscura_gap,
        })
    }

    /// The registry shipped with the crate, parsed once per process.
    ///
    /// The data is embedded at compile time and `builtin_registry_parses` guards it in
    /// CI, so a parse failure is a build defect, not a runtime condition (same
    /// contract as the catalog's embedded JSON).
    pub fn builtin() -> &'static Self {
        static REGISTRY: OnceLock<MechanismRegistry> = OnceLock::new();
        REGISTRY.get_or_init(|| {
            Self::from_toml_str(MECHANISMS_TOML).expect("mechanisms.toml must parse")
        })
    }

    pub fn mechanisms(&self) -> &[Mechanism] {
        &self.mechanisms
    }

    /// Les écarts Obscura connus et leur statut (#371).
    pub fn obscura_gaps(&self) -> &[ObscuraGap] {
        &self.gaps
    }

    /// La raison structurée `moteur absent` si un mécanisme du critère exige Chrome.
    /// L'audit ne tourne que sous Obscura : un tel critère reste `NeedsReview`,
    /// jamais `Pass` (#502).
    pub fn missing_engine_reason(&self, criterion: &str) -> Option<String> {
        self.mechanisms
            .iter()
            .find(|m| m.criterion == criterion && m.engine == Engine::Chrome)
            .map(|m| format!("moteur absent: chrome requis par {}", m.id))
    }

    /// The axe-native mechanism of a criterion, if it has one.
    pub fn axe_for(&self, criterion: &str) -> Option<&Mechanism> {
        self.mechanisms
            .iter()
            .find(|m| m.kind == MechanismKind::AxeNative && m.criterion == criterion)
    }

    /// The probe (non-axe) mechanism of a criterion, if it has one.
    pub fn probe_for(&self, criterion: &str) -> Option<&Mechanism> {
        self.mechanisms
            .iter()
            .find(|m| m.kind != MechanismKind::AxeNative && m.criterion == criterion)
    }

    /// Whether a `pass` from the probe of this criterion may stand as a criterion-level
    /// `Pass`. Unknown criteria are partial: fail closed.
    pub fn probe_is_complete(&self, criterion: &str) -> bool {
        self.probe_for(criterion).is_some_and(|m| {
            m.coverage == AxeCoverage::Complete && m.outcomes.contains(&Outcome::Pass)
        })
    }

    /// Every violated invariant, as human-readable lines; empty when the registry is
    /// sound.
    ///
    /// * ids are unique;
    /// * `pass` in `outcomes` implies `coverage = complete`;
    /// * `legacy = false` implies fixtures present on disk under `fixtures_dir`: a
    ///   `-pass` and a `-fail` one, or such a pair per test when `complete`;
    /// * every cited axe rule is in `known_axe_rules`;
    /// * an `axe-native` mechanism cites at least one rule;
    /// * a mechanism capped at `review` declares neither `fail` nor `pass`.
    /// * every catalog test has exactly one valid route in the embedded test plan.
    pub fn check(&self, fixtures_dir: &Path, known_axe_rules: &HashSet<String>) -> Vec<String> {
        let mut problems = self.check_mechanisms(fixtures_dir, known_axe_rules);
        problems.extend(crate::test_plan::TestRoutePlan::builtin().check(self));
        problems
    }

    fn check_mechanisms(
        &self,
        fixtures_dir: &Path,
        known_axe_rules: &HashSet<String>,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        let mut seen = BTreeSet::new();
        for m in &self.mechanisms {
            if !seen.insert(m.id.as_str()) {
                problems.push(format!("{}: duplicate mechanism id", m.id));
            }
            if m.outcomes.contains(&Outcome::Pass) && m.coverage != AxeCoverage::Complete {
                problems.push(format!(
                    "{}: outcomes contain \"pass\" but coverage is not \"complete\"",
                    m.id
                ));
            }
            if let Some(cap) = m.outcome_cap {
                match cap {
                    Outcome::Review => {
                        if m.outcomes.contains(&Outcome::Fail)
                            || m.outcomes.contains(&Outcome::Pass)
                        {
                            problems.push(format!(
                                "{}: outcome_cap \"review\" but outcomes declare fail or pass — capped at review, mechanism cannot produce Fail/Pass",
                                m.id
                            ));
                        } else if !m.outcomes.contains(&Outcome::Review) {
                            problems.push(format!(
                                "{}: outcome_cap \"review\" is not declared in outcomes {:?}",
                                m.id, m.outcomes
                            ));
                        }
                    }
                    Outcome::Pass => {
                        problems.push(format!(
                            "{}: outcome_cap \"pass\" is not supported — AxeMapper cannot yet enforce that ceiling safely",
                            m.id
                        ));
                    }
                    Outcome::Fail => {}
                }
            }
            if m.kind == MechanismKind::AxeNative && m.axe_rules.is_empty() {
                problems.push(format!("{}: axe-native mechanism cites no axe rule", m.id));
            }
            for rule in &m.axe_rules {
                if !known_axe_rules.contains(rule) {
                    problems.push(format!("{}: unknown axe rule \"{rule}\"", m.id));
                }
            }
            problems.extend(Self::check_declared_tests(m));
            problems.extend(Self::check_engine(m, fixtures_dir));
            if !m.legacy {
                problems.extend(Self::check_fixtures(m, fixtures_dir));
            }
        }
        for gap in &self.gaps {
            if !seen.insert(gap.id.as_str()) {
                problems.push(format!("{}: duplicate id", gap.id));
            }
            if gap.evidence.iter().all(|e| e.trim().is_empty()) {
                problems.push(format!("{}: obscura gap declares no evidence", gap.id));
            }
            if gap.criteria.is_empty() {
                problems.push(format!("{}: obscura gap names no criterion", gap.id));
            }
        }
        problems
    }

    /// `engine = "chrome"` exige une preuve déclarée et testée ; une preuve sur un
    /// mécanisme Obscura est une erreur de déclaration (#502).
    fn check_engine(m: &Mechanism, dir: &Path) -> Vec<String> {
        let Some(proof) = &m.chrome_proof else {
            return if m.engine == Engine::Chrome {
                vec![format!(
                    "{}: engine \"chrome\" without chrome_proof (fixture, divergence_test, justification)",
                    m.id
                )]
            } else {
                Vec::new()
            };
        };
        if m.engine != Engine::Chrome {
            return vec![format!(
                "{}: chrome_proof on a mechanism whose engine is not \"chrome\"",
                m.id
            )];
        }
        let mut problems = Vec::new();
        if proof.justification.trim().is_empty() {
            problems.push(format!("{}: chrome_proof has an empty justification", m.id));
        }
        if proof.divergence_test.trim().is_empty() {
            problems.push(format!("{}: chrome_proof names no divergence_test", m.id));
        }
        if !m.fixtures.contains(&proof.fixture) {
            problems.push(format!(
                "{}: chrome_proof fixture {} is not listed in fixtures",
                m.id, proof.fixture
            ));
        }
        if !dir.join(format!("{}.html", proof.fixture)).is_file() {
            problems.push(format!(
                "{}: chrome_proof fixture file missing: {}.html",
                m.id, proof.fixture
            ));
        }
        problems
    }

    /// Un test déclaré doit exister, pour **ce** critère, au catalogue. Deux graphies sont
    /// admises, comme dans `tests` : le test complet (`11.6.1`) et la clé locale (`1`).
    /// Sans ce contrôle, une route de test pourrait pointer vers un test qui n'existe pas,
    /// ou vers celui d'un autre critère, sans que rien ne le signale (prérequis bloquant 6).
    fn check_declared_tests(m: &Mechanism) -> Vec<String> {
        if m.tests.is_empty() {
            return Vec::new();
        }
        let Some(catalog_tests) = crate::catalog::RgaaCatalog::tests(&m.criterion) else {
            return vec![format!(
                "{}: criterion {} is not in the catalog, so its tests cannot be declared",
                m.id, m.criterion
            )];
        };
        let prefix = format!("{}.", m.criterion);
        m.tests
            .iter()
            .filter_map(|test| {
                let key = test.strip_prefix(&prefix).unwrap_or(test);
                (!catalog_tests.contains_key(key)).then(|| {
                    format!(
                        "{}: test {test} is not in the catalog for criterion {} (known: {})",
                        m.id,
                        m.criterion,
                        {
                            let mut keys: Vec<_> =
                                catalog_tests.keys().map(String::as_str).collect();
                            keys.sort_unstable();
                            keys.join(", ")
                        }
                    )
                })
            })
            .collect()
    }

    fn check_fixtures(m: &Mechanism, dir: &Path) -> Vec<String> {
        let mut problems = Vec::new();
        for name in &m.fixtures {
            if !dir.join(format!("{name}.html")).is_file() {
                problems.push(format!("{}: fixture file missing: {name}.html", m.id));
            }
        }
        let has = |prefix: &str, suffix: &str| {
            m.fixtures
                .iter()
                .any(|f| f.starts_with(prefix) && f.ends_with(suffix))
        };
        if m.coverage == AxeCoverage::Complete && !m.tests.is_empty() {
            // One pair per RGAA test; the test is carried by the slug (`11.6-t1-...`).
            for test in &m.tests {
                let n = test.rsplit('.').next().unwrap_or(test);
                let prefix = format!("{}-t{n}-", m.criterion);
                if !has(&prefix, "-pass") || !has(&prefix, "-fail") {
                    problems.push(format!(
                        "{}: complete mechanism needs a -pass and a -fail fixture for test {test} \
                         (named {prefix}<slug>-pass|fail)",
                        m.id
                    ));
                }
            }
        } else {
            let prefix = format!("{}-", m.criterion);
            if !has(&prefix, "-pass") || !has(&prefix, "-fail") {
                problems.push(format!(
                    "{}: non-legacy mechanism needs a -pass and a -fail fixture (named {prefix}<slug>-pass|fail)",
                    m.id
                ));
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn known(rules: &[&str]) -> HashSet<String> {
        rules.iter().map(|s| (*s).to_string()).collect()
    }

    fn entry(extra: &str) -> String {
        format!(
            "[[mechanism]]\nid=\"probe-11-6-x\"\ncriterion=\"11.6\"\nkind=\"js-static\"\n\
             engine=\"obscura\"\n{extra}\n"
        )
    }

    fn check(toml: &str, dir: &Path) -> Vec<String> {
        MechanismRegistry::from_toml_str(toml)
            .expect("test registry parses")
            .check_mechanisms(dir, &known(&["image-alt"]))
    }

    fn tmp_dir(tag: &str, files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rgaa-registry-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        for f in files {
            std::fs::write(dir.join(format!("{f}.html")), "<html></html>").expect("fixture");
        }
        dir
    }

    /// Prérequis bloquant 6 de `human-criteria-automation.md` : le registre doit raisonner
    /// par test. Avant de remplir `tests`, on interdit d'y écrire un test que le catalogue
    /// ne connaît pas — sinon une route de test pointerait dans le vide sans que rien ne le
    /// signale.
    #[test]
    fn a_test_the_catalog_does_not_know_is_a_problem() {
        let toml = entry(
            "coverage=\"complete\"\ntests=[\"11.6.9\"]\noutcomes=[\"fail\",\"pass\"]\nlegacy=true",
        );
        let problems = check(&toml, &tmp_dir("unknown-test", &[]));
        assert!(
            problems
                .iter()
                .any(|p| p.contains("probe-11-6-x") && p.contains("11.6.9")),
            "un test absent du catalogue doit être signalé, obtenu {problems:?}"
        );
    }

    #[test]
    fn the_two_spellings_of_a_known_test_are_accepted() {
        for spelling in ["11.6.1", "1"] {
            let toml = entry(&format!(
                "coverage=\"complete\"\ntests=[\"{spelling}\"]\noutcomes=[\"fail\",\"pass\"]\nlegacy=true"
            ));
            let problems = check(&toml, &tmp_dir("known-test", &[]));
            assert!(
                !problems.iter().any(|p| p.contains("not in the catalog")),
                "{spelling} est un test connu de 11.6, obtenu {problems:?}"
            );
        }
    }

    /// Un test qui appartient à un autre critère n'est pas valide ici : `1.1.1` existe au
    /// catalogue, mais pas pour un mécanisme déclaré sur 11.6.
    #[test]
    fn a_test_of_another_criterion_is_a_problem() {
        let toml = entry(
            "coverage=\"complete\"\ntests=[\"1.1.1\"]\noutcomes=[\"fail\",\"pass\"]\nlegacy=true",
        );
        let problems = check(&toml, &tmp_dir("other-criterion", &[]));
        assert!(
            problems.iter().any(|p| p.contains("1.1.1")),
            "un test d'un autre critère doit être signalé, obtenu {problems:?}"
        );
    }

    fn chrome_entry(proof: &str) -> String {
        format!(
            "[[mechanism]]\nid=\"probe-11-6-c\"\ncriterion=\"11.6\"\nkind=\"js-static\"\n\
             engine=\"chrome\"\ncoverage=\"partial\"\noutcomes=[\"fail\"]\nlegacy=true\n\
             fixtures=[\"11.6-c-fail\"]\n{proof}\n"
        )
    }

    #[test]
    fn chrome_without_proof_is_refused() {
        let problems = check(&chrome_entry(""), &tmp_dir("chrome-none", &["11.6-c-fail"]));
        assert!(
            problems.iter().any(|p| p.contains("without chrome_proof")),
            "{problems:?}"
        );
    }

    #[test]
    fn chrome_proof_must_be_declared_and_tested() {
        let proof = "[mechanism.chrome_proof]\nfixture=\"11.6-c-fail\"\n\
                     divergence_test=\"\"\njustification=\" \"";
        let problems = check(&chrome_entry(proof), &tmp_dir("chrome-empty", &[]));
        for needle in ["empty justification", "no divergence_test", "file missing"] {
            assert!(
                problems.iter().any(|p| p.contains(needle)),
                "{needle}: {problems:?}"
            );
        }
        let ok = "[mechanism.chrome_proof]\nfixture=\"11.6-c-fail\"\n\
                  divergence_test=\"engine_divergence\"\njustification=\"CSSOM\"";
        let dir = tmp_dir("chrome-ok", &["11.6-c-fail"]);
        assert!(check(&chrome_entry(ok), &dir).is_empty());
        let reg = MechanismRegistry::from_toml_str(&chrome_entry(ok)).expect("parses");
        assert_eq!(
            reg.missing_engine_reason("11.6").as_deref(),
            Some("moteur absent: chrome requis par probe-11-6-c")
        );
        assert_eq!(reg.missing_engine_reason("1.1"), None);
    }

    #[test]
    fn chrome_proof_on_obscura_mechanism_is_refused() {
        let t = entry(
            "coverage=\"partial\"\noutcomes=[\"fail\"]\nlegacy=true\n\
             [mechanism.chrome_proof]\nfixture=\"x\"\ndivergence_test=\"t\"\njustification=\"j\"",
        );
        let problems = check(&t, Path::new("."));
        assert!(
            problems.iter().any(|p| p.contains("engine is not")),
            "{problems:?}"
        );
    }

    #[test]
    fn builtin_mechanisms_stay_on_obscura() {
        // Aucun mécanisme n'a encore prouvé une divergence : tout reste sur Obscura et
        // aucun critère ne reçoit la raison `moteur absent` du registre.
        let registry = MechanismRegistry::builtin();
        assert!(registry
            .mechanisms()
            .iter()
            .all(|m| m.engine == Engine::Obscura));
    }

    #[test]
    fn builtin_registry_parses() {
        assert!(!MechanismRegistry::builtin().mechanisms().is_empty());
    }

    #[test]
    fn documented_partial_criteria_have_partial_mechanisms() {
        const PAGE: &str = include_str!("../../../../docs/sondes-partielles.md");
        let criteria: Vec<_> = PAGE
            .lines()
            .filter_map(|line| line.trim().strip_prefix('|'))
            .filter_map(|row| row.split('|').next())
            .map(str::trim)
            .filter(|id| {
                id.split_once('.').is_some_and(|(major, minor)| {
                    !major.is_empty()
                        && !minor.is_empty()
                        && major.bytes().all(|byte| byte.is_ascii_digit())
                        && minor.bytes().all(|byte| byte.is_ascii_digit())
                })
            })
            .collect();

        assert_eq!(criteria.len(), 23, "la page doit lister 23 critères RGAA");
        let registry = MechanismRegistry::builtin();
        for criterion in criteria {
            assert!(
                registry.mechanisms().iter().any(|mechanism| {
                    mechanism.criterion == criterion && mechanism.coverage == AxeCoverage::Partial
                }),
                "le critère {criterion} documenté doit avoir un mécanisme partial"
            );
        }
    }

    #[test]
    fn pass_outcome_requires_complete_coverage() {
        let t =
            entry("coverage=\"partial\"\noutcomes=[\"fail\",\"pass\"]\nlegacy=true\nfixtures=[]");
        let problems = check(&t, Path::new("."));
        assert!(
            problems.iter().any(|p| p.contains("\"pass\"")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_pass_outcome_cap_is_rejected_until_the_mapper_supports_it() {
        let t = "[[mechanism]]\nid=\"axe-1-1\"\ncriterion=\"1.1\"\nkind=\"axe-native\"\n\
                 engine=\"obscura\"\ncoverage=\"complete\"\noutcomes=[\"pass\"]\n\
                 outcome_cap=\"pass\"\nlegacy=true\naxe_rules=[\"image-alt\"]\n";
        let problems = check(t, Path::new("."));
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("outcome_cap \"pass\" is not supported")),
            "{problems:?}"
        );
    }

    #[test]
    fn non_legacy_mechanism_without_fixtures_fails() {
        let t = entry("coverage=\"partial\"\noutcomes=[\"fail\"]\nlegacy=false\nfixtures=[]");
        let problems = check(&t, Path::new("."));
        assert!(
            problems
                .iter()
                .any(|p| p.contains("needs a -pass and a -fail")),
            "{problems:?}"
        );
    }

    #[test]
    fn non_legacy_fixture_names_must_exist_on_disk() {
        let dir = tmp_dir("missing", &["11.6-x-pass"]);
        let t = entry(
            "coverage=\"partial\"\noutcomes=[\"fail\"]\nlegacy=false\n\
             fixtures=[\"11.6-x-pass\",\"11.6-x-fail\"]",
        );
        let problems = check(&t, &dir);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("11.6-x-fail.html"));
    }

    #[test]
    fn a_review_cap_forbids_fail_and_pass_outcomes() {
        let dir = tmp_dir("cap", &[]);
        let t =
            entry("coverage=\"partial\"\noutcomes=[\"fail\"]\noutcome_cap=\"review\"\nlegacy=true");
        let problems = check(&t, &dir);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("capped"));
        let ok = entry(
            "coverage=\"partial\"\noutcomes=[\"review\"]\noutcome_cap=\"review\"\nlegacy=true",
        );
        assert!(check(&ok, &dir).is_empty());
    }

    #[test]
    fn non_legacy_pair_on_disk_is_accepted() {
        let dir = tmp_dir("pair", &["11.6-x-pass", "11.6-x-fail"]);
        let t = entry(
            "coverage=\"partial\"\noutcomes=[\"fail\"]\nlegacy=false\n\
             fixtures=[\"11.6-x-pass\",\"11.6-x-fail\"]",
        );
        assert!(check(&t, &dir).is_empty());
    }

    #[test]
    fn complete_mechanism_needs_one_pair_per_test() {
        // 1.1 a cinq tests au catalogue : deux tests déclarés y sont donc valides. Le test
        // utilisait 11.6, qui n'en a qu'un — `11.6.2` n'existe pas, ce que le contrôle de
        // cohérence des tests déclarés signale désormais.
        let dir = tmp_dir("complete", &["1.1-t1-x-pass", "1.1-t1-x-fail"]);
        let t = "[[mechanism]]\nid=\"probe-1-1-x\"\ncriterion=\"1.1\"\nkind=\"js-static\"\n\
                 engine=\"obscura\"\ncoverage=\"complete\"\ntests=[\"1.1.1\",\"1.1.2\"]\n\
                 outcomes=[\"fail\",\"pass\"]\nlegacy=false\n\
                 fixtures=[\"1.1-t1-x-pass\",\"1.1-t1-x-fail\"]\n";
        let problems = check(t, &dir);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("test 1.1.2"));
    }

    #[test]
    fn unknown_axe_rule_is_reported() {
        let t = "[[mechanism]]\nid=\"axe-1-1\"\ncriterion=\"1.1\"\nkind=\"axe-native\"\n\
                 engine=\"obscura\"\ncoverage=\"partial\"\noutcomes=[\"fail\"]\nlegacy=true\n\
                 axe_rules=[\"image-alt\",\"no-such-rule\"]\n";
        let problems = check(t, Path::new("."));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("no-such-rule"));
    }

    #[test]
    fn duplicate_ids_are_reported() {
        let one = entry("coverage=\"partial\"\noutcomes=[\"fail\"]\nlegacy=true");
        let problems = check(&format!("{one}\n{one}"), Path::new("."));
        assert!(
            problems.iter().any(|p| p.contains("duplicate")),
            "{problems:?}"
        );
    }

    #[test]
    fn unknown_criterion_probe_is_not_complete() {
        assert!(!MechanismRegistry::builtin().probe_is_complete("99.99"));
    }

    /// #279: outcome_cap must be consistent with outcomes — a cap of `review`
    /// with `outcomes = ["fail"]` is a configuration error.
    #[test]
    fn outcome_cap_must_be_declared_in_outcomes() {
        let toml =
            entry("coverage=\"partial\"\noutcomes=[\"fail\"]\nlegacy=true\noutcome_cap=\"review\"");
        let problems = check(&toml, Path::new("."));
        assert!(
            problems
                .iter()
                .any(|p| p.contains("outcome_cap") && p.contains("review")),
            "outcome_cap not in outcomes must be flagged, obtenu {problems:?}"
        );
    }

    /// #279: outcome_cap = review cannot coexist with outcomes containing fail.
    #[test]
    fn outcome_cap_review_excludes_fail_outcome() {
        let toml = entry(
            "coverage=\"partial\"\noutcomes=[\"fail\",\"review\"]\nlegacy=true\noutcome_cap=\"review\"",
        );
        let problems = check(&toml, Path::new("."));
        assert!(
            problems
                .iter()
                .any(|p| p.contains("outcome_cap") && p.contains("fail")),
            "outcome_cap review with fail outcome must be flagged, obtenu {problems:?}"
        );
    }

    /// #279: axe-12-8 has outcome_cap = review.
    #[test]
    fn axe_12_8_has_outcome_cap_review() {
        let registry = MechanismRegistry::builtin();
        let m = registry
            .axe_for("12.8")
            .expect("axe-12-8 must exist in builtin registry");
        assert_eq!(
            m.outcome_cap,
            Some(Outcome::Review),
            "axe-12-8 must cap verdict at review"
        );
        assert!(m.outcomes.contains(&Outcome::Review));
        assert!(!m.outcomes.contains(&Outcome::Fail));
    }
}
