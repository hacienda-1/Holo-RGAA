#!/usr/bin/env python3
"""Bounded, local-only PDF observations for the EAA dossier.

Requires Poppler's ``pdfinfo`` and ``pdftotext`` executables. The JSON output
contains hashes and structural observations only; extracted document text is
kept in anonymous temporary files and is never printed or transmitted.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import BinaryIO, Sequence
from urllib.parse import urlsplit

MAX_PDF_BYTES = 32 * 1024 * 1024
MAX_TOOL_OUTPUT = 2 * 1024 * 1024
MAX_PAGES = 1_000
MAX_MANIFEST_ITEMS = 100
MAX_MANIFEST_BYTES = 1024 * 1024
TIMEOUT_SECONDS = 8


class ProbeError(Exception):
    """An input or local PDF inspection error."""


def _limit_resources() -> None:
    """Apply limits in the standalone child process on POSIX systems."""
    if os.name != "posix":
        return
    import resource

    resource.setrlimit(resource.RLIMIT_CPU, (6, 6))
    resource.setrlimit(resource.RLIMIT_FSIZE, (MAX_TOOL_OUTPUT, MAX_TOOL_OUTPUT))
    # Poppler normally uses far less; this bounds parser memory on hostile PDFs.
    resource.setrlimit(resource.RLIMIT_AS, (768 * 1024 * 1024, 768 * 1024 * 1024))


def _digest_file(stream: BinaryIO, max_bytes: int = MAX_PDF_BYTES) -> str:
    digest = hashlib.sha256()
    stream.seek(0)
    total = 0
    for chunk in iter(lambda: stream.read(min(64 * 1024, max_bytes + 1 - total)), b""):
        total += len(chunk)
        if total > max_bytes:
            raise ProbeError("PDF grew beyond the input size limit during hashing")
        digest.update(chunk)
    return digest.hexdigest()


def _run_local_tool(
    executable: str, arguments: Sequence[str], output: BinaryIO
) -> bytes:
    """Run a fixed local executable with wall-time, memory, CPU, and output caps."""
    path = shutil.which(executable)
    if path is None:
        raise ProbeError(f"required local executable is unavailable: {executable}")
    with tempfile.TemporaryFile() as stderr:
        try:
            result = subprocess.run(
                [path, *arguments],
                stdin=subprocess.DEVNULL,
                stdout=output,
                stderr=stderr,
                timeout=TIMEOUT_SECONDS,
                check=False,
                close_fds=True,
                preexec_fn=_limit_resources if os.name == "posix" else None,
            )
        except subprocess.TimeoutExpired as error:
            raise ProbeError(f"{executable} exceeded its time limit") from error
        except OSError as error:
            raise ProbeError(f"could not start local {executable}") from error
        output.seek(0, os.SEEK_END)
        output_size = output.tell()
        if output_size > MAX_TOOL_OUTPUT:
            raise ProbeError(f"{executable} output exceeded its size limit")
        if result.returncode != 0:
            stderr.seek(0)
            # Do not expose file contents or arbitrary parser diagnostics.
            raise ProbeError(f"{executable} could not inspect this PDF")
        output.seek(0)
        return output.read(MAX_TOOL_OUTPUT + 1)


def _pdf_declared_language(pdf_path: Path) -> tuple[bool, str | None]:
    """Read only the simple document-level /Lang string, without decoding streams."""
    with pdf_path.open("rb") as source:
        data = source.read(MAX_PDF_BYTES + 1)
    if len(data) > MAX_PDF_BYTES:
        raise ProbeError("PDF grew beyond the input size limit during inspection")
    match = re.search(rb"/Lang\s*(?:\(((?:\\.|[^\\)])*)\)|<([0-9A-Fa-f\s]+)>)", data)
    if match is None:
        return (True, None) if re.search(rb"/Lang\b", data) else (False, None)
    if match.group(1) is not None:
        source = match.group(1)
        raw = bytearray()
        index = 0
        escapes = {ord("n"): 10, ord("r"): 13, ord("t"): 9, ord("b"): 8, ord("f"): 12}
        while index < len(source):
            if source[index] != ord("\\") or index + 1 == len(source):
                raw.append(source[index])
                index += 1
                continue
            index += 1
            byte = source[index]
            if byte in (10, 13):
                index += byte == 13 and index + 1 < len(source) and source[index + 1] == 10
            elif ord("0") <= byte <= ord("7"):
                end = index + 1
                while end < min(index + 3, len(source)) and ord("0") <= source[end] <= ord("7"):
                    end += 1
                raw.append(int(source[index:end], 8) & 0xFF)
                index = end
            else:
                raw.append(escapes.get(byte, byte))
                index += 1
        return True, raw.decode("latin-1", errors="replace") or None
    hex_value = re.sub(rb"\s+", b"", match.group(2))
    if len(hex_value) % 2:
        hex_value += b"0"
    try:
        encoded = bytes.fromhex(hex_value.decode("ascii"))
    except ValueError:
        return True, None
    if encoded.startswith(b"\xfe\xff"):
        return True, encoded[2:].decode("utf-16-be", errors="replace") or None
    if encoded.startswith(b"\xff\xfe"):
        return True, encoded[2:].decode("utf-16-le", errors="replace") or None
    return True, encoded.decode("latin-1", errors="replace") or None


def inspect_pdf(
    pdf_path: Path, *, pdfinfo: str = "pdfinfo", pdftotext: str = "pdftotext"
) -> dict[str, object]:
    """Inspect a local PDF and return evidence hashes plus non-verdict observations."""
    try:
        metadata = pdf_path.stat()
    except OSError as error:
        raise ProbeError("PDF path cannot be read") from error
    if not pdf_path.is_file():
        raise ProbeError("PDF input must be a regular local file")
    if metadata.st_size <= 0 or metadata.st_size > MAX_PDF_BYTES:
        raise ProbeError(f"PDF size must be between 1 and {MAX_PDF_BYTES} bytes")

    with pdf_path.open("rb") as source:
        document_sha256 = _digest_file(source, MAX_PDF_BYTES)
    original_identity = (metadata.st_dev, metadata.st_ino, metadata.st_size, metadata.st_mtime_ns)

    with tempfile.TemporaryFile() as info_output:
        info = _run_local_tool(pdfinfo, [str(pdf_path)], info_output)
    info_text = info.decode("utf-8", errors="replace")
    pages_match = re.search(r"^Pages:\s*(\d+)\s*$", info_text, re.MULTILINE)
    if pages_match is None:
        raise ProbeError("PDF page count is unavailable")
    page_count = int(pages_match.group(1))
    if not 1 <= page_count <= MAX_PAGES:
        raise ProbeError(f"PDF page count exceeds the limit of {MAX_PAGES}")

    tagged_match = re.search(r"^Tagged:\s*(yes|no)\s*$", info_text, re.MULTILINE | re.IGNORECASE)
    tagged = tagged_match.group(1).lower() == "yes" if tagged_match else None
    with tempfile.TemporaryFile() as text_output:
        _run_local_tool(pdftotext, ["-layout", str(pdf_path), "-"], text_output)
        extracted_text_sha256 = _digest_file(text_output)
        text_output.seek(0)
        extracted_text_available = bool(text_output.read(MAX_TOOL_OUTPUT).strip(b"\x00\x0c \t\r\n"))

    language_token_observed, language_value = _pdf_declared_language(pdf_path)
    with tempfile.TemporaryFile() as structure_output:
        structure = _run_local_tool(
            pdfinfo, ["-struct-text", str(pdf_path)], structure_output
        )
    structure_text = structure.decode("utf-8", errors="replace")
    structure_lines = [
        line.strip()
        for line in structure_text.splitlines()
        if re.match(r"^\s{1,}([A-Z][A-Za-z0-9]*|\".*\")", line)
    ]
    figure_lines = [line for line in structure_lines if re.search(r"\bFigure\b", line, re.I)]
    figure_alt_count = sum(bool(re.search(r"\balt\s*:", line, re.I)) for line in figure_lines)
    structure_bytes = structure
    try:
        final_metadata = pdf_path.stat()
        with pdf_path.open("rb") as source:
            final_digest = _digest_file(source, MAX_PDF_BYTES)
    except OSError as error:
        raise ProbeError("PDF changed or disappeared during local inspection") from error
    final_identity = (
        final_metadata.st_dev,
        final_metadata.st_ino,
        final_metadata.st_size,
        final_metadata.st_mtime_ns,
    )
    if final_identity != original_identity or final_digest != document_sha256:
        raise ProbeError("PDF changed during local inspection; evidence was discarded")
    return {
        "artifact_id": pdf_path.name,
        "document_sha256": document_sha256,
        "page_count": page_count,
        "tagged_metadata": tagged,
        "logical_structure_reported": tagged is True and bool(structure_lines),
        "structure_evidence_sha256": hashlib.sha256(structure_bytes).hexdigest(),
        "language_declaration_token_observed": language_token_observed,
        "language_value_candidate": language_value,
        "extractable_text_observed": extracted_text_available,
        "extracted_text_sha256": extracted_text_sha256,
        "figure_count_in_structure": len(figure_lines),
        "figure_alt_attribute_count_in_structure": figure_alt_count,
        "figure_structure_evidence_sha256": hashlib.sha256(
            "\n".join(figure_lines).encode("utf-8")
        ).hexdigest(),
        "reading_order_evidence": "SHA-256 of Poppler -layout extraction; order is observed, not assessed",
        "interpretation": "observations only; human review required; no accessibility or EAA verdict",
        "network_access": "none; input is read from a local file and only local Poppler processes run",
    }


def inspect_manifest(
    manifest_path: Path,
    artifact_root: Path,
    *,
    pdfinfo: str = "pdfinfo",
    pdftotext: str = "pdftotext",
) -> dict[str, object]:
    """Inspect already-downloaded PDFs listed in a local crawler manifest.

    This function resolves paths below `artifact_root`; it never fetches the
    `source_url` values. Each row must include a SHA-256 reference for the
    captured source page that linked the document.
    """
    try:
        with manifest_path.open("rb") as manifest_file:
            manifest_bytes = manifest_file.read(MAX_MANIFEST_BYTES + 1)
        root = artifact_root.resolve(strict=True)
    except OSError as error:
        raise ProbeError("local PDF manifest or artifact root cannot be read") from error
    if len(manifest_bytes) > MAX_MANIFEST_BYTES:
        raise ProbeError("PDF manifest exceeds its size limit")
    if not root.is_dir():
        raise ProbeError("PDF artifact root must be a local directory")
    try:
        manifest = json.loads(manifest_bytes)
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise ProbeError("PDF manifest is not valid JSON") from error
    if not isinstance(manifest, dict) or manifest.get("version") != 1:
        raise ProbeError("PDF manifest version must be 1")
    artifacts = manifest.get("artifacts")
    if not isinstance(artifacts, list) or not artifacts or len(artifacts) > MAX_MANIFEST_ITEMS:
        raise ProbeError(f"PDF manifest must contain 1 to {MAX_MANIFEST_ITEMS} artifacts")

    seen_paths: set[Path] = set()
    observations = []
    for entry in artifacts:
        if not isinstance(entry, dict):
            raise ProbeError("PDF manifest entries must be objects")
        source_url = entry.get("source_url")
        artifact_path = entry.get("artifact_path")
        source_page_ref = entry.get("source_page_evidence")
        if not all(isinstance(value, str) and value.strip() for value in (source_url, artifact_path, source_page_ref)):
            raise ProbeError("PDF manifest entry is missing its URL, local path, or source-page evidence")
        try:
            parsed_url = urlsplit(source_url)
        except ValueError as error:
            raise ProbeError("PDF source URL is malformed") from error
        if parsed_url.scheme not in {"http", "https"} or not parsed_url.hostname or parsed_url.username or parsed_url.password:
            raise ProbeError("PDF source URL must be HTTP(S) without embedded credentials")
        if not _valid_hash_reference(source_page_ref):
            raise ProbeError("source-page evidence must contain a SHA-256 reference")
        relative = Path(artifact_path)
        if relative.is_absolute() or ".." in relative.parts:
            raise ProbeError("PDF artifact paths must stay below the local artifact root")
        try:
            local_path = (root / relative).resolve(strict=True)
            local_path.relative_to(root)
        except (OSError, ValueError) as error:
            raise ProbeError("PDF artifact path is missing or escapes the local artifact root") from error
        if local_path in seen_paths:
            raise ProbeError("PDF manifest contains a duplicate local artifact path")
        seen_paths.add(local_path)
        observation = inspect_pdf(local_path, pdfinfo=pdfinfo, pdftotext=pdftotext)
        observation["source_url_sha256"] = hashlib.sha256(source_url.encode("utf-8")).hexdigest()
        observation["source_page_evidence"] = source_page_ref
        observations.append(observation)

    return {
        "manifest_version": 1,
        "observations": observations,
        "network_access": "none; source URLs are provenance only and are never fetched",
        "interpretation": "local observations only; human review required; no EAA verdict",
    }


def _valid_hash_reference(value: str) -> bool:
    if not value.startswith("sha256:"):
        return False
    digest_and_artifact = value[7:]
    digest, separator, artifact = digest_and_artifact.partition(":")
    return (
        separator == ":"
        and len(digest) == 64
        and all(character in "0123456789abcdefABCDEF" for character in digest)
        and bool(artifact.strip())
    )


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pdf", type=Path, nargs="?", help="path to an already-local PDF")
    parser.add_argument("--manifest", type=Path, help="local manifest of PDFs already downloaded by the crawler")
    parser.add_argument("--artifact-root", type=Path, help="root directory containing manifest artifact paths")
    parser.add_argument("--pdfinfo", default="pdfinfo", help="local Poppler pdfinfo executable")
    parser.add_argument("--pdftotext", default="pdftotext", help="local Poppler pdftotext executable")
    args = parser.parse_args(argv)
    if bool(args.pdf) == bool(args.manifest) or (args.manifest and not args.artifact_root):
        parser.error("provide either a local PDF path or --manifest with --artifact-root")
    try:
        if args.manifest:
            observation = inspect_manifest(
                args.manifest,
                args.artifact_root,
                pdfinfo=args.pdfinfo,
                pdftotext=args.pdftotext,
            )
        else:
            observation = inspect_pdf(args.pdf, pdfinfo=args.pdfinfo, pdftotext=args.pdftotext)
    except ProbeError as error:
        print(json.dumps({"error": str(error), "verdict": None}, ensure_ascii=False), file=sys.stderr)
        return 2
    print(json.dumps(observation, ensure_ascii=False, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
