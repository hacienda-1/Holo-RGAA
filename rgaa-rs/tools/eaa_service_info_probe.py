"""Local, heuristic evidence inventory for EAA service and support information.

Input is an already-captured HTML file. This module performs no HTTP requests
and reports phrase candidates only: a found phrase, a contact link, or the
absence of a candidate in one snapshot is never an EAA or accessibility verdict.
"""

from __future__ import annotations

import hashlib
import json
import re
import sys
from html.parser import HTMLParser
from pathlib import Path
from typing import Sequence

MAX_HTML_BYTES = 2 * 1024 * 1024

SIGNALS: dict[str, tuple[str, ...]] = {
    "service_description": (
        "description of the service",
        "service description",
        "description du service",
        "présentation du service",
    ),
    "service_operation": (
        "how the service works",
        "how to use this service",
        "fonctionnement du service",
        "comment utiliser ce service",
    ),
    "service_delivery_monitoring_information": (
        "service delivery and monitoring",
        "process and its monitoring",
        "fourniture du service et sa surveillance",
        "processus de fourniture et de surveillance",
    ),
    "accessibility_information": (
        "accessibility information",
        "accessibility of the service",
        "information sur l'accessibilité",
        "accessibilité du service",
    ),
    "assistive_technology_compatibility": (
        "assistive technology",
        "assistive technologies",
        "screen reader compatibility",
        "aides techniques",
        "technologies d'assistance",
        "lecteur d'écran",
    ),
    "support_service": (
        "customer support",
        "customer service",
        "help desk",
        "technical support",
        "service client",
        "assistance clientèle",
        "assistance technique",
    ),
    "accessible_support_information": (
        "accessible support",
        "support in accessible formats",
        "assistance en modes de communication accessibles",
        "communication accessible",
    ),
}


class _SnapshotParser(HTMLParser):
    _VOID_ELEMENTS = {
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link",
        "meta", "param", "source", "track", "wbr",
    }

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.text_parts: list[str] = []
        self.hrefs: list[str] = []
        self._elements: list[tuple[str, bool]] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        attributes = dict(attrs)
        suppress_tag = tag in {"script", "style", "template", "noscript"}
        suppress_element = (
            "hidden" in attributes
            or (attributes.get("aria-hidden") or "").lower() == "true"
            or "display:none" in (attributes.get("style") or "").replace(" ", "").lower()
            or "visibility:hidden" in (attributes.get("style") or "").replace(" ", "").lower()
        )
        suppressed = suppress_tag or suppress_element or (
            self._elements[-1][1] if self._elements else False
        )
        if tag not in self._VOID_ELEMENTS:
            self._elements.append((tag, suppressed))
        href = attributes.get("href")
        if href and not suppressed:
            self.hrefs.append(href.strip().lower())

    def handle_endtag(self, tag: str) -> None:
        for index in range(len(self._elements) - 1, -1, -1):
            if self._elements[index][0] == tag:
                del self._elements[index:]
                break

    def handle_data(self, data: str) -> None:
        if not self._elements or not self._elements[-1][1]:
            self.text_parts.append(data)


def inspect_snapshot(path: Path) -> dict[str, object]:
    """Inventory fixed phrase candidates in a local page snapshot.

    `no_candidate_found_in_snapshot` means only that this file lacked the
    configured signals; it does not assert that the service lacks the information.
    """
    try:
        if not path.is_file():
            raise ValueError("HTML input must be a regular local file")
        with path.open("rb") as source:
            raw = source.read(MAX_HTML_BYTES + 1)
    except OSError as error:
        raise ValueError("HTML snapshot cannot be read") from error
    if not raw or len(raw) > MAX_HTML_BYTES:
        raise ValueError(f"HTML snapshot must be between 1 and {MAX_HTML_BYTES} bytes")

    return inspect_snapshot_bytes(raw, path.name)


def inspect_snapshot_bytes(raw: bytes, artifact_id: str) -> dict[str, object]:
    """Inventory a bounded snapshot supplied by a local caller."""
    if not raw or len(raw) > MAX_HTML_BYTES:
        raise ValueError(f"HTML snapshot must be between 1 and {MAX_HTML_BYTES} bytes")

    parser = _SnapshotParser()
    parser.feed(raw.decode("utf-8", errors="replace"))
    text = re.sub(r"\s+", " ", " ".join(parser.text_parts)).casefold()
    artifact_hash = hashlib.sha256(raw).hexdigest()
    observations: dict[str, dict[str, object]] = {}
    for topic, phrases in SIGNALS.items():
        matches = [phrase for phrase in phrases if phrase.casefold() in text]
        observations[topic] = {
            "candidate_state": "candidate_found" if matches else "no_candidate_found_in_snapshot",
            "matched_signal_ids": [
                f"{topic}:phrase:{index + 1}"
                for index, phrase in enumerate(phrases)
                if phrase in matches
            ],
            "evidence_reference": f"sha256:{artifact_hash}:{artifact_id}",
            "requires_human_review": True,
        }

    channels = sorted(
        {"email" if href.startswith("mailto:") else "telephone" for href in parser.hrefs
         if href.startswith(("mailto:", "tel:"))}
    )
    return {
        "artifact_id": artifact_id,
        "source_snapshot_sha256": artifact_hash,
        "topics": observations,
        "contact_channel_candidates": channels,
        "contact_is_not_accessibility_evidence": True,
        "interpretation": "phrase inventory only; human review required; no legal or accessibility verdict",
        "network_access": "none; reads only the supplied local HTML snapshot",
    }


def main(argv: Sequence[str] | None = None) -> int:
    arguments = list(sys.argv[1:] if argv is None else argv)
    if arguments[:1] == ["--stdin"] and len(arguments) == 2:
        try:
            result = inspect_snapshot_bytes(
                sys.stdin.buffer.read(MAX_HTML_BYTES + 1), arguments[1]
            )
        except ValueError as error:
            print(json.dumps({"error": str(error), "verdict": None}), file=sys.stderr)
            return 2
        print(json.dumps(result, ensure_ascii=False, sort_keys=True))
        return 0
    if len(arguments) != 1:
        print(
            "usage: eaa_service_info_probe.py LOCAL_HTML_SNAPSHOT | --stdin ARTIFACT_ID",
            file=sys.stderr,
        )
        return 2
    try:
        result = inspect_snapshot(Path(arguments[0]))
    except ValueError as error:
        print(json.dumps({"error": str(error), "verdict": None}), file=sys.stderr)
        return 2
    print(json.dumps(result, ensure_ascii=False, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
