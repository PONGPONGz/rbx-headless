"""Unit tests for the main-branch cargo audit CI helper."""

import importlib.util
import io
import json
import os
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
AUDIT_SCRIPT = ROOT / ".github" / "scripts" / "audit.py"
WORKFLOW = ROOT / ".github" / "workflows" / "ci.yml"


def load_audit():
    spec = importlib.util.spec_from_file_location("audit", AUDIT_SCRIPT)
    module = importlib.util.module_from_spec(spec)
    assert spec and spec.loader
    spec.loader.exec_module(module)
    return module


class AuditTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.audit = load_audit()

    def test_cvss3_base_score_vectors(self):
        cases = [
            ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H", 9.8),
            ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:N/A:N", 7.5),
            ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:L/I:N/A:N", 5.3),
            ("CVSS:3.0/AV:N/AC:L/PR:N/UI:N/S:C/C:H/I:H/A:H", 10.0),
            ("CVSS:3.1/AV:N/AC:L/PR:L/UI:R/S:C/C:L/I:L/A:N", 5.4),
            ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:N", 0.0),
            ("CVSS:4.0/AV:N/AC:L/AT:N/PR:N/UI:N/VC:H/VI:H/VA:H/SC:N/SI:N/SA:N", None),
            (None, None),
            ("not-a-vector", None),
        ]
        for vector, expected in cases:
            with self.subTest(vector=vector):
                self.assertEqual(self.audit.cvss3_base_score(vector), expected)

    def _run_main_with(self, stdout: str, stderr: str = "", returncode: int = 0, env_extra=None):
        fake = subprocess.CompletedProcess(
            args=["cargo", "audit", "--json"],
            returncode=returncode,
            stdout=stdout,
            stderr=stderr,
        )
        buf = io.StringIO()
        env = dict(os.environ)
        env.pop("GITHUB_STEP_SUMMARY", None)
        if env_extra:
            env.update(env_extra)
        with (
            mock.patch.object(self.audit.subprocess, "run", return_value=fake),
            mock.patch.dict(os.environ, env, clear=True),
            redirect_stdout(buf),
        ):
            code = self.audit.main()
        return code, buf.getvalue()

    def test_clean_report_passes_without_warnings(self):
        report = {"vulnerabilities": {"found": False, "count": 0, "list": []}}
        code, output = self._run_main_with(json.dumps(report))
        self.assertEqual(code, 0)
        self.assertNotIn("::warning", output)

    def test_high_critical_and_unknown_warn_and_pass(self):
        report = {
            "vulnerabilities": {
                "found": True,
                "count": 4,
                "list": [
                    {
                        "advisory": {
                            "id": "RUSTSEC-2026-0001",
                            "title": "Critical RCE",
                            "cvss": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H",
                            "url": "https://rustsec.org/advisories/RUSTSEC-2026-0001",
                        },
                        "package": {"name": "crit-crate", "version": "1.0.0"},
                        "versions": {"patched": [">=1.0.1"]},
                    },
                    {
                        "advisory": {
                            "id": "RUSTSEC-2026-0002",
                            "title": "High info leak",
                            "cvss": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:N/A:N",
                        },
                        "package": {"name": "high-crate", "version": "2.0.0"},
                        "versions": {"patched": [">=2.0.1"]},
                    },
                    {
                        "advisory": {
                            "id": "RUSTSEC-2026-0003",
                            "title": "Unrated advisory",
                            "cvss": None,
                        },
                        "package": {"name": "unrated-crate", "version": "0.1.0"},
                        "versions": {"patched": []},
                    },
                    {
                        "advisory": {
                            "id": "RUSTSEC-2026-0004",
                            "title": "Medium issue",
                            "cvss": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:L/I:N/A:N",
                        },
                        "package": {"name": "med-crate", "version": "3.0.0"},
                        "versions": {"patched": [">=3.0.1"]},
                    },
                ],
            }
        }
        with tempfile.TemporaryDirectory() as tmp:
            summary = Path(tmp) / "summary.md"
            code, output = self._run_main_with(
                json.dumps(report),
                returncode=1,
                env_extra={"GITHUB_STEP_SUMMARY": str(summary)},
            )
            self.assertEqual(code, 0)
            self.assertIn("::warning title=Cargo Audit (CRITICAL)::RUSTSEC-2026-0001", output)
            self.assertIn("::warning title=Cargo Audit (HIGH)::RUSTSEC-2026-0002", output)
            self.assertIn("::warning title=Cargo Audit (UNKNOWN)::RUSTSEC-2026-0003", output)
            self.assertNotIn("::warning title=Cargo Audit (MEDIUM)::", output)
            self.assertIn("RUSTSEC-2026-0004", output)
            text = summary.read_text(encoding="utf-8")
            self.assertIn("## Cargo Audit Summary", text)
            self.assertIn("RUSTSEC-2026-0001", text)
            self.assertIn("RUSTSEC-2026-0004", text)

    def test_medium_only_passes_without_warnings(self):
        report = {
            "vulnerabilities": [
                {
                    "advisory": {
                        "id": "RUSTSEC-2026-0010",
                        "title": "Medium issue",
                        "cvss": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:L/I:N/A:N",
                    },
                    "package": {"name": "med-crate", "version": "1.0.0"},
                    "versions": {"patched": [">=1.0.1"]},
                }
            ]
        }
        code, output = self._run_main_with(json.dumps(report), returncode=1)
        self.assertEqual(code, 0)
        self.assertNotIn("::warning", output)
        self.assertIn("RUSTSEC-2026-0010", output)

    def test_tool_failure_returns_nonzero(self):
        code, _ = self._run_main_with("", stderr="error: no such command: audit", returncode=2)
        self.assertEqual(code, 2)

    def test_workflow_configures_main_only_audit_job(self):
        text = WORKFLOW.read_text(encoding="utf-8")
        self.assertIn("audit:", text)
        self.assertIn("if: github.ref == 'refs/heads/main'", text)
        self.assertIn("cargo install --locked cargo-audit", text)
        self.assertIn("python3 .github/scripts/audit.py", text)


if __name__ == "__main__":
    unittest.main()
