"""Unit tests for the main-branch cargo audit CI helper."""

import importlib.util
import io
import json
import os
import subprocess
import sys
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
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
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
        out = io.StringIO()
        err = io.StringIO()
        env = dict(os.environ)
        env.pop("GITHUB_STEP_SUMMARY", None)
        if env_extra:
            env.update(env_extra)
        with (
            mock.patch.object(self.audit.subprocess, "run", return_value=fake) as run_mock,
            mock.patch.dict(os.environ, env, clear=True),
            mock.patch("sys.stderr", err),
            redirect_stdout(out),
        ):
            code = self.audit.main()
        self.last_run_kwargs = run_mock.call_args.kwargs
        return code, out.getvalue(), err.getvalue()

    def test_render_clean_report(self):
        result = self.audit.render_audit(
            {"vulnerabilities": {"found": False, "count": 0, "list": []}}
        )
        self.assertEqual(result.total_count, 0)
        self.assertEqual(result.warning_findings, ())
        self.assertNotIn("::warning", "\n".join(result.output_lines))
        self.assertIn("No known vulnerabilities found", result.summary_markdown)

    def test_render_high_critical_unknown_and_medium(self):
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
        result = self.audit.render_audit(report)
        output = "\n".join(result.output_lines)
        self.assertEqual(len(result.warning_findings), 3)
        self.assertEqual(len(result.other_findings), 1)
        self.assertIn("::warning title=Cargo Audit (CRITICAL)::RUSTSEC-2026-0001", output)
        self.assertIn("::warning title=Cargo Audit (HIGH)::RUSTSEC-2026-0002", output)
        self.assertIn("::warning title=Cargo Audit (UNKNOWN)::RUSTSEC-2026-0003", output)
        self.assertNotIn("::warning title=Cargo Audit (MEDIUM)::", output)
        self.assertIn("[MEDIUM] RUSTSEC-2026-0004", output)
        self.assertIn("## Cargo Audit Summary", result.summary_markdown)
        self.assertIn("RUSTSEC-2026-0001", result.summary_markdown)
        self.assertIn("RUSTSEC-2026-0004", result.summary_markdown)

    def test_render_medium_only_list_shape(self):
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
        result = self.audit.render_audit(report)
        output = "\n".join(result.output_lines)
        self.assertEqual(result.warning_findings, ())
        self.assertNotIn("::warning", output)
        self.assertIn("RUSTSEC-2026-0010", output)

    def test_escapes_workflow_commands_and_summary_markdown(self):
        report = {
            "vulnerabilities": {
                "found": True,
                "count": 1,
                "list": [
                    {
                        "advisory": {
                            "id": "RUSTSEC-2026-0099",
                            "title": "100% bad\r\n::error::injected | pipe",
                            "cvss": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H",
                            "url": "https://example.test/advisory?a=1%202\n::error::bad",
                        },
                        "package": {"name": "vuln-crate", "version": "1.0.0"},
                        "versions": {"patched": [">=1.0.1 | >=2.0.0\r\nextra"]},
                    }
                ],
            }
        }
        result = self.audit.render_audit(report)
        output = "\n".join(result.output_lines)
        warning_lines = [line for line in output.splitlines() if line.startswith("::warning")]
        self.assertEqual(len(warning_lines), 1)
        self.assertNotIn("\n::error::", output)
        self.assertIn("100%25 bad%0D%0A::error::injected | pipe", warning_lines[0])
        self.assertIn("%0A::error::bad", warning_lines[0])
        summary_lines = result.summary_markdown.splitlines()
        data_rows = [line for line in summary_lines if "RUSTSEC-2026-0099" in line]
        self.assertEqual(len(data_rows), 1)
        self.assertNotIn("\r", data_rows[0])
        self.assertIn("\\|", data_rows[0])
        # 7 columns -> 8 unescaped pipes
        unescaped_pipes = data_rows[0].replace("\\|", "").count("|")
        self.assertEqual(unescaped_pipes, 8)

    def test_render_rejects_missing_or_malformed_vulnerabilities(self):
        for bad in (
            None,
            [],
            {},
            {"error": "db fetch failed"},
            {"vulnerabilities": {}},
            {"vulnerabilities": {"list": "not-a-list"}},
            {"vulnerabilities": ["not-a-dict"]},
        ):
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    self.audit.render_audit(bad)

    def test_main_writes_summary_and_passes_on_vuln_exit_1(self):
        report = {
            "vulnerabilities": {
                "found": True,
                "count": 1,
                "list": [
                    {
                        "advisory": {
                            "id": "RUSTSEC-2026-0001",
                            "title": "Critical RCE",
                            "cvss": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H",
                        },
                        "package": {"name": "crit-crate", "version": "1.0.0"},
                        "versions": {"patched": [">=1.0.1"]},
                    }
                ],
            }
        }
        with tempfile.TemporaryDirectory() as tmp:
            summary = Path(tmp) / "summary.md"
            code, output, err = self._run_main_with(
                json.dumps(report),
                returncode=1,
                env_extra={"GITHUB_STEP_SUMMARY": str(summary)},
            )
            self.assertEqual(code, 0)
            self.assertEqual(err, "")
            self.assertIn("::warning title=Cargo Audit (CRITICAL)::RUSTSEC-2026-0001", output)
            self.assertIn("RUSTSEC-2026-0001", summary.read_text(encoding="utf-8"))

    def test_main_clean_report_uses_explicit_utf8_decoding(self):
        report = {"vulnerabilities": {"found": False, "count": 0, "list": []}}
        code, output, err = self._run_main_with(json.dumps(report))
        self.assertEqual(code, 0)
        self.assertEqual(err, "")
        self.assertNotIn("::warning", output)
        self.assertEqual(self.last_run_kwargs.get("encoding"), "utf-8")
        self.assertEqual(self.last_run_kwargs.get("errors"), "replace")

    def test_main_tool_failure_returns_nonzero(self):
        code, _, err = self._run_main_with("", stderr="error: no such command: audit\n", returncode=2)
        self.assertEqual(code, 2)
        self.assertIn("no such command: audit", err)

    def test_main_missing_vulnerabilities_schema_returns_nonzero(self):
        for returncode, expected in ((0, 1), (1, 1), (2, 2)):
            with self.subTest(returncode=returncode):
                code, output, err = self._run_main_with(
                    json.dumps({"error": "failed to load advisory db"}),
                    stderr="error: advisory db fetch failed\n",
                    returncode=returncode,
                )
                self.assertEqual(code, expected)
                self.assertNotIn("no vulnerabilities found", output)
                self.assertIn("advisory db fetch failed", err)

    def test_main_nonzero_exit_with_empty_vulnerabilities_returns_nonzero(self):
        report = {"vulnerabilities": {"found": False, "count": 0, "list": []}}
        for returncode in (1, 2):
            with self.subTest(returncode=returncode):
                code, output, err = self._run_main_with(
                    json.dumps(report),
                    stderr="error: audit failed\n",
                    returncode=returncode,
                )
                self.assertEqual(code, returncode)
                self.assertNotIn("no vulnerabilities found", output)
                self.assertIn("audit failed", err)

    def test_main_unexpected_exit_code_with_vulnerabilities_returns_nonzero(self):
        report = {
            "vulnerabilities": [
                {
                    "advisory": {"id": "RUSTSEC-2026-0001", "title": "Issue"},
                    "package": {"name": "crate", "version": "1.0.0"},
                    "versions": {"patched": []},
                }
            ]
        }
        code, output, err = self._run_main_with(
            json.dumps(report),
            stderr="error: database update failed\n",
            returncode=2,
        )
        self.assertEqual(code, 2)
        self.assertEqual(output, "")
        self.assertIn("database update failed", err)

    def test_workflow_configures_main_only_audit_job(self):
        text = WORKFLOW.read_text(encoding="utf-8")
        self.assertIn("audit:", text)
        self.assertIn("if: github.ref == 'refs/heads/main'", text)
        self.assertIn("cargo install --locked cargo-audit --version 0.23.0", text)
        self.assertIn("python3 .github/scripts/audit.py", text)


if __name__ == "__main__":
    unittest.main()
