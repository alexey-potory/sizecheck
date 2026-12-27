"""Choose one release for the changes on master since its last stable tag."""

import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path


VERSION = r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}"
SUBJECT = re.compile(r"([a-z]+)(?:\([^)]+\))?(!)?: (.+)")
BREAKING = re.compile(r"^BREAKING[ -]CHANGE:[ \t]*(.+(?:\n(?![\w-]+:).+)*)", re.M)
GROUPS = {
    "breaking": "Breaking changes",
    "feat": "Features",
    "fix": "Bug fixes",
    "perf": "Performance",
    "revert": "Reverts",
    "other": "Other changes",
}


def git(*args):
    return subprocess.check_output(["git", *args], encoding="utf-8")


def last_version(current):
    # A local merge of origin/master can put the release on the second parent.
    tags = git("tag", "--merged", "HEAD", "--list", "v*").splitlines()
    versions = {tag[1:] for tag in tags if re.fullmatch("v" + VERSION, tag)}
    if current in versions:
        return current
    if versions or current != "0.1.0":
        sys.exit(f"Cargo.toml version {current} has no matching release tag. "
                 "Check the release tags and restore the package version.")
    return None


def changes(previous):
    commits = git("log", "--no-merges", "-z", "--format=%B",
                  f"refs/tags/v{previous}..HEAD" if previous else "HEAD")
    groups = {key: [] for key in GROUPS}
    for message in commits.rstrip("\0").split("\0"):
        if not message:
            continue
        subject, _, body = message.partition("\n")
        match = SUBJECT.fullmatch(subject)
        kind, bang, title = match.groups() if match else ("other", None, subject)
        footer = BREAKING.search(body)
        if bang or footer:
            kind = "breaking"
            if footer:
                title += " — " + " ".join(footer[1].splitlines())
        groups[kind if kind in groups else "other"].append(title)
    return groups


def next_version(previous, groups):
    major, minor, patch = map(int, previous.split("."))
    if groups["breaking"] and major:
        return f"{major + 1}.0.0"
    if groups["breaking"] or groups["feat"]:
        return f"{major}.{minor + 1}.0"
    if groups["fix"] or groups["perf"] or groups["revert"]:
        return f"{major}.{minor}.{patch + 1}"
    return ""


def release_notes(groups):
    lines = []
    for key, titles in groups.items():
        if titles:
            lines.extend([f"## {GROUPS[key]}", ""])
            for title in titles:
                # Render commit text literally, including links, mentions and HTML.
                title = re.sub(r"([\\\x60*_[\]<>@&~|])", r"\\\1", title)
                lines.append(f"- {title}")
            lines.append("")
    return "\n".join(lines)


def stamp_version(current, version):
    # Keep every dependency pin intact. Cargo checks the result with --locked.
    for path in (Path("Cargo.toml"), Path("Cargo.lock")):
        contents = path.read_text(encoding="utf-8")
        entry = 'name = "sizecheck"\nversion = "{}"'
        if contents.count(entry.format(current)) != 1:
            sys.exit(f"Expected exactly one sizecheck {current} entry in {path}.")
        path.write_text(contents.replace(entry.format(current), entry.format(version)),
                        encoding="utf-8", newline="\n")


def main():
    with open("Cargo.toml", "rb") as manifest:
        current = tomllib.load(manifest)["package"]["version"]
    previous = last_version(current)
    groups = changes(previous)
    version = next_version(previous, groups) if previous else current
    if version:
        if version != current:
            stamp_version(current, version)
        Path("release-notes.md").write_text(release_notes(groups), encoding="utf-8")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        print(f"version={version}", file=output)


if __name__ == "__main__":
    main()
