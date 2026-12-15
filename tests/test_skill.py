"""Guard the bundled skill against restoring the former update path."""
import unittest
from pathlib import Path

SKILL = Path(__file__).resolve().parents[1] / "skills" / "rbx-headless"


class SkillTests(unittest.TestCase):
    def test_no_update_helpers(self):
        for path in ("scripts/check_updates.py", "references/update.md"):
            with self.subTest(path=path):
                self.assertFalse((SKILL / path).exists())

    def test_no_update_invocation(self):
        instructions = (SKILL / "SKILL.md").read_text(encoding="utf-8")
        for marker in ("check_updates.py", "references/update.md", "gh api", "gh repo clone"):
            with self.subTest(marker=marker):
                self.assertNotIn(marker, instructions)


if __name__ == "__main__":
    unittest.main()
