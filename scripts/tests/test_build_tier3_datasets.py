"""Contrats du constructeur de jeux de données Tier 3 (issue #1005).

Le constructeur transforme ``evals/tasks/golden-accounts.json`` (tâches
fictives) en jeux ``evals/evals.json`` par skill, au format attendu par
``skillevaluator tier3``. Ces tests vérissent la couture entre le fichier de
tâches versionné et le contrat de données du fournisseur : structure du jeu,
fixture staged, et échec franc sur entrée incohérente.
"""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

CONVERTER = Path(__file__).parents[1] / "build-tier3-datasets.py"
REPO_ROOT = Path(__file__).parents[2]


def run_converter(repo_root: Path, staging: Path) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(CONVERTER), "--repo-root", str(repo_root), "--staging", str(staging)],
        capture_output=True,
        text=True,
        check=False,
    )


def write_synth_repo(repo: Path) -> None:
    (repo / "evals" / "tasks").mkdir(parents=True)
    (repo / "evals" / "tasks" / "golden-accounts.json").write_text(
        json.dumps(
            {
                "client_data": False,
                "tasks": [
                    {
                        "id": "factice-01",
                        "account": "factice-01",
                        "plugin": "factice-plugin",
                        "skill": "faux-skill",
                        "prompt": "Lire la fixture.",
                        "expected_output": "Citer la fixture.",
                        "assertions": ["Cite la fixture"],
                    }
                ],
            }
        ),
        encoding="utf-8",
    )
    skill = repo / "rgaa-rs" / "plugins" / "factice-plugin" / "skills" / "faux-skill"
    skill.mkdir(parents=True)
    (skill / "SKILL.md").write_text("---\nname: faux-skill\ndescription: Factice.\n---\n\n# Factice\n", encoding="utf-8")
    corpus = repo / "rgaa-rs" / "crates" / "rgaa-test-corpus" / "golden-accounts"
    corpus.mkdir(parents=True)
    (corpus / "factice-01.json").write_text(
        json.dumps({"account_id": "factice-01", "site": "https://factice-01.example"}), encoding="utf-8"
    )


class BuildTier3DatasetsTests(unittest.TestCase):
    def test_synth_repo_stages_valid_dataset(self):
        with tempfile.TemporaryDirectory() as directory:
            repo = Path(directory) / "repo"
            repo.mkdir()
            write_synth_repo(repo)
            staging = Path(directory) / "staging"

            result = run_converter(repo, staging)
            self.assertEqual(result.returncode, 0, result.stderr)

            staged = staging / "factice-plugin-faux-skill"
            self.assertTrue((staged / "SKILL.md").is_file())
            dataset = json.loads((staged / "evals" / "evals.json").read_text(encoding="utf-8"))
            self.assertEqual(dataset["skill_name"], "faux-skill")
            self.assertEqual(len(dataset["evals"]), 1)
            case = dataset["evals"][0]
            self.assertEqual(case["id"], "factice-01")
            self.assertEqual(case["files"], ["files/factice-01.json"])
            fixture = json.loads((staged / "evals" / "files" / "factice-01.json").read_text(encoding="utf-8"))
            self.assertEqual(fixture["account_id"], "factice-01")

    def test_multiple_tasks_for_one_skill_share_a_dataset(self):
        with tempfile.TemporaryDirectory() as directory:
            repo = Path(directory) / "repo"
            repo.mkdir()
            write_synth_repo(repo)
            corpus = repo / "rgaa-rs" / "crates" / "rgaa-test-corpus" / "golden-accounts"
            (corpus / "factice-02.json").write_text(
                json.dumps({"account_id": "factice-02", "site": "https://factice-02.example"}), encoding="utf-8"
            )
            tasks_path = repo / "evals" / "tasks" / "golden-accounts.json"
            document = json.loads(tasks_path.read_text(encoding="utf-8"))
            second = dict(document["tasks"][0], id="factice-02", account="factice-02")
            document["tasks"].append(second)
            tasks_path.write_text(json.dumps(document), encoding="utf-8")
            staging = Path(directory) / "staging"

            result = run_converter(repo, staging)
            self.assertEqual(result.returncode, 0, result.stderr)

            staged = staging / "factice-plugin-faux-skill"
            dataset = json.loads((staged / "evals" / "evals.json").read_text(encoding="utf-8"))
            self.assertEqual([case["id"] for case in dataset["evals"]], ["factice-01", "factice-02"])
            self.assertEqual(sorted(path.name for path in (staged / "evals" / "files").iterdir()),
                             ["factice-01.json", "factice-02.json"])

    def test_real_tasks_stage_for_every_skill(self):
        # La couture réelle : le fichier de tâches versionné doit produire un jeu
        # par tâche, chaque fixture existant dans le corpus.
        with tempfile.TemporaryDirectory() as directory:
            staging = Path(directory) / "staging"
            result = run_converter(REPO_ROOT, staging)
            self.assertEqual(result.returncode, 0, result.stderr)

            tasks = json.loads(
                (REPO_ROOT / "evals" / "tasks" / "golden-accounts.json").read_text(encoding="utf-8")
            )
            staged_names = sorted(path.name for path in staging.iterdir())
            expected_names = sorted({f"{task['plugin']}-{task['skill']}" for task in tasks["tasks"]})
            self.assertEqual(staged_names, expected_names)
            for pair in {(task["plugin"], task["skill"]) for task in tasks["tasks"]}:
                plugin, skill = pair
                dataset_path = staging / f"{plugin}-{skill}" / "evals" / "evals.json"
                dataset = json.loads(dataset_path.read_text(encoding="utf-8"))
                self.assertEqual(dataset["skill_name"], skill)
                expected_ids = [task["id"] for task in tasks["tasks"] if (task["plugin"], task["skill"]) == pair]
                self.assertEqual([case["id"] for case in dataset["evals"]], expected_ids)

    def test_missing_skill_fails_loudly(self):
        with tempfile.TemporaryDirectory() as directory:
            repo = Path(directory) / "repo"
            repo.mkdir()
            write_synth_repo(repo)
            tasks_path = repo / "evals" / "tasks" / "golden-accounts.json"
            document = json.loads(tasks_path.read_text(encoding="utf-8"))
            document["tasks"][0]["skill"] = "skill-introuvable"
            tasks_path.write_text(json.dumps(document), encoding="utf-8")

            result = run_converter(repo, Path(directory) / "staging")
            self.assertEqual(result.returncode, 1)
            self.assertIn("skill absente", result.stderr)

    def test_non_empty_staging_is_refused(self):
        with tempfile.TemporaryDirectory() as directory:
            repo = Path(directory) / "repo"
            repo.mkdir()
            write_synth_repo(repo)
            staging = Path(directory) / "staging"
            staging.mkdir()
            (staging / "garde.txt").write_text("pas vide", encoding="utf-8")

            result = run_converter(repo, staging)
            self.assertEqual(result.returncode, 1)
            self.assertIn("non vide", result.stderr)


if __name__ == "__main__":
    unittest.main()
