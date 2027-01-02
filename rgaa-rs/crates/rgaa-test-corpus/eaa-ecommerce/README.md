# Fictional e-commerce sample

`observations-v1.json` records deterministic technical observations for the
fictional **Atelier Boréal** shop. IDs refer to the EAA profile requirement
catalogue; they are traceability labels, not legal interpretations or
conformity results. The sample is static and local. The report tests read the manifest directly.

The orchestrator replays `product-v1.cassette.json` twice without a browser or
network. Each pair contains a guided action and its synthetic observation.
The tree references, axe result (`image-alt`) and one-pixel PNG exercise local
evidence storage. They are synthetic inputs, independent of the expected
outcomes in the manifest. The separate Chromium test checks the actual page.
The replay compares serialized dossiers and checks that HTML and ZIP exports
remain blocked for the draft profile. It does not measure profile recall.

The manifest references every profile requirement at least once. Inventory and
seller-information samples are explicitly marked for human review; they are
not automated findings or conformity evidence.
`product-inventory.json` uses the dossier's versioned artifact schema and links
the declared synthetic storefront to the relevant profile requirement while
leaving applicability to be established through human review.

The local document fixtures cover tagged, untagged, scanned/image-only, invalid,
and unsupported-format inputs. PDF probing records observations and hashed
evidence only; invalid or unsupported inputs remain for human review.

The observations describe deliberately seeded defects and evidence inventory
states. They do not represent a real operator, product, transaction, or legal
assessment.

For the isolated service-information phrase detector, run
`python3 tools/eaa_corpus_metrics.py` from `rgaa-rs/`. It emits stable JSON
with fixture annotations, observed candidates, source hashes, recall and false
positive counts. This metric is limited to the two synthetic HTML snapshots; it
does not estimate e-commerce profile recall.
