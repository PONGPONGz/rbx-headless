"""Exercise the PowerShell launcher with a local CLI stand-in."""

import os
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


@unittest.skipUnless(shutil.which("pwsh"), "requires PowerShell 7")
class LauncherTests(unittest.TestCase):
    def test_environment_arguments_and_exit_code(self):
        keys = (
            "ROBLOX_OPENCLOUD_KEY",
            "ROBLOX_PUBLISH_KEY",
            "ROBLOSECURITY",
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "GH_ENTERPRISE_TOKEN",
            "GITHUB_ENTERPRISE_TOKEN",
            "AWS_ACCESS_KEY_ID",
            "AWS_SECRET_ACCESS_KEY",
            "AWS_SESSION_TOKEN",
            "GOOGLE_APPLICATION_CREDENTIALS",
            "SSH_AUTH_SOCK",
            "DOCKER_AUTH_CONFIG",
            "KUBECONFIG",
            "DATABASE_URL",
            "REDIS_URL",
        )
        pattern_keys = (
            "OPENAI_API_KEY",
            "CUSTOM_GITHUB_TOKEN",
            "MY_DB_PASSWORD",
            "SERVICE_KEY",
            "APP_COOKIE",
        )
        all_removed = keys + pattern_keys
        keep = {
            "RBX_TEST_SETTING": "keep",
            "GITHUB_ACTIONS": "true",
            "SESSIONNAME": "Console",
        }
        self.assertCountEqual(
            keys, (ROOT / "src/credential-env.txt").read_text().splitlines()
        )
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
