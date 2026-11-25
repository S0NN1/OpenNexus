#!/usr/bin/env python3
"""Build the GitHub wiki pages from the repo's Markdown docs.

usage: python .github/scripts/build-wiki.py <wiki checkout> [owner/repo]

The docs in the repo are the source of truth: every page listed in PAGES is
overwritten on each run, so edits made in the wiki's web editor are lost.
Links to other listed docs become wiki links; links to any other repo file
become absolute GitHub URLs on the main branch (wiki pages are flat, so
relative paths would break). Fenced code blocks are left untouched.
"""

import os
import posixpath
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BRANCH = "main"

PAGES = {
    "README.md": "Home",
    "docs/device-commands.md": "Device-commands",
    "docs/protocol.md": "Protocol",
    "docs/plugin-guide.md": "Plugin-guide",
    "docs/packaging.md": "Packaging",
    "CONTRIBUTING.md": "Contributing",
}

SIDEBAR = """\
**OpenNexus**

- [[Home]]

**Using it**
- [[Plugin guide|Plugin-guide]]

**The device**
- [[Device commands|Device-commands]]
- [[Protocol notes|Protocol]]

**Developing**
- [[Contributing]]
- [[Packaging]]

_Generated from the repository docs. Edit them there, not here._
"""

LINK = re.compile(r"(!?\[[^\]]*\]\()([^)\s]+)(\))")
SRC = re.compile(r'(\bsrc=")([^"]+)(")')
FENCE = re.compile(r"^\s*(```|~~~)")


def rewrite_target(target: str, src_dir: str, repo: str, image: bool) -> str:
    if re.match(r"^[a-z][a-z0-9+.-]*:", target, re.I) or target.startswith("#"):
        return target
    path, _, anchor = target.partition("#")
    resolved = posixpath.normpath(posixpath.join(src_dir, path))
    if resolved in PAGES and not image:
        return PAGES[resolved] + (f"#{anchor}" if anchor else "")
    kind = "raw" if image else "blob"
    url = f"https://github.com/{repo}/{kind}/{BRANCH}/{resolved}"
    return url + (f"#{anchor}" if anchor else "")


def convert(text: str, src: str, repo: str) -> str:
    src_dir = posixpath.dirname(src)
    out, in_fence = [], False
    for line in text.splitlines(keepends=True):
        if FENCE.match(line):
            in_fence = not in_fence
        if not in_fence:
            line = LINK.sub(
                lambda m: m[1] + rewrite_target(m[2], src_dir, repo, m[1].startswith("!")) + m[3], line
            )
            line = SRC.sub(lambda m: m[1] + rewrite_target(m[2], src_dir, repo, True) + m[3], line)
        out.append(line)
    return "".join(out)


def main() -> None:
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    wiki = Path(sys.argv[1])
    repo = sys.argv[2] if len(sys.argv) > 2 else os.environ.get("GITHUB_REPOSITORY", "S0NN1/OpenNexus")
    wiki.mkdir(parents=True, exist_ok=True)
    footer = "\n\n---\n_This page is generated from [`{src}`](https://github.com/{repo}/blob/{branch}/{src}). Edit it there._\n"
    for src, page in PAGES.items():
        text = (ROOT / src).read_text(encoding="utf-8")
        body = convert(text, src, repo).rstrip("\n") + footer.format(src=src, repo=repo, branch=BRANCH)
        (wiki / f"{page}.md").write_text(body, encoding="utf-8")
    (wiki / "_Sidebar.md").write_text(SIDEBAR, encoding="utf-8")
    print(f"wrote {len(PAGES)} pages and _Sidebar.md to {wiki}")


if __name__ == "__main__":
    main()
