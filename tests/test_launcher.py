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
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "GH_ENTERPRISE_TOKEN",
            "GITHUB_ENTERPRISE_TOKEN",
        )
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
            env.update(dict.fromkeys(keys, "dummy"))
            env["RBX_TEST_SETTING"] = "keep"
            if os.name == "nt":
                shutil.copyfile(os.environ["ComSpec"], cwd / "rbx-headless.exe")
                (cwd / "probe.cmd").write_text(
                    "@echo off\n"
                    + "".join(f"if defined {key} exit /b 1\n" for key in keys)
                    + 'if not "%RBX_TEST_SETTING%"=="keep" exit /b 2\n'
                    + 'if not "%~1"=="two words" exit /b 3\nexit /b 37\n'
                )
                args = ["/d", "/c", "probe.cmd"]
            else:
                probe = cwd / "rbx-headless"
                probe.write_text(
                    "#!/bin/sh\n"
                    + "".join(f'test -z "${{{key}+x}}" || exit 1\n' for key in keys)
                    + 'test "$RBX_TEST_SETTING" = keep || exit 2\n'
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
