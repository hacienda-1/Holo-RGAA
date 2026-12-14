# Local EAA PDF probe

`eaa_pdf_probe.py` inspects a PDF that is already on the local machine. It
requires Poppler's `pdfinfo` and `pdftotext`; it does not fetch URLs or make
network requests. The child tools have CPU, address-space, output-size and
wall-time limits, and the input is capped at 32 MiB and 1,000 pages.

```sh
python3 tools/eaa_pdf_probe.py path/to/local-document.pdf
```

For files the public-page crawler has already downloaded locally, supply a
manifest and an artifact root. The probe verifies each path stays inside that
root, checks a SHA-256 reference to the source-page capture, and treats the
source URL as provenance only; it never fetches it.

```sh
python3 tools/eaa_pdf_probe.py --manifest downloaded-pdfs-v1.json --artifact-root /var/lib/orca/audit/downloads
```

Each manifest uses `{"version":1,"artifacts":[{"source_url":"https://…","artifact_path":"terms.pdf","source_page_evidence":"sha256:<64 hex>:page.html"}]}`.

The JSON is an observation record: document and extraction hashes, page count,
Poppler's tagged metadata and structure output, a raw `/Lang` token candidate,
and whether text extraction returned content. Extracted text is held only in
an anonymous temporary file and is never included in JSON. The order hash is
not an assessment of correct reading order. The probe does not establish
accessibility or EAA status; a reviewer must inspect the retained artifact and
the observations. The `/Lang` token scan is deliberately reported as a
candidate because it does not resolve compressed PDF objects.

`eaa_service_info_probe.py` reads an already-captured local HTML snapshot and
looks for a small set of English and French phrases related to service
description, operation, delivery monitoring, accessibility, assistive
technology and support. It
also inventories `mailto:` and `tel:` links. A missing phrase is reported only
as `no_candidate_found_in_snapshot`; contact links are never treated as
accessibility information. Phrase matches require human review, and the parser
cannot determine visual visibility, accuracy or legal sufficiency.

Run the local fixture checks with:

```sh
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tools/tests -p 'test_eaa_*probe.py' -v
```
