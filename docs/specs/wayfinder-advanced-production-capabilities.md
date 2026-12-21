# Spec — capacités avancées production-ready

Parent : [Wayfinder Map globale #1041](https://github.com/hacienda-1/Holo-RGAA/issues/1041)

## Problem Statement

La plateforme sait déjà auditer plusieurs domaines, mais elle ne possède pas encore un contrat de production commun pour calculer une visibilité AEO/GEO, préparer des décisions EAA, écrire via des connecteurs, remédier automatiquement, servir ChatGPT, consolider plusieurs domaines et publier des déclarations. Sans ce contrat, une sortie partielle pourrait être interprétée comme une preuve, une autorisation ou une conformité qui n'existe pas.

## Solution

Ajouter sept capacités coordonnées autour d'un même modèle de provenance, d'autorisation et de réouverture : scores AEO/GEO séparés du RGAA, dossier EAA versionné avec approbation habilitée, écritures connecteurs contrôlées, remédiations limitées à une allowlist, connecteur ChatGPT testé, campagnes multi-domaines explicables et déclarations générées seulement lorsque les gates sont satisfaits.

## User Stories

1. As an audit manager, I want separate technical-readiness and observed-visibility AEO/GEO scores, so that technical preparation is not confused with observed assistant visibility.
2. As an audit manager, I want each AEO/GEO result broken down by assistant, model, language, country, region, intent and date, so that the score is reproducible and actionable.
3. As a legal reviewer, I want EAA requirements mapped to versioned sources, jurisdiction, effective date and evidence, so that every proposed conclusion can be audited.
4. As an authorised signatory, I want to approve or reject an EAA conclusion, so that automation cannot publish an unreviewed legal position.
5. As a workspace administrator, I want connector writes limited by identity, organisation, account, asset and minimal scope, so that an audit cannot mutate an unrelated system.
6. As an operator, I want dry-run, confirmation, idempotency, journal and rollback/compensation for connector writes, so that retries and failures are safe.
7. As a developer, I want deterministic findings turned into a branch or pull request with a diff and tests, so that automatic remediation is reviewable and reversible.
8. As a product user, I want ChatGPT to discover and call the supported MCP surface through an authenticated tested connector, so that support is evidenced rather than inferred from Claude packaging.
9. As a campaign manager, I want several domains consolidated while retaining URL- and domain-level results, so that an executive view does not hide the source of a finding.
10. As a compliance officer, I want a declaration generated only when coverage, evidence, approvals and errors meet the configured gates, so that the document cannot overstate the audit.
11. As an auditor, I want every output to carry scope, version, source, date, evidence hash and incompleteness status, so that reports remain traceable after a rerun.
12. As a tenant administrator, I want negative authorization tests for every sensitive action, so that cross-account access is demonstrably denied.

## Implementation Decisions

- The shared contract carries organisation, account, asset, campaign, domain, URL, reference/version, source, timestamp, evidence hash, status and incompleteness reason.
- AEO/GEO exposes `technical_readiness_score` and `observed_visibility_score`; missing observations are `non_evalue`, never `Pass`; no AEO/GEO value changes the RGAA score.
- EAA automation may map, assess applicability and propose a conclusion. Publication of an opposable conclusion requires an authorised approval/signature; changes to evidence, mapping or legal source reopen the dossier.
- Connector writes use an allowlist, minimal scopes, resolved identity/account/asset, dry-run, explicit confirmation, idempotency key, journal, expiry/revocation and rollback or compensation. Destructive, DNS, billing and mass-delete actions are excluded from the first release.
- Automatic remediation may generate a correction and apply only deterministic, reversible allowlisted fixes through a dedicated branch or pull request with diff, tests and rollback. Editorial, visual, complex JavaScript and business changes remain proposals.
- ChatGPT support targets an authenticated remote MCP HTTP contract with OAuth 2.1 or an equivalent documented mechanism, rotation/revocation, persona profiles, tenant scopes and installation/discovery/call/auth-error smoke tests.
- A multi-domain campaign retains URL and domain results, errors, exclusions, duplicates, per-domain scores and an explanatory executive score. Weights are versioned and displayed; the executive score is not a regulatory declaration.
- Declarations include identifier, version, date, hash, scope, exclusions, signatory, expiry and revocation. They are generated only after the applicable coverage, evidence, human-review and error gates pass.

## Testing Decisions

- Test observable contracts at the highest shared seam: campaign/report services and MCP/API/CLI contract tests, with negative tenant and scope tests at route and dispatch wiring.
- Add unit and property tests for score aggregation, missing-data semantics, idempotency and declaration gates.
- Add integration tests for API/MCP/CLI parity, restart/retry, rollback/compensation and evidence re-opening.
- Add connector sandbox tests and client smoke tests for ChatGPT, including installation, discovery, authorised call and authentication failure.
- Add load tests for campaign fan-out and report generation without claiming completeness when pages fail or are excluded.

## Out of Scope

- Replacing the existing audit engines or inventing evidence for an unmeasured criterion.
- Treating an executive multi-domain score as RGAA, EAA or any other regulatory declaration.
- Fully autonomous legal publication without an authorised human decision.
- Destructive connector actions, DNS changes, billing changes and mass deletion in the first release.
- Automatic application of non-deterministic editorial, visual, complex JavaScript or business remediations.

## Further Notes

The implementation work is tracked by the Wayfinder map and its child issues: [AEO/GEO](https://github.com/hacienda-1/Holo-RGAA/issues/1052), [EAA](https://github.com/hacienda-1/Holo-RGAA/issues/1053), [connector writes](https://github.com/hacienda-1/Holo-RGAA/issues/1054), [remediation](https://github.com/hacienda-1/Holo-RGAA/issues/1055), [ChatGPT](https://github.com/hacienda-1/Holo-RGAA/issues/1056), [multi-domain campaigns](https://github.com/hacienda-1/Holo-RGAA/issues/1057) and [declarations](https://github.com/hacienda-1/Holo-RGAA/issues/1058).

The production gate is common to all capabilities: unit/contract, integration, negative authorization, retry/idempotency, appropriate load, client smoke test where applicable, revocation/reopening evidence, operator documentation and rollback.
