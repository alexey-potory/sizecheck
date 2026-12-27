"""Exercise the release planner against temporary local Git histories."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().with_name("plan_release.py")


class ReleasePlan(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repo = Path(temp.name)
        self.git("init", "-q", "-b", "master")
        self.git("config", "user.name", "Test")
        self.git("config", "user.email", "test@example.org")
        self.git("config", "commit.gpgSign", "false")
        self.commit("chore: initialize")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.repo, check=True, capture_output=True)

    def commit(self, message):
        self.git("commit", "--allow-empty", "-m", message)

    def plan(self, version="0.1.0", *, fails=False):
        manifest = self.repo / "Cargo.toml"
        entry = f'name = "sizecheck"\nversion = "{version}"\n'
        manifest.write_text("[package]\n" + entry, encoding="utf-8")
        lock = self.repo / "Cargo.lock"
        lock.write_text('[[package]]\nname = "other"\nversion = "0.1.0"\n'
                        '[[package]]\n' + entry, encoding="utf-8")
        output = self.repo / "output"
        result = subprocess.run(
            [sys.executable, SCRIPT], cwd=self.repo,
            env={**os.environ, "GITHUB_OUTPUT": str(output)},
            capture_output=True, encoding="utf-8",
        )
        if fails:
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(output.exists())
            return result.stderr
        self.assertEqual(result.returncode, 0, result.stderr)
        return output.read_text(encoding="utf-8").strip()

    def test_initial_release_starts_at_cargo_version_despite_breaking_history(self):
        self.commit("fix!: change format")
        self.assertEqual(self.plan(), "version=0.1.0")

    def test_merged_branch_contributes_changes_but_not_its_tags(self):
        self.git("tag", "-a", "v0.2.3", "-m", "Released")
        self.git("switch", "-c", "work")
        self.commit("fix: handle missing files")
        self.commit("feat(cli): add budgets")
        self.git("tag", "v9.0.0")
        self.git("switch", "master")
        self.commit("fix: correct counts")
        self.git("tag", "v0.3.0-rc.1")
        self.git("merge", "--no-ff", "work", "-m", "feat!: merge branch")
        self.assertEqual(self.plan("0.2.3"), "version=0.3.0")
        notes = (self.repo / "release-notes.md").read_text(encoding="utf-8")
        self.assertIn("## Features\n\n- add budgets", notes)
        self.assertIn("## Bug fixes", notes)
        self.assertIn("handle missing files", notes)
        self.assertIn("correct counts", notes)
        self.assertNotIn("merge branch", notes)
        self.assertNotIn("initialize", notes)

    def test_pull_merges_the_release_commit_as_second_parent(self):
        self.git("tag", "v0.1.0")
        self.commit("feat: add budgets")
        self.git("switch", "-c", "upstream")
        self.commit("chore(release): bump version to 0.2.0")
        self.git("tag", "v0.2.0")
        self.git("switch", "master")
        self.commit("fix: correct counts")
        self.git("merge", "--no-ff", "upstream", "-m", "Merge remote master")
        self.assertEqual(self.plan("0.2.0"), "version=0.2.1")

    def test_several_patches_increment_once(self):
        self.git("tag", "v0.1.0")
        for kind in ("fix", "perf", "revert"):
            self.commit(f"{kind}: change a file")
        self.assertEqual(self.plan(), "version=0.1.1")
        for path in ("Cargo.toml", "Cargo.lock"):
            self.assertIn('name = "sizecheck"\nversion = "0.1.1"',
                          (self.repo / path).read_text(encoding="utf-8"))
        self.assertIn('name = "other"\nversion = "0.1.0"',
                      (self.repo / "Cargo.lock").read_text(encoding="utf-8"))

    def test_breaking_footer_overrides_type_and_includes_migration(self):
        self.git("tag", "v1.2.3")
        self.commit("feat: new command")
        self.commit("refactor: rename setting\n\nBREAKING CHANGE: Update the\n"
                    "configuration file.\n\nCo-authored-by: Test <test@example.org>")
        self.assertEqual(self.plan("1.2.3"), "version=2.0.0")
        notes = (self.repo / "release-notes.md").read_text(encoding="utf-8")
        self.assertIn("Update the configuration file.", notes)
        self.assertNotIn("Co-authored-by", notes)

    def test_breaking_before_stability_increments_minor_and_escapes_markdown(self):
        self.git("tag", "v0.1.0")
        self.commit("fix(cache)!: avoid [link](https://example.org) and <img>")
        self.assertEqual(self.plan(), "version=0.2.0")
        notes = (self.repo / "release-notes.md").read_text(encoding="utf-8")
        self.assertIn(r"\[link\]", notes)
        self.assertIn(r"\<img\>", notes)

    def test_tagged_head_does_not_repeat_release(self):
        self.git("tag", "v0.1.0")
        self.assertEqual(self.plan(), "version=")

    def test_maintenance_changes_do_not_release(self):
        self.git("tag", "v0.1.0")
        for kind in ("docs", "test", "ci", "build", "chore", "style", "refactor"):
            self.commit(f"{kind}: update files")
        self.assertEqual(self.plan(), "version=")
        self.assertFalse((self.repo / "release-notes.md").exists())

    def test_mismatched_cargo_version_stops_publication(self):
        self.git("tag", "v0.1.0")
        self.commit("fix: update count")
        self.assertIn("Cargo.toml", self.plan("0.1.1", fails=True))


if __name__ == "__main__":
    unittest.main()
