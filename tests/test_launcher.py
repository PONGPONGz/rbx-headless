"""Exercise the PowerShell launcher and credential-scrubbing policy parity."""

import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class ChildProcessTests(unittest.TestCase):
    def test_only_supervisor_constructs_commands(self):
        constructors = []
        for folder in (ROOT / "src", ROOT / "native"):
            for path in folder.rglob("*.rs"):
                count = path.read_text(encoding="utf-8").count("Command::new(")
                constructors.extend([path.relative_to(ROOT).as_posix()] * count)
        self.assertEqual(constructors, ["src/supervisor.rs"])


class CredentialPolicyTests(unittest.TestCase):
    def test_launcher_exact_list_matches_credential_env_txt(self):
        expected = [
            line.strip()
            for line in (ROOT / "src/credential-env.txt")
            .read_text(encoding="utf-8")
            .splitlines()
            if line.strip()
        ]
        script = (ROOT / "run-local.ps1").read_text(encoding="utf-8")
        exact_block = re.search(r"\$exact\s*=.*?\@\(\s*(.*?)\s*\)", script, re.DOTALL)
        self.assertIsNotNone(exact_block, "missing $exact array in run-local.ps1")
        assert exact_block is not None
        actual = re.findall(r"'([^']+)'", exact_block.group(1))
        self.assertCountEqual(actual, expected)

    def test_launcher_pattern_matches_supervisor_rules(self):
        supervisor = (ROOT / "src/supervisor.rs").read_text(encoding="utf-8")
        fn_match = re.search(
            r"fn is_credential_env\(name: &str\) -> bool \{(.*?)\n\}",
            supervisor,
            re.DOTALL,
        )
        self.assertIsNotNone(fn_match, "missing is_credential_env in src/supervisor.rs")
        assert fn_match is not None
        fn_body = fn_match.group(1)

        seg_match = re.search(r"matches!\(\s*\*part,(.*?)\)", fn_body, re.DOTALL)
        key_match = re.search(r"matches!\(\s*pair\[0\],(.*?)\)", fn_body, re.DOTALL)
        self.assertIsNotNone(seg_match)
        self.assertIsNotNone(key_match)
        assert seg_match is not None and key_match is not None
        rust_segments = re.findall(r'"([A-Z]+)"', seg_match.group(1))
        rust_key_prefixes = re.findall(r'"([A-Z]+)"', key_match.group(1))

        script = (ROOT / "run-local.ps1").read_text(encoding="utf-8")
        pat_match = re.search(r"\$pattern\s*=\s*'([^']+)'", script)
        self.assertIsNotNone(pat_match, "missing $pattern in run-local.ps1")
        assert pat_match is not None
        pattern = pat_match.group(1)
        expected_pattern = (
            "(?i)(?:^|_)(?:"
            + "|".join(rust_segments)
            + "|(?:"
            + "|".join(rust_key_prefixes)
            + ")_KEY)(?:_|$)"
        )
        self.assertEqual(pattern, expected_pattern)


@unittest.skipUnless(shutil.which("pwsh"), "requires PowerShell 7")
class LauncherTests(unittest.TestCase):
    def test_environment_arguments_and_exit_code(self):
        keys = tuple(
            line.strip()
            for line in (ROOT / "src/credential-env.txt")
            .read_text(encoding="utf-8")
            .splitlines()
            if line.strip()
        )
        pattern_keys = (
            "OPENAI_API_KEY",
            "CUSTOM_GITHUB_TOKEN",
            "MY_DB_PASSWORD",
            "SERVICE_KEY",
            "APP_COOKIE",
            "anthropic_api_key",
            "custom_auth_token",
        )
        all_removed = keys + pattern_keys
        keep = {
            "RBX_TEST_SETTING": "keep",
            "GITHUB_ACTIONS": "true",
            "SESSIONNAME": "Console",
        }
        with tempfile.TemporaryDirectory() as tmp:
            cwd = Path(tmp)
            launcher = cwd / "run-local.ps1"
            shutil.copyfile(ROOT / "run-local.ps1", launcher)
            (cwd / "src").mkdir()
            (cwd / "src/credential-env.txt").touch()
            env = dict(os.environ, PATH=tmp + os.pathsep + os.environ["PATH"])
            env.update(dict.fromkeys(all_removed, "dummy"))
            env.update(keep)
            if os.name == "nt":
                shutil.copyfile(os.environ["ComSpec"], cwd / "rbx-headless.exe")
                (cwd / "probe.cmd").write_text(
                    "@echo off\n"
                    + "".join(f"if defined {key} exit /b 1\n" for key in all_removed)
                    + "".join(
                        f'if not "%{k}%"=="{v}" exit /b 2\n' for k, v in keep.items()
                    )
                    + 'if not "%~1"=="two words" exit /b 3\nexit /b 37\n'
                )
                args = ["/d", "/c", "probe.cmd"]
            else:
                probe = cwd / "rbx-headless"
                probe.write_text(
                    "#!/bin/sh\n"
                    + "".join(
                        f'test -z "${{{key}+x}}" || exit 1\n' for key in all_removed
                    )
                    + "".join(
                        f'test "${k}" = "{v}" || exit 2\n' for k, v in keep.items()
                    )
                    + 'test "$1" = "two words" || exit 3\nexit 37\n'
                )
                probe.chmod(0o700)
                args = []
            result = subprocess.run(
                [
                    "pwsh",
                    "-NoProfile",
                    "-File",
                    launcher,
                    *args,
                    "two words",
                ],
                cwd=cwd,
                env=env,
                timeout=20,
            )
            self.assertEqual(result.returncode, 37)
