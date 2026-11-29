#!/usr/bin/env python3
"""Checks the documentation site that mdBook built from docs/ (OSS-5).

mdBook builds a site from whatever SUMMARY.md lists and says nothing about two things that go wrong quietly:

- a Markdown file under docs/ that is not in SUMMARY.md is simply not on the site;
- a link from one page to another that does not exist is written out as it is.

Run after `mdbook build docs`:

    python3 tools/check-docs-site.py
"""

import html
import os
import re
import sys
from urllib.parse import unquote, urlparse

REPOSITORY = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DOCS = os.path.join(REPOSITORY, "docs")
SITE = os.path.join(REPOSITORY, "target", "docs-site")
# Pages mdBook makes itself, or copies of every page in one, whose links are relative to another place.
GENERATED = {"print.html", "toc.html", "404.html"}


def unlisted_documents():
    """Markdown files under docs/ that SUMMARY.md does not list."""
    summary = open(os.path.join(DOCS, "SUMMARY.md"), encoding="utf-8").read()
    listed = {os.path.normpath(target) for target in re.findall(r"\]\(([^)#]+\.md)\)", summary)}
    found = set()
    for folder, _, files in os.walk(DOCS):
        for name in files:
            if name.endswith(".md"):
                found.add(os.path.normpath(os.path.relpath(os.path.join(folder, name), DOCS)))
    return sorted(found - listed - {"SUMMARY.md"})


def broken_links():
    """Links between pages of the built site that lead nowhere, as (page, link)."""
    broken = []
    for folder, _, files in os.walk(SITE):
        for name in files:
            if not name.endswith(".html") or name in GENERATED:
                continue
            page = os.path.join(folder, name)
            content = re.search(r"<main>(.*?)</main>", open(page, encoding="utf-8").read(), re.S)
            if not content:
                continue
            for link in re.findall(r'<a[^>]+href="([^"]+)"', content.group(1)):
                link = html.unescape(link)
                address = urlparse(link)
                if address.scheme or not address.path:
                    continue
                target = os.path.normpath(os.path.join(folder, unquote(address.path)))
                if os.path.isdir(target):
                    target = os.path.join(target, "index.html")
                if not os.path.exists(target):
                    broken.append((os.path.relpath(page, SITE), link))
    return sorted(set(broken))


def main():
    if not os.path.exists(os.path.join(SITE, "index.html")):
        sys.exit("The site is not built. Run `mdbook build docs` first.")
    problems = [f"docs/{name} is not in docs/SUMMARY.md, so it is not on the site" for name in unlisted_documents()]
    problems += [f"{page} links to {link}, which is not on the site" for page, link in broken_links()]
    for problem in problems:
        print(problem)
    if problems:
        sys.exit(f"{len(problems)} problem(s) in the documentation site.")
    pages = sum(name.endswith(".html") for _, _, files in os.walk(SITE) for name in files)
    print(f"The documentation site is complete and its links hold ({pages} pages).")


if __name__ == "__main__":
    main()
