#!/usr/bin/env python3
"""Sidecar d'agence fictif (P-00 §7 bis) : une preuve de page par URL, sans statut (R-P1)."""

import hashlib
import json
import sys


def send(payload):
    sys.stdout.write(json.dumps(payload, separators=(",", ":")) + "\n")
    sys.stdout.flush()


def main():
    for line in sys.stdin:
        if not line.strip():
            continue
        message = json.loads(line)
        method = message.get("method")
        request_id = message.get("id")
        if method == "initialiser":
            send({"jsonrpc": "2.0", "id": request_id, "result": {
                "id": "titre-page", "version": "0.1.0", "tests": ["8.5.1"], "version_modele": None}})
        elif method == "analyser":
            url = message.get("params", {}).get("url", "")
            proof = {
                "plugin": "titre-page", "version_plugin": "0.1.0", "version_modele": None,
                "tests": ["8.5.1"], "sujet": "Page", "portee": "Mesuree",
                "mesures": {"url": url}, "indice": None, "artefacts": [],
                "empreinte_entree": hashlib.sha256(url.encode("utf-8")).hexdigest(),
            }
            send({"jsonrpc": "2.0", "id": request_id, "result": {"preuves": [proof]}})
        elif method == "arreter":
            break


if __name__ == "__main__":
    main()
