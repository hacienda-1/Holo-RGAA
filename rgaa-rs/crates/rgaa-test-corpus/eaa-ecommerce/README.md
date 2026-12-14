# Fictional e-commerce sample

`observations-v1.json` records deterministic technical observations for the
fictional **Atelier Boréal** shop. IDs refer to the EAA profile requirement
catalogue; they are traceability labels, not legal interpretations or
conformity results. The sample is static and local. Tests read these files
directly and do not launch a browser, cassette client, or network request.

The manifest references every profile requirement at least once. Inventory and
seller-information samples are explicitly marked for human review; they are
not automated findings or conformity evidence.

The observations describe deliberately seeded defects and evidence inventory
states. They do not represent a real operator, product, transaction, or legal
assessment.

For the isolated service-information phrase detector, run
`python3 tools/eaa_corpus_metrics.py` from `rgaa-rs/`. It emits stable JSON
with fixture annotations, observed candidates, source hashes, recall and false
positive counts. This metric is limited to the two synthetic HTML snapshots; it
does not estimate e-commerce profile recall.
